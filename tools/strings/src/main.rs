// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writes the edits of a string review back into the source tree. `just strings` writes `po/review.po`,
//! where each text is its own translation; `just strings-apply` runs this tool after an edit in a PO editor.
//!
//! ```text
//! breve-strings check   <catalog>   list the places this tool can't rewrite
//! breve-strings pending <review>    list the edits, writing no file
//! breve-strings apply   <review>    write the edits
//! breve-strings annotate <review>   add a `#.` note saying where each string appears
//! breve-strings order <review>      sort the entries by age, newest last
//! breve-strings help-export         write help/C/*.page to help/edit/*.md
//! breve-strings help-pending        list the edits in help/edit/ that aren't written yet
//! breve-strings help-apply          write help/edit/*.md back to help/C/
//! breve-strings changelog <CHANGELOG.md> <metainfo>
//!                                   write the metadata's release blocks
//! breve-strings prune <catalog> <allowed>
//!                                   drop metainfo texts that aren't for translation
//! breve-strings wording <template> <dir>
//!                                   update <dir>/<set>.po for each wording set
//! breve-strings wording-check <template> <dir>
//!                                   list the faults of each wording catalog
//! ```

use std::path::Path;
use std::process::ExitCode;

use breve_strings::review::{run, Mode, Report};
use breve_strings::{annotate, changelog, help, order, prune};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [mode] = args.as_slice() {
        if let Some(code) = run_help(mode) {
            return code;
        }
    }
    if let [mode, file] = args.as_slice() {
        if mode == "annotate" {
            return annotate_file(Path::new(file), Path::new("."));
        }
        if mode == "order" {
            return order_file(Path::new(file), Path::new("."));
        }
    }
    if let [mode, markdown, metainfo] = args.as_slice() {
        if mode == "changelog" {
            return sync_changelog(Path::new(markdown), Path::new(metainfo));
        }
        if mode == "prune" {
            return prune_file(Path::new(markdown), Path::new(metainfo));
        }
        if mode == "wording" || mode == "wording-check" {
            return wording(mode == "wording", Path::new(markdown), Path::new(metainfo));
        }
    }
    let (mode, file) = match args.as_slice() {
        [mode, file] if mode == "check" => (Mode::Check, file),
        [mode, file] if mode == "pending" => (Mode::Pending, file),
        [mode, file] if mode == "apply" => (Mode::Apply, file),
        _ => {
            eprintln!("usage: breve-strings check|pending|apply|annotate|order <file.po>");
            return ExitCode::from(64);
        }
    };
    match run(mode, Path::new(file), Path::new(".")) {
        Ok(report) => print(mode, &report),
        Err(error) => {
            eprintln!("{file}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn annotate_file(file: &Path, root: &Path) -> ExitCode {
    rewrite_file(file, |review| {
        annotate::annotate(review, |name| {
            breve_strings::po::inside_tree(name)
                .then(|| std::fs::read_to_string(root.join(name)).ok())
                .flatten()
        })
    })
}

fn rewrite_file(file: &Path, change: impl FnOnce(&str) -> String) -> ExitCode {
    let result = std::fs::read_to_string(file).and_then(|text| std::fs::write(file, change(&text)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            ExitCode::FAILURE
        }
    }
}

fn run_help(mode: &str) -> Option<ExitCode> {
    let help = Path::new("help/C");
    let edit = Path::new("help/edit");
    let result = match mode {
        "help-export" => help::export(help, edit).map(|count| {
            println!("help/edit: {count} pages. Edit them, then run 'just help-apply'.");
        }),
        "help-pending" => help::pending(edit, help).and_then(|edits| {
            for edit in &edits {
                println!("{edit}");
            }
            if edits.is_empty() {
                Ok(())
            } else {
                Err(format!("{} edits aren't applied", edits.len()))
            }
        }),
        "help-apply" => help::apply(
            edit,
            help,
            Path::new("help/meson.build"),
            Path::new("src/manual/pages.rs"),
        )
        .map(|written| {
            for line in &written {
                println!("{line}");
            }
            println!("{} pages written.", written.len());
        }),
        _ => return None,
    };
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    })
}

fn order_file(file: &Path, root: &Path) -> ExitCode {
    rewrite_file(file, |review| order::order(review, order::blamer(root)))
}

fn prune_file(catalog: &Path, allowed: &Path) -> ExitCode {
    let result = std::fs::read_to_string(catalog).and_then(|text| {
        let allowed = std::fs::read_to_string(allowed)?;
        std::fs::write(catalog, prune::prune(&text, &allowed))
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("prune: {error}");
            ExitCode::FAILURE
        }
    }
}

fn sync_changelog(markdown: &Path, metainfo: &Path) -> ExitCode {
    let result = (|| {
        let notes = std::fs::read_to_string(markdown).map_err(|e| e.to_string())?;
        let meta = std::fs::read_to_string(metainfo).map_err(|e| e.to_string())?;
        let written = changelog::sync(&meta, &notes)?;
        if written != meta {
            std::fs::write(metainfo, written).map_err(|e| e.to_string())?;
        }
        Ok::<(), String>(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("changelog: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print(mode: Mode, report: &Report) -> ExitCode {
    if mode != Mode::Check {
        for edit in &report.edits {
            println!("{edit}");
        }
    }
    for problem in &report.problems {
        eprintln!("{problem}");
    }
    match mode {
        Mode::Check => {
            println!(
                "{} places this tool can rewrite, {} places that need a hand edit",
                report.edits.len(),
                report.problems.len()
            );
            ExitCode::SUCCESS
        }
        Mode::Pending => {
            // An edit that can't go in is still an edit, and a new review.po would drop it.
            println!(
                "{} edits pending, {} that need a hand edit",
                report.edits.len(),
                report.problems.len()
            );
            for problem in &report.problems {
                println!("  {problem}");
            }
            let pending = !report.edits.is_empty() || !report.problems.is_empty();
            ExitCode::from(u8::from(pending) * 2)
        }
        Mode::Apply => {
            println!(
                "{} edits written, {} already in place, {} problems",
                report.edits.len(),
                report.done,
                report.problems.len()
            );
            if report.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

// Updates or checks `<dir>/<set>.po` for every wording set against `template`.
fn wording(update: bool, template: &Path, dir: &Path) -> ExitCode {
    use breve_strings::wording::{catalog, SETS};
    let Ok(source) = std::fs::read_to_string(template) else {
        eprintln!("{}: can't read", template.display());
        return ExitCode::FAILURE;
    };
    let mut failed = false;
    for set in SETS {
        let path = dir.join(format!("{}.po", set.name));
        let existing = std::fs::read_to_string(&path).ok();
        let result = if update {
            catalog::generate(&source, existing.as_deref(), set)
                .and_then(|text| {
                    breve_strings::write::replace_file(&path, &text).map_err(|e| e.to_string())
                })
                .map(|()| Vec::new())
        } else {
            existing
                .ok_or_else(|| "missing".to_owned())
                .and_then(|text| catalog::check(&source, &text, set))
        };
        match result {
            Ok(faults) => {
                for fault in &faults {
                    eprintln!("{}: {fault}", path.display());
                }
                failed |= !faults.is_empty();
            }
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
