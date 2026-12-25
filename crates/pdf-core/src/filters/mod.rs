//! ascii85.py, lzw.py, runlength.py, ccitt.py, plus zlib handling and predictors.
//!
//! An exception of the original becomes `PdfError::Raises`. Output that cannot be allocated and
//! absurd line widths are `Unsupported`.
mod ascii;
mod ccitt;
mod ccitt_codes;
mod ccitt_lines;
mod ccitt_tables;
mod flate;
mod lzw;
mod predictor;
mod runlength;

pub use ascii::{ascii85, asciihex};
pub use ccitt::{CcittParams, ccitt};
pub use flate::{flate, try_flate};
pub use lzw::lzw;
pub use predictor::{png_predictor, tiff_predictor};
pub use runlength::runlength;

use crate::error::PdfError;

const INDEX_ERROR: PdfError = PdfError::Raises("IndexError");
const VALUE_ERROR: PdfError = PdfError::Raises("ValueError");
const PDF_VALUE_ERROR: PdfError = PdfError::Raises("PDFValueError");
const TOO_LARGE: PdfError = PdfError::Unsupported("decoded stream too large");
