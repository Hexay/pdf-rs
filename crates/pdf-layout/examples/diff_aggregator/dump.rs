//! Text dump of a page, mirrored by `dump` in tests/diff/aggregator.py.
use pdf_core::font::PyText;
use pdf_core::interp::Color;
use pdf_core::num::Num;
use pdf_core::object::Obj;
use pdf_layout::items::*;
use std::fmt::Write;

/// Inverse of `put_text`, including its `x`.
pub fn unhex(t: &str) -> Vec<u8> {
    t.as_bytes()[1..]
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}

pub fn put(out: &mut String, nums: &[Num]) {
    for n in nums {
        let _ = match (n.int, n.v.is_nan()) {
            (true, _) => write!(out, " i{}", n.v as i64),
            (_, true) => write!(out, " fnan"),
            _ => write!(out, " f{:016x}", n.v.to_bits()),
        };
    }
}

pub fn put_text(out: &mut String, s: &[u8]) {
    out.push_str(" x");
    for b in s {
        let _ = write!(out, "{b:02x}");
    }
}

fn put_pts(out: &mut String, pts: &[(Num, Num)]) {
    pts.iter().for_each(|p| put(out, &[p.0, p.1]));
}

fn put_mark(out: &mut String, page: &LtPage, mark: Option<u32>) {
    let Some(mark) = mark else {
        return out.push_str(" -\n");
    };
    let Mark { mcid, tag } = &page.marks[mark as usize];
    match mcid {
        Some(Obj::Int(i)) => drop(write!(out, " {i}")),
        _ => out.push_str(" N"),
    }
    match tag {
        Some(tag) => put_text(out, tag.as_bytes()),
        None => out.push_str(" N"),
    }
    out.push('\n');
}

fn color_id(c: &Color) -> f64 {
    if let Color::Gray(n) = c {
        n.v
    } else {
        f64::NAN
    }
}

pub fn dump(page: &LtPage, body: &Container, out: &mut String) {
    for item in &body.items {
        match item {
            LtItem::Char(i) => {
                let c = &body.chars[*i as usize];
                let PyText::Str(name) = c.fontname() else {
                    unreachable!()
                };
                let _ = write!(
                    out,
                    "C {name} {} {}",
                    color_id(&c.gstate.scolor),
                    c.upright as u8
                );
                put(out, &c.bbox);
                put(out, &[c.width, c.height, c.size, c.adv]);
                put(out, &c.matrix);
                put_text(out, c.text.as_bytes());
                put_mark(out, page, c.mark);
            }
            LtItem::Curve(c) => {
                let dash = if let Some((Obj::Int(d), _)) = &c.dashing_style {
                    *d
                } else {
                    -1
                };
                let (s, n) = (color_id(&c.stroking_color), color_id(&c.non_stroking_color));
                let flags = [c.stroke, c.fill, c.evenodd].map(u8::from);
                let _ = write!(out, "{:?} {s} {n} {dash} {flags:?}", c.kind);
                put(out, &c.bbox);
                put(out, &[c.linewidth]);
                put_pts(out, &c.pts);
                for seg in &c.original_path {
                    let _ = write!(out, " {}", seg.op as char);
                    put_pts(out, &seg.pts);
                }
                put_mark(out, page, c.mark);
            }
            LtItem::Image(i) => {
                out.push('I');
                put_text(out, i.name.as_bytes());
                put(out, &i.bbox);
                put_mark(out, page, i.mark);
            }
            LtItem::Figure(f) => {
                out.push('F');
                put_text(out, f.name.as_bytes());
                put(out, &f.bbox);
                put(out, &f.matrix);
                put_mark(out, page, f.mark);
                dump(page, &f.body, out);
                out.push_str("f\n");
            }
            _ => out.push_str("analyzed\n"),
        }
    }
}
