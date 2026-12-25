use pdf_core::num::Num;

/// LAParams; validation happens in Python.
#[derive(Debug, Clone, Copy)]
pub struct LaParams {
    pub line_overlap: Num,
    pub char_margin: Num,
    pub line_margin: Num,
    pub word_margin: Num,
    pub boxes_flow: Option<Num>,
    pub detect_vertical: bool,
    pub all_texts: bool,
}

impl Default for LaParams {
    fn default() -> Self {
        LaParams {
            line_overlap: Num::float(0.5),
            char_margin: Num::float(2.0),
            line_margin: Num::float(0.5),
            word_margin: Num::float(0.1),
            boxes_flow: Some(Num::float(0.5)),
            detect_vertical: false,
            all_texts: false,
        }
    }
}
