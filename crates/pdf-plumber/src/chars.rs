//! pdfplumber's char objects reduced to what the text code reads.
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};
use pdf_layout::items::{Container, LineItem, LtChar, LtItem, LtPage, LtTextLine};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct PChar {
    pub x0: Num,
    pub x1: Num,
    pub top: Num,
    pub bottom: Num,
    pub doctop: Num,
    pub width: Num,
    pub height: Num,
    pub size: Num,
    pub upright: bool,
    pub text: Arc<str>,
    /// Group id standing in for the `extra_attrs` values (equal values share an id).
    pub extra: u32,
}

/// The page values `Page.process_object` uses to shift coordinates.
#[derive(Debug, Clone, Copy)]
pub struct PageGeometry {
    /// `page.height`, i.e. bbox[3] - bbox[1]
    pub height: Num,
    pub mb_x0: Num,
    pub mb_top: Num,
    pub initial_doctop: Num,
}

/// `page.chars` in `iter_layout_objects` order, before unicode normalisation.
pub fn page_chars(page: &LtPage, geometry: &PageGeometry) -> Vec<PChar> {
    let mut out = Vec::with_capacity(page.body.chars.len());
    for_each_char(page, |c| out.push(process_char(c, geometry)));
    out
}

/// `page_chars` for callers that hand the numbers to Python: fails where the original's unbounded
/// ints would differ from ours.
pub fn try_page_chars(page: &LtPage, geometry: &PageGeometry) -> Result<Vec<PChar>> {
    let mut out = Vec::with_capacity(page.body.chars.len());
    let PageGeometry { height, mb_x0, mb_top, initial_doctop } = *geometry;
    let mut exact = check_ints(&[height, mb_x0, mb_top, initial_doctop]);
    for_each_char(page, |c| {
        if exact.is_ok() {
            exact = check_ints(&c.bbox);
            out.push(process_char(c, geometry));
        }
    });
    exact.map(|()| out)
}

/// Visits the LTChars behind `page_chars`, in the same order.
pub fn for_each_char<'a>(page: &'a LtPage, mut visit: impl FnMut(&'a LtChar)) {
    // An explicit stack: figure nesting comes from the file.
    let mut stack = vec![(&page.body, page.body.items.iter())];
    while let Some((container, items)) = stack.last_mut() {
        let container = *container;
        match items.next() {
            None => {
                stack.pop();
            }
            Some(LtItem::Char(i)) => visit_index(container, *i, &mut visit),
            Some(LtItem::Figure(f)) => stack.push((&f.body, f.body.items.iter())),
            Some(LtItem::TextBox(b)) => {
                b.lines.iter().for_each(|line| visit_line(container, line, &mut visit));
            }
            Some(LtItem::TextLine(line)) => visit_line(container, line, &mut visit),
            Some(LtItem::Curve(_) | LtItem::Image(_)) => {}
        }
    }
}

fn visit_line<'a>(c: &'a Container, line: &LtTextLine, visit: &mut impl FnMut(&'a LtChar)) {
    for item in &line.items {
        if let LineItem::Char(i) = item {
            visit_index(c, *i, visit);
        }
    }
}

fn visit_index<'a>(c: &'a Container, i: u32, visit: &mut impl FnMut(&'a LtChar)) {
    if let Some(ch) = c.chars.get(i as usize) {
        visit(ch);
    }
}

/// A layout bbox in pdfplumber's top-left coordinates.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub x0: Num,
    pub x1: Num,
    pub top: Num,
    pub bottom: Num,
    pub doctop: Num,
}

/// The coordinate shifts of `Page.process_object`, the same for every object kind.
#[inline]
pub fn place_bbox(&[x0, y0, x1, y1]: &Rect, g: &PageGeometry) -> Placed {
    let top = (g.height - y1) + g.mb_top;
    let bottom = (g.height - y0) + g.mb_top;
    let (x0, x1) = if g.mb_x0.v != 0.0 { (x0 + g.mb_x0, x1 + g.mb_x0) } else { (x0, x1) };
    Placed { x0, x1, top, bottom, doctop: g.initial_doctop + top }
}

/// `Page.process_object` for an LTChar.
pub fn process_char(c: &LtChar, g: &PageGeometry) -> PChar {
    let Placed { x0, x1, top, bottom, doctop } = place_bbox(&c.bbox, g);
    PChar {
        x0,
        x1,
        top,
        bottom,
        doctop,
        width: c.width,
        height: c.height,
        size: c.size,
        upright: c.upright,
        text: c.text.clone(),
        extra: 0,
    }
}

/// Ints below this stay exact through the few additions the text code performs.
const MAX_INT: f64 = (1u64 << 51) as f64;

#[inline(always)]
fn is_plain(n: Num) -> bool {
    n.v.is_finite() && (!n.int || n.v.abs() < MAX_INT)
}

/// Rejects ints too large for `place_bbox` to stay exact; floats always pass.
pub fn check_ints(nums: &[Num]) -> Result<()> {
    if nums.iter().any(|n| n.int && n.v.abs() >= MAX_INT) {
        return Err(PdfError::Unsupported("int beyond 2^51"));
    }
    Ok(())
}

/// Finite values only: NaN makes Python's sorts and sets depend on object identity and order.
pub(crate) fn check_nums(nums: &[Num]) -> Result<()> {
    if nums.iter().all(|n| is_plain(*n)) {
        Ok(())
    } else {
        Err(PdfError::Unsupported("non-finite or huge coordinate"))
    }
}

/// Indices of all chars, for the functions that work on a selection.
pub(crate) fn all_indices(chars: &[PChar]) -> Vec<u32> {
    (0..chars.len() as u32).collect()
}

pub(crate) fn check_chars(chars: &[PChar]) -> Result<()> {
    check_each(chars, chars.iter())
}

/// `check_chars` for the chars at `members`.
pub(crate) fn check_members(chars: &[PChar], members: &[u32]) -> Result<()> {
    check_each(chars, members.iter().map(|&i| &chars[i as usize]))
}

fn check_each<'a>(chars: &[PChar], mut used: impl Iterator<Item = &'a PChar>) -> Result<()> {
    if chars.len() >= u32::MAX as usize {
        return Err(PdfError::Unsupported("too many chars"));
    }
    let nums = |c: &PChar| [c.x0, c.x1, c.top, c.bottom, c.doctop, c.height, c.size];
    // Without branches per number; what is not small gets the exact test.
    let small = |c: &PChar| nums(c).iter().fold(true, |ok, n| ok & (n.v.abs() < MAX_INT));
    used.try_for_each(|c| if small(c) { Ok(()) } else { check_nums(&nums(c)) })
}
