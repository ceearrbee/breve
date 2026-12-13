//! Runs one export from start to end. It reads the history, downloads a web page's files and writes
//! a staging file for the dialog to move into place. A stop or failure removes what it wrote.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures_util::StreamExt as _;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::Room;

use super::failure::Failure;
use super::fetch::{fetch, Fetched};
use super::naming::{self, Names};
use super::options::{ExportOptions, Fetch, Packaging};
use super::package::{self, EmbedBudget, Sink, EMBED_BUDGET};
use super::progress::ExportProgress;
use super::{Export, ExportFormat};

// The shared media limiter caps these too.
const PARALLEL_DOWNLOADS: usize = 4;

#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) options: ExportOptions,
    pub(crate) staging: PathBuf,
    pub(crate) chosen_name: String,
    pub(crate) parent: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) messages: usize,
    pub(crate) complete: bool,
    pub(crate) files: usize,
    pub(crate) over_cap: usize,
    pub(crate) failed: usize,
    /// Files that downloaded but weren't written. They stay links.
    pub(crate) unsaved: usize,
    pub(crate) over_budget: usize,
    pub(crate) folder: Option<PathBuf>,
}

#[derive(Debug)]
struct Job {
    index: usize,
    source: MediaSource,
    name: String,
    kind: String,
    mime: Option<String>,
}

/// `progress` gets the counts, and a true `stop` ends the export with [`Failure::Stopped`].
pub(crate) async fn run(
    room: Room,
    plan: Plan,
    progress: Arc<ExportProgress>,
    stop: Arc<AtomicBool>,
) -> Result<Summary, Failure> {
    sweep_target(&plan).await;
    let export = super::collect(
        room.clone(),
        Arc::clone(&progress.messages),
        Arc::clone(&stop),
    )
    .await
    .map_err(|error| Failure::of_sdk(&error))?;
    if stop.load(Ordering::Relaxed) {
        return Err(Failure::Stopped);
    }
    let mut summary = Summary {
        messages: export.messages.len(),
        complete: export.complete,
        ..Summary::default()
    };
    if plan.options.files().is_none() {
        let text = export.render(plan.options.format);
        let staging = plan.staging.clone();
        blocking(move || crate::support::paths::write_private(&staging, text.as_bytes())).await??;
        return Ok(summary);
    }
    let sink = blocking({
        let plan = plan.clone();
        move || open_sink(&plan)
    })
    .await??;
    let folder = with_files(&room, export, &plan, sink, &progress, &stop, &mut summary).await?;
    summary.folder = folder;
    Ok(summary)
}

// Removes what a crashed export left in the chosen file's folder: stale staging files and hidden
// export folders. Every export checks, including one that makes no folder.
async fn sweep_target(plan: &Plan) {
    let Some(parent) = plan.parent.clone() else {
        return;
    };
    let _ = blocking(move || super::sweep::sweep(&parent, std::time::SystemTime::now())).await;
}

pub(crate) fn discard(staging: &Path, folder: Option<&Path>) {
    package::remove_staging(staging);
    if let Some(folder) = folder {
        crate::logging::warn_err(
            "failed to remove export folder",
            std::fs::remove_dir_all(folder),
        );
    }
}

fn open_sink(plan: &Plan) -> Result<Sink, Failure> {
    let stem = naming::stem_of(&plan.chosen_name);
    match plan.options.packaging() {
        Packaging::PageAndFolder => match &plan.parent {
            Some(parent) => Sink::folder(parent, &stem),
            None => Ok(Sink::Embed),
        },
        Packaging::OnePage => Ok(Sink::Embed),
        Packaging::Zip => Sink::zip(&plan.staging, &stem),
    }
}

