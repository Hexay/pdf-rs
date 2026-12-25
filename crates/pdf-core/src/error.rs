/// Any native failure. The Python layer reruns the original library on every variant, so callers
/// always see the original's own output or exception.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// Input we do not reproduce exactly.
    Unsupported(&'static str),
    /// The original raises here (exception class name).
    Raises(&'static str),
}

pub type Result<T> = std::result::Result<T, PdfError>;
