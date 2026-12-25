//! data_structures.NumberTree and `PageLabels`.
use super::store::{Ctx, MAX_NESTING};
use super::text::decode_text;
use crate::error::{PdfError, Result};
use crate::object::{Dict, Name, Obj};
use std::sync::Arc;

struct NumberTree {
    nums: Arc<Vec<Obj>>,
    kids: Arc<Vec<Obj>>,
}

impl NumberTree {
    fn new(ctx: &Ctx<'_>, obj: &Obj) -> Result<NumberTree> {
        let dict = ctx.dict_value(obj)?;
        let list = |key| dict.get(key).map_or(Ok(Arc::default()), |v| ctx.list_value(v));
        let tree = NumberTree { nums: list("Nums")?, kids: list("Kids")? };
        list("Limits")?;
        Ok(tree)
    }

    fn parse(&self, ctx: &Ctx<'_>, depth: u32, items: &mut Vec<(i64, Obj)>) -> Result<()> {
        if depth > MAX_NESTING {
            return Err(PdfError::Unsupported("deep or cyclic number tree"));
        }
        for [key, value] in self.nums.as_chunks().0 {
            items.push((ctx.int_value(key)?, value.clone()));
        }
        for kid in self.kids.iter() {
            NumberTree::new(ctx, kid)?.parse(ctx, depth + 1, items)?;
        }
        Ok(())
    }

    fn values(&self, ctx: &Ctx<'_>) -> Result<Vec<(i64, Obj)>> {
        let mut items = Vec::new();
        self.parse(ctx, 0, &mut items)?;
        items.sort_by_key(|item| item.0);
        Ok(items)
    }
}

/// The label iterator of `get_page_labels`. Errors surface at the same `next()` as in Python.
pub(super) struct Labels {
    tree: Option<NumberTree>,
    ranges: Option<Vec<(i64, Obj)>>,
    next_range: usize,
    current: Range,
}

#[derive(Default)]
struct Range {
    style: Option<Obj>,
    prefix: String,
    value: i64,
    /// Labels left; None is unbounded.
    left: Option<i64>,
}

impl Labels {
    pub fn new(ctx: &Ctx<'_>, catalog: &Dict) -> Result<Labels> {
        let tree = catalog.get("PageLabels").map(|o| NumberTree::new(ctx, o)).transpose()?;
        let current = Range { left: Some(0), ..Default::default() };
        Ok(Labels { tree, ranges: None, next_range: 0, current })
    }

    /// None when the document has no labels.
    pub fn next(&mut self, ctx: &Ctx<'_>) -> Result<Option<String>> {
        let Some(tree) = &self.tree else { return Ok(None) };
        let ranges = match &mut self.ranges {
            Some(ranges) => ranges,
            empty => {
                let mut ranges = tree.values(ctx)?;
                if ranges.first().is_none_or(|r| r.0 != 0) {
                    ranges.insert(0, (0, Obj::Dict(Arc::default())));
                }
                empty.insert(ranges)
            }
        };
        while self.current.left.is_some_and(|left| left <= 0) {
            let overflow = PdfError::Unsupported("page label range beyond i64");
            let (start, dict) = &ranges[self.next_range];
            self.next_range += 1;
            let left = match ranges.get(self.next_range) {
                Some((end, _)) => Some(end.checked_sub(*start).ok_or(overflow)?),
                None => None,
            };
            let dict = ctx.dict_value(dict)?;
            let prefix = match dict.get("P") {
                Some(p) => decode_text(&ctx.str_value(p)?),
                None => String::new(),
            };
            let value = ctx.int_or(&dict, "St", 1)?;
            self.current = Range { style: dict.get("S").cloned(), prefix, value, left };
        }
        let range = &mut self.current;
        let label = range.prefix.clone() + &format_label(range.value, range.style.as_ref())?;
        range.value = range
            .value
            .checked_add(1)
            .ok_or(PdfError::Unsupported("page label beyond i64"))?;
        if let Some(left) = &mut range.left {
            *left -= 1;
        }
        Ok(Some(label))
    }
}

/// `_format_page_label`; unknown styles give "".
fn format_label(value: i64, style: Option<&Obj>) -> Result<String> {
    let Some(Obj::Name(Name::Str(style))) = style else { return Ok(String::new()) };
    Ok(match &**style {
        "D" => value.to_string(),
        "R" => roman(value)?.to_uppercase(),
        "r" => roman(value)?,
        "A" => alpha(value)?.to_uppercase(),
        "a" => alpha(value)?,
        _ => String::new(),
    })
}

const ASSERTION: PdfError = PdfError::Raises("AssertionError");

/// `format_int_roman`
fn roman(mut value: i64) -> Result<String> {
    if !(0 < value && value < 4000) {
        return Err(ASSERTION);
    }
    const PARTS: [(i64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (size, digits) in PARTS {
        while value >= size {
            out.push_str(digits);
            value -= size;
        }
    }
    Ok(out)
}

/// `format_int_alpha`
fn alpha(mut value: i64) -> Result<String> {
    if value <= 0 {
        return Err(ASSERTION);
    }
    let mut out = Vec::new();
    while value != 0 {
        value -= 1;
        out.push((b'a' + (value % 26) as u8) as char);
        value /= 26;
    }
    Ok(out.iter().rev().collect())
}