// Returns the folder of files. A stop or failure removes what the export wrote.
async fn with_files(
    room: &Room,
    mut export: Export,
    plan: &Plan,
    sink: Sink,
    progress: &ExportProgress,
    stop: &AtomicBool,
    summary: &mut Summary,
) -> Result<Option<PathBuf>, Failure> {
    let (jobs, over_cap) = jobs_of(&export, plan.options);
    summary.over_cap = over_cap;
    progress.start_downloads(jobs.len());
    let client = room.client();
    let mut downloads = futures_util::stream::iter(jobs)
        .map(|job| {
            let client = &client;
            async move {
                let fetched = fetch(client, job.source.clone(), stop).await;
                (job, fetched)
            }
        })
        .buffered(PARALLEL_DOWNLOADS);
    let mut sink = sink;
    let mut budget = EmbedBudget::new(EMBED_BUDGET);
    while let Some((job, fetched)) = downloads.next().await {
        let (back, stored) = store_one(sink, job, fetched, plan, &mut budget).await?;
        sink = back;
        // A skipped file doesn't check for a stop. The next download does.
        let check_stop = match stored {
            Stored::Put { index, href, size } => {
                if let Some(attachment) = &mut export.messages[index].attachment {
                    attachment.local = Some(href);
                }
                summary.files += 1;
                progress.file_done(size);
                true
            }
            Stored::Skip(skip) => {
                skip.tally(summary);
                progress.file_done(0);
                skip == Skip::Unsaved
            }
        };
        if check_stop && stop.load(Ordering::Relaxed) {
            return Err(abandon(sink, plan, Failure::Stopped).await);
        }
    }
    drop(downloads);
    let (staging, stem) = (plan.staging.clone(), naming::stem_of(&plan.chosen_name));
    // Building the page of a large room takes long. Do it on the blocking pool so a runtime
    // worker stays free for sync.
    blocking(move || {
        let page = export.render(ExportFormat::Html);
        sink.finish(&staging, &stem, &page)
    })
    .await?
}

enum Stored {
    Put {
        index: usize,
        href: String,
        size: u64,
    },
    Skip(Skip),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    Failed,
    OverCap,
    OverBudget,
    Unsaved,
}

impl Skip {
    fn tally(self, summary: &mut Summary) {
        match self {
            Self::Failed => summary.failed += 1,
            Self::OverCap => summary.over_cap += 1,
            Self::OverBudget => summary.over_budget += 1,
            Self::Unsaved => summary.unsaved += 1,
        }
    }
}

// A stop, or a write the sink can't survive, abandons the export.
async fn store_one(
    sink: Sink,
    job: Job,
    fetched: Fetched,
    plan: &Plan,
    budget: &mut EmbedBudget,
) -> Result<(Sink, Stored), Failure> {
    let bytes = match fetched {
        Fetched::Stopped => return Err(abandon(sink, plan, Failure::Stopped).await),
        Fetched::Failed => return Ok((sink, Stored::Skip(Skip::Failed))),
        Fetched::Bytes(bytes) => bytes,
    };
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if plan.options.after(size) == Fetch::OverCap {
        return Ok((sink, Stored::Skip(Skip::OverCap)));
    }
    if sink.embeds() && !budget.take(size) {
        return Ok((sink, Stored::Skip(Skip::OverBudget)));
    }
    let (sink, put) = blocking(move || {
        let (sink, put) = put_kept(sink, |sink| {
            sink.put(&job.name, &job.kind, job.mime.as_deref(), &bytes)
        });
        (sink, put.map(|href| (job.index, href)))
    })
    .await?;
    match put {
        Ok((index, href)) => Ok((sink, Stored::Put { index, href, size })),
        Err(failure) if sink.survives_failed_put() => {
            tracing::debug!(?failure, "export file not written");
            Ok((sink, Stored::Skip(Skip::Unsaved)))
        }
        Err(failure) => Err(abandon(sink, plan, failure).await),
    }
}

// A panic in `put` keeps the sink, and cleanup still removes the decrypted files written so far.
fn put_kept<T>(
    mut sink: Sink,
    put: impl FnOnce(&mut Sink) -> Result<T, Failure>,
) -> (Sink, Result<T, Failure>) {
    let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| put(&mut sink)))
        .unwrap_or(Err(Failure::Other));
    (sink, written)
}

async fn abandon(sink: Sink, plan: &Plan, failure: Failure) -> Failure {
    let staging = plan.staging.clone();
    // A panic in the cleanup leaves the files behind. The failure is the same.
    let _ = blocking(move || sink.discard(&staging)).await;
    failure
}

// Returns the files to download and how many the stated size puts over the limit. Each gets its
// own name.
fn jobs_of(export: &Export, options: ExportOptions) -> (Vec<Job>, usize) {
    let mut names = Names::default();
    let (mut jobs, mut over_cap) = (Vec::new(), 0);
    for (index, message) in export.messages.iter().enumerate() {
        let Some(attachment) = &message.attachment else {
            continue;
        };
        let Some(source) = attachment
            .source
            .as_ref()
            .filter(|_| options.wants(&attachment.kind))
        else {
            continue;
        };
        if options.before(attachment.size) == Fetch::OverCap {
            over_cap += 1;
            continue;
        }
        jobs.push(Job {
            index,
            source: source.0.clone(),
            name: names.claim(&attachment.file_name),
            kind: attachment.kind.clone(),
            mime: attachment.mime.clone(),
        });
    }
    (jobs, over_cap)
}

// Runs `work` on a thread that can block, and a panic in it fails the export.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Failure::Other)
}

#[cfg(test)]
mod tests;
