//! Inputs the original cannot be run on (it would exhaust memory) or that raise in it.
//! Everything else is covered by tests/diff/plumbertext.py.
use pdf_core::error::PdfError;
use pdf_core::num::Num;
use pdf_plumber::chars::PChar;
use pdf_plumber::text::*;

fn char_at(x: f64, top: f64, text: &str) -> PChar {
    PChar {
        x0: Num::float(x),
        x1: Num::float(x + 5.0),
        top: Num::float(top),
        bottom: Num::float(top + 10.0),
        doctop: Num::float(top),
        width: Num::float(5.0),
        height: Num::float(10.0),
        size: Num::float(10.0),
        upright: true,
        text: text.into(),
        extra: 0,
    }
}

fn word_options() -> WordOptions {
    WordOptions {
        x_tolerance: Num::int(3),
        y_tolerance: Num::int(3),
        x_tolerance_ratio: None,
        y_tolerance_ratio: None,
        keep_blank_chars: true,
        use_text_flow: false,
        vertical_ttb: true,
        horizontal_ltr: true,
        line_dir: Dir::Ttb,
        char_dir: Dir::Ltr,
        line_dir_rotated: Dir::Ltr,
        char_dir_rotated: Dir::Ttb,
        split_at_punctuation: String::new(),
        expand_ligatures: true,
    }
}

fn layout_options() -> TextMapOptions {
    TextMapOptions {
        layout: true,
        layout_width: Num::ZERO,
        layout_height: Num::ZERO,
        layout_width_chars: 0,
        layout_height_chars: 0,
        layout_bbox: [Num::ZERO; 4],
        x_density: Num::float(7.25),
        y_density: Num::int(13),
        x_shift: Num::ZERO,
        y_shift: Num::ZERO,
        y_tolerance: Num::int(3),
        line_dir: Dir::Ttb,
        char_dir: Dir::Ltr,
        line_dir_render: Dir::Ttb,
        char_dir_render: Dir::Ltr,
        use_text_flow: false,
        presorted: false,
        expand_ligatures: true,
    }
}

fn layout(chars: &[PChar], change: impl Fn(&mut TextMapOptions)) -> Result<TextMap, PdfError> {
    let mut map = layout_options();
    change(&mut map);
    chars_to_textmap(chars, &word_options(), &map)
}

#[test]
fn oversized_layouts_are_unsupported() {
    let too_large = Some(PdfError::Unsupported("text map too large"));
    let near = [char_at(0.0, 0.0, "a")];
    for far in [char_at(1e9, 0.0, "a"), char_at(0.0, 1e9, "a"), char_at(1e300, 0.0, "a")] {
        assert_eq!(layout(&[far], |_| {}).err(), too_large);
    }
    assert_eq!(layout(&near, |m| m.layout_width_chars = i64::MAX).err(), too_large);
    assert_eq!(layout(&near, |m| m.layout_height_chars = i64::MAX).err(), too_large);
    assert!(layout(&near, |m| m.layout_height_chars = i64::MIN).is_ok());
    let wide = "a\n".repeat(5000) + &"b".repeat(5000);
    assert_eq!(render(wide, Dir::Ltr, Dir::Ttb).err(), too_large);
}

#[test]
fn empty_layout_raises_like_the_original() {
    let empty = [char_at(0.0, 0.0, "")];
    assert_eq!(layout(&empty, |_| {}).err(), Some(PdfError::Raises("IndexError")));
}

#[test]
fn nan_keys_do_not_panic() {
    let keys = [f64::NAN, 1.0, -f64::NAN, 1.0, f64::NAN].map(Num::float);
    for preserve in [false, true] {
        let groups = cluster_indices(&keys, Num::int(1), preserve);
        assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), 5);
        assert!(groups.iter().all(|g| !g.is_empty()));
    }
}
