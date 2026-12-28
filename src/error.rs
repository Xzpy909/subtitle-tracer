use std::fmt;

/// Why something could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The data is in no format that this library knows, or not in the one it
    /// was said to be.
    UnknownFormat,
    /// The data is damaged. The text says where.
    Damaged(&'static str),
    /// The data is probably fine, but this library cannot read it.
    Unsupported(&'static str),
}

/// A result with the [`Error`] of this library.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::UnknownFormat => write!(f, "unknown subtitle format"),
            Error::Damaged(what) => write!(f, "damaged: {what}"),
            Error::Unsupported(what) => write!(f, "not supported: {what}"),
        }
    }
}

impl std::error::Error for Error {}
