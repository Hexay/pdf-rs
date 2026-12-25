//! `page_text` must write what `layout_page` followed by `convert::text` does.
use pdf_core::document::Document;
use pdf_core::interp::ResourceManager;
use pdf_core::num::Num;
use pdf_layout::aggregator::{Options, layout_page, page_text};
use pdf_layout::convert;
use pdf_layout::params::LaParams;
use std::fmt::Write;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

/// Text at jittered grid positions, so that chars join lines, overlap, or stand alone.
fn content(rng: &mut Rng, forms: bool) -> String {
    let mut out = String::from("BT /F 10 Tf ");
    for _ in 0..rng.below(60) {
        let (x, y) = (rng.below(12) * 25, rng.below(12) * 6);
        let _ = match rng.below(9) {
            0 => write!(out, "/{} {} Tf ", rng.pick(&["F", "G", "V"]), rng.below(30)),
            1 => write!(out, "{} 0 {} 1 {x} {y} Tm ", rng.pick(&["1", "-1", "0"]), rng.pick(&["0", ".5"])),
            2 => write!(out, "ET q {} 0 0 1 3 {y} cm BT ", rng.pick(&["1", "2.5"])),
            3 => write!(out, "ET Q BT {x} {y} Td "),
            4 => write!(out, "{} Tc {} Tw ", rng.below(4), rng.below(9)),
            5 if forms => write!(out, "ET /X Do BT "),
            6 => write!(out, "[(a b) -{x} <4142> {y} (\\101\\(c)] TJ "),
            7 => write!(out, "{x} {y} Td ({}) Tj ", rng.pick(&["  ", " ", "", "\x01\x02"])),
            _ => write!(out, "{} {} Td (W{x}i) Tj ", rng.below(40), rng.pick(&["0", "0", "-11", "7"])),
        };
    }
    out + "ET "
}

fn stream(dict: &str, data: &str) -> String {
    format!("<<{dict}/Length {}>>stream\n{data}\nendstream", data.len())
}

fn document(rng: &mut Rng) -> Vec<u8> {
    let font = "/Type/Font/BaseFont/Helvetica";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R/Resources 5 0 R>>".to_owned(),
        stream("", &content(rng, true)),
        "<</Font<</F 6 0 R/G 7 0 R/V 8 0 R>>/XObject<</X 10 0 R>>>>".to_owned(),
        format!("<<{font}/Subtype/Type1/Encoding/WinAnsiEncoding>>"),
        format!("<<{font}/Subtype/TrueType/FirstChar 65/Widths[700 0 900]>>"),
        format!("<<{font}/Subtype/Type0/Encoding/Identity-V/DescendantFonts[9 0 R]>>"),
        format!("<<{font}/Subtype/CIDFontType2/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)>>>>"),
        stream(
            "/Type/XObject/Subtype/Form/BBox[0 0 90 90]/Matrix[1 0 0 1 20 9]/Resources 5 0 R",
            &content(rng, false),
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        let _ = writeln!(xref, "{:010} 00000 n ", out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let start = out.len();
    let _ = write!(out, "{xref}trailer<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF", objects.len() + 1);
    out.into_bytes()
}

#[test]
fn same_text_as_the_full_layout() {
    let base = LaParams::default();
    let params = [
        Some(base),
        Some(LaParams { all_texts: true, detect_vertical: true, ..base }),
        Some(LaParams { boxes_flow: None, word_margin: Num::int(0), ..base }),
        Some(LaParams { char_margin: Num::float(20.0), all_texts: true, ..base }),
        None,
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut chars = 0;
    for case in 0..1500 {
        let doc = Document::open(document(&mut rng).into(), "").unwrap();
        let page = &doc.pages().unwrap()[0];
        for (i, laparams) in params.into_iter().enumerate() {
            let max_chars = (case % 10 == 0).then_some(40);
            let opts = Options { laparams, text_only: true, max_chars, ..Options::default() };
            let mut rsrc = ResourceManager::default();
            let expected = layout_page(&doc, &mut rsrc, page, 1, &opts).and_then(|layout| {
                let mut out = String::from("before");
                convert::text(&layout, false, &mut out).map(|()| out)
            });
            let mut out = String::from("before");
            let result = page_text(&doc, &mut rsrc, page, &opts, &mut out);
            if result.is_err() {
                assert_eq!(out, "before");
            }
            chars += out.len();
            assert_eq!(result.map(|()| out), expected, "case {case}, params {i}");
        }
    }
    assert!(chars > 500_000, "{chars}");
}
