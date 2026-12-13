//! Why an export didn't finish, in categories the dialog can describe. Pure.

use std::io::ErrorKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    NoSpace,
    NoPermission,
    Network,
    Stopped,
    Other,
}

from_panicked!(Failure, |_| Self::Other);

impl Failure {
    pub(crate) fn of_io(error: &std::io::Error) -> Self {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => {
                Self::NoSpace
            }
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Self::NoPermission,
            _ => Self::Other,
        }
    }

    pub(crate) fn of_zip(error: &zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(io) => Self::of_io(io),
            _ => Self::Other,
        }
    }

    /// Only a request that didn't reach the homeserver counts as a network failure.
    pub(crate) fn of_sdk(error: &matrix_sdk::Error) -> Self {
        match error {
            matrix_sdk::Error::Http(http) if unreached(http) => Self::Network,
            matrix_sdk::Error::Io(io) => Self::of_io(io),
            _ => Self::Other,
        }
    }
}

fn unreached(error: &matrix_sdk::HttpError) -> bool {
    match error {
        matrix_sdk::HttpError::Reqwest(_) => true,
        matrix_sdk::HttpError::Cached(inner) => unreached(inner),
        _ => false,
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::of_io(&error)
    }
}

impl From<zip::result::ZipError> for Failure {
    fn from(error: zip::result::ZipError) -> Self {
        Self::of_zip(&error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_disk_is_no_space() {
        for kind in [
            ErrorKind::StorageFull,
            ErrorKind::QuotaExceeded,
            ErrorKind::FileTooLarge,
        ] {
            assert_eq!(Failure::from(std::io::Error::from(kind)), Failure::NoSpace);
        }
    }

    #[test]
    fn refused_write_is_no_permission() {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            assert_eq!(
                Failure::from(std::io::Error::from(kind)),
                Failure::NoPermission
            );
        }
    }

    #[test]
    fn only_unreached_is_network() {
        let unreached = reqwest::Client::new()
            .get("not an address")
            .build()
            .expect_err("a request error");
        let network = matrix_sdk::Error::Http(Box::new(matrix_sdk::HttpError::Reqwest(unreached)));
        assert_eq!(Failure::of_sdk(&network), Failure::Network);
        assert_eq!(
            Failure::of_sdk(&matrix_sdk::Error::BadCryptoStoreState),
            Failure::Other
        );
        assert_eq!(
            Failure::of_sdk(&matrix_sdk::Error::InsufficientData),
            Failure::Other
        );
        let full = matrix_sdk::Error::Io(std::io::Error::from(ErrorKind::StorageFull));
        assert_eq!(Failure::of_sdk(&full), Failure::NoSpace);
    }

    #[test]
    fn another_error_is_other() {
        assert_eq!(
            Failure::from(std::io::Error::from(ErrorKind::InvalidData)),
            Failure::Other
        );
        assert_eq!(
            Failure::from(zip::result::ZipError::FileNotFound),
            Failure::Other
        );
        let full = zip::result::ZipError::Io(std::io::Error::from(ErrorKind::StorageFull));
        assert_eq!(Failure::from(full), Failure::NoSpace);
    }
}
