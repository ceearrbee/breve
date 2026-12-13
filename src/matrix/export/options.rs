//! Export form choices and their rules. Only a web page holds images and files. Pure.

use super::ExportFormat;

/// Which attachments the page embeds a copy of. The rest stay links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Include {
    #[default]
    All,
    Pictures,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Cap {
    #[default]
    Mb25,
    Mb100,
    None,
}

impl Cap {
    /// `None` for no limit.
    pub(crate) fn bytes(self) -> Option<u64> {
        match self {
            Self::Mb25 => Some(25_000_000),
            Self::Mb100 => Some(100_000_000),
            Self::None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Packaging {
    #[default]
    PageAndFolder,
    OnePage,
    Zip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Media {
    pub(crate) include: Include,
    pub(crate) cap: Cap,
    pub(crate) packaging: Packaging,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExportOptions {
    pub(crate) format: ExportFormat,
    pub(crate) media: Media,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Html,
            media: Media::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fetch {
    Download,
    /// Over the limit, so the file stays a link.
    OverCap,
}

impl ExportOptions {
    pub(crate) fn offers_files(self) -> bool {
        self.format == ExportFormat::Html
    }

    /// `None` if the export holds no file.
    pub(crate) fn files(self) -> Option<Media> {
        (self.offers_files() && self.media.include != Include::None).then_some(self.media)
    }

    pub(crate) fn packaging(self) -> Packaging {
        self.files()
            .map_or(Packaging::OnePage, |media| media.packaging)
    }

    /// A target with no local path can't have a folder beside it, so the page holds the files.
    pub(crate) fn for_target(mut self, local: bool) -> Self {
        if !local && self.media.packaging == Packaging::PageAndFolder {
            self.media.packaging = Packaging::OnePage;
        }
        self
    }

    /// Page-and-folder output needs a folder pick, and a sandbox grants nothing else.
    pub(crate) fn asks_for_folder(self) -> bool {
        self.packaging() == Packaging::PageAndFolder
    }

    pub(crate) fn extension(self) -> &'static str {
        if self.packaging() == Packaging::Zip {
            "zip"
        } else {
            self.format.extension()
        }
    }

    pub(crate) fn wants(self, kind: &str) -> bool {
        match self.files().map(|media| media.include) {
            Some(Include::All) => true,
            Some(Include::Pictures) => kind == "images",
            Some(Include::None) | None => false,
        }
    }

    /// A file with no stated size downloads, and [`Self::after`] decides.
    pub(crate) fn before(self, stated: Option<u64>) -> Fetch {
        stated.map_or(Fetch::Download, |size| self.after(size))
    }

    pub(crate) fn after(self, size: u64) -> Fetch {
        match self.media.cap.bytes() {
            Some(limit) if size > limit => Fetch::OverCap,
            _ => Fetch::Download,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(include: Include, cap: Cap, packaging: Packaging) -> ExportOptions {
        ExportOptions {
            format: ExportFormat::Html,
            media: Media {
                include,
                cap,
                packaging,
            },
        }
    }

    #[test]
    fn only_web_page_holds_files() {
        for format in [
            ExportFormat::Text,
            ExportFormat::Markdown,
            ExportFormat::Json,
        ] {
            let options = ExportOptions {
                format,
                media: Media::default(),
            };
            assert!(!options.offers_files());
            assert_eq!(options.files(), None);
            assert!(!options.wants("images"));
            assert_eq!(options.extension(), format.extension());
        }
        assert!(ExportOptions::default().offers_files());
        assert!(ExportOptions::default().files().is_some());
    }

    #[test]
    fn page_without_files_one_page() {
        let options = page(Include::None, Cap::Mb25, Packaging::Zip);
        assert_eq!(options.files(), None);
        assert_eq!(options.packaging(), Packaging::OnePage);
        assert_eq!(options.extension(), "html");
        assert!(!options.wants("images"));
    }

    #[test]
    fn zip_saves_as_zip() {
        let options = page(Include::All, Cap::Mb25, Packaging::Zip);
        assert_eq!(options.extension(), "zip");
        let folder = page(Include::All, Cap::Mb25, Packaging::PageAndFolder);
        assert_eq!(folder.extension(), "html");
    }

    #[test]
    fn pictures_only_takes_pictures() {
        let options = page(Include::Pictures, Cap::None, Packaging::OnePage);
        assert!(options.wants("images"));
        for kind in ["video", "audio", "docs"] {
            assert!(!options.wants(kind));
        }
        let all = page(Include::All, Cap::None, Packaging::OnePage);
        for kind in ["images", "video", "audio", "docs"] {
            assert!(all.wants(kind));
        }
    }

    #[test]
    fn cap_applies_before_after_download() {
        let options = page(Include::All, Cap::Mb25, Packaging::OnePage);
        assert_eq!(options.before(Some(25_000_000)), Fetch::Download);
        assert_eq!(options.before(Some(25_000_001)), Fetch::OverCap);
        assert_eq!(options.before(None), Fetch::Download);
        assert_eq!(options.after(30_000_000), Fetch::OverCap);
        assert_eq!(options.after(0), Fetch::Download);
        let unlimited = page(Include::All, Cap::None, Packaging::OnePage);
        assert_eq!(unlimited.before(Some(u64::MAX)), Fetch::Download);
        let hundred = page(Include::All, Cap::Mb100, Packaging::OnePage);
        assert_eq!(hundred.before(Some(99_000_000)), Fetch::Download);
    }

    #[test]
    fn document_target_gets_no_folder() {
        let options = page(Include::All, Cap::Mb25, Packaging::PageAndFolder);
        assert_eq!(options.for_target(false).packaging(), Packaging::OnePage);
        assert_eq!(
            options.for_target(true).packaging(),
            Packaging::PageAndFolder
        );
        let zip = page(Include::All, Cap::Mb25, Packaging::Zip);
        assert_eq!(zip.for_target(false).packaging(), Packaging::Zip);
    }

    #[test]
    fn only_page_folder_asks_folder() {
        let folder = page(Include::All, Cap::Mb25, Packaging::PageAndFolder);
        assert!(folder.asks_for_folder());
        assert!(!folder.for_target(false).asks_for_folder());
        assert!(!page(Include::All, Cap::Mb25, Packaging::OnePage).asks_for_folder());
        assert!(!page(Include::All, Cap::Mb25, Packaging::Zip).asks_for_folder());
        assert!(!page(Include::None, Cap::Mb25, Packaging::PageAndFolder).asks_for_folder());
        let text = ExportOptions {
            format: ExportFormat::Text,
            media: Media::default(),
        };
        assert!(!text.asks_for_folder());
    }
}
