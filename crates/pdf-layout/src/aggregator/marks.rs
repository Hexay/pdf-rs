//! Current marked-content state of PDFPageAggregatorWithMarkedContent.
use crate::items::Mark;
use pdf_core::error::{PdfError, Result};
use pdf_core::object::{Name, Obj};
use std::sync::Arc;

/// PDFDocEncoding for 0x18..=0x1F.
const LOW: [char; 8] = [
    '\u{2D8}', '\u{2C7}', '\u{2C6}', '\u{2D9}', '\u{2DD}', '\u{2DB}', '\u{2DA}', '\u{2DC}',
];

/// PDFDocEncoding for 0x7F..=0xA0.
const HIGH: [char; 34] = [
    '\0', '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{192}',
    '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}',
    '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}', '\u{141}', '\u{152}',
    '\u{160}', '\u{178}', '\u{17D}', '\u{131}', '\u{142}', '\u{153}', '\u{161}', '\u{17E}', '\0',
    '\u{20AC}',
];

/// `utils.PDFDocEncoding[code]`
fn pdf_doc_char(code: u8) -> char {
    match code {
        // The original's table really has 0x17 here.
        0x16 => '\u{17}',
        0x18..=0x1F => LOW[usize::from(code - 0x18)],
        0x7F..=0xA0 => HIGH[usize::from(code - 0x7F)],
        0xAD => '\0',
        _ => char::from(code),
    }
}

/// `pdfplumber.utils.decode_text`
fn decode_text(name: &Name) -> Arc<str> {
    match name {
        Name::Str(s) => {
            if s.bytes().all(|b| matches!(b, 0x20..=0x7E)) || s.chars().any(|c| c > '\u{FF}') {
                return s.clone();
            }
            s.chars()
                .map(|c| pdf_doc_char(c as u8))
                .collect::<String>()
                .into()
        }
        Name::Bytes(b) => match b.strip_prefix(b"\xFE\xFF") {
            Some(utf16) => {
                let units = utf16
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_be_bytes(*p));
                char::decode_utf16(units)
                    .filter_map(|c| c.ok())
                    .collect::<String>()
                    .into()
            }
            None => b
                .iter()
                .map(|&c| pdf_doc_char(c))
                .collect::<String>()
                .into(),
        },
    }
}

/// Every distinct `cur_mcid`/`cur_tag` state of a page; items hold an index into `marks`.
pub struct Marks {
    pub marks: Vec<Mark>,
    current: Option<u32>,
}

impl Marks {
    pub fn new(enabled: bool) -> Marks {
        // Index 0 is the untagged state.
        let marks = if enabled {
            vec![Mark::default()]
        } else {
            Vec::new()
        };
        Marks {
            marks,
            current: enabled.then_some(0),
        }
    }

    /// None when marks are not tracked.
    #[inline(always)]
    pub fn current(&self) -> Option<u32> {
        self.current
    }

    pub fn begin(&mut self, tag: &Obj, props: Option<&Obj>) -> Result<()> {
        if self.current.is_none() {
            return Ok(());
        }
        // The interpreter only forwards PSLiteral tags.
        let Obj::Name(name) = tag else {
            return Err(PdfError::Unsupported("marked-content tag is not a name"));
        };
        let mcid = props
            .and_then(Obj::as_dict)
            .and_then(|d| d.get("MCID"))
            .cloned();
        let index = u32::try_from(self.marks.len())
            .map_err(|_| PdfError::Unsupported("too many marked-content sequences"))?;
        self.marks.push(Mark {
            mcid,
            tag: Some(decode_text(name)),
        });
        self.current = Some(index);
        Ok(())
    }

    /// The original does not nest: any EMC clears both values.
    pub fn end(&mut self) {
        self.current = self.current.and(Some(0));
    }
}
