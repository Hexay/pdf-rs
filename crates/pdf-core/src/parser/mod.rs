//! psparser.py, pdfparser.py and PDFContentParser.
//!
//! The original feeds 4096-byte buffers through a state machine. Tokens that lie completely
//! inside the data go through `scan`; a token cut by the end of the data or of a content stream
//! is replayed through `machine`, a literal port of the original's states. The only place where
//! a buffer edge changes a result is `\` CR LF inside a string, see `chars::at_buffer_end`.
mod chars;
mod content;
mod intern;
mod lexer;
mod machine;
mod number;
mod object;
mod operator;
mod repr;
mod scan;
mod show;
mod stack;

pub use content::ContentParser;
pub use lexer::{Lexer, Token, rev_lines};
pub use number::py_int_bytes;
pub use object::{LengthResolver, ObjectParser};
pub use operator::Operator;
pub use repr::{literal_name, py_repr};
pub use show::{Piece, Pieces};
pub use stack::{Entry, Stack, StackParser};
