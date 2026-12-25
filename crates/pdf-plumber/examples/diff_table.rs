//! Line protocol for tests/diff/table.py. Numbers are `i` or `f` plus the hex bits of the f64.
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};
use pdf_plumber::chars::PChar;
use pdf_plumber::table::*;
use pdf_plumber::text::{Dir, TextMapOptions, Word};
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::str::SplitAsciiWhitespace;
use std::time::Instant;

/// Stand-in for `pycompat::py_sum`: builtin `sum()` of CPython before and since 3.12.
fn sum(xs: &[Num], compensated: bool) -> Num {
    let ints = xs.iter().take_while(|x| x.int).count();
    let mut total = xs[..ints].iter().fold(Num::ZERO, |a, &b| a + b);
    let mut c = 0.0;
    for (i, &x) in xs[ints..].iter().enumerate() {
        let t = total.v + x.v;
        if compensated && i > 0 && !x.int {
            c += if total.v.abs() >= x.v.abs() { (total.v - t) + x.v } else { (x.v - t) + total.v };
        }
        total = Num::float(t);
    }
    if c != 0.0 && c.is_finite() { Num::float(total.v + c) } else { total }
}

struct Input<'a>(SplitAsciiWhitespace<'a>);

impl Input<'_> {
    fn word(&mut self) -> &str {
        self.0.next().expect("token")
    }
    fn int(&mut self) -> i64 {
        self.word().parse().expect("integer")
    }
    fn num(&mut self) -> Num {
        let t = self.word();
        let v = f64::from_bits(u64::from_str_radix(&t[1..], 16).expect("hex"));
        Num { v, int: t.starts_with('i') }
    }
    fn rect(&mut self) -> Rect {
        [self.num(), self.num(), self.num(), self.num()]
    }
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.int()).map(|_| item(self)).collect()
    }
    fn strategy(&mut self) -> Strategy {
        match self.word() {
            "lines" => Strategy::Lines,
            "lines_strict" => Strategy::LinesStrict,
            "text" => Strategy::Text,
            _ => Strategy::Explicit,
        }
    }
    fn shape(&mut self) -> Shape {
        let [x0, x1, top, bottom] = self.rect();
        Shape { x0, x1, top, bottom, width: self.num(), height: self.num() }
    }
    fn edge(&mut self) -> Edge {
        let vertical = self.word() == "v";
        let kind = match self.word() {
            "line" => EdgeKind::Line,
            "rect_edge" => EdgeKind::RectEdge,
            "curve_edge" => EdgeKind::CurveEdge,
            _ => EdgeKind::Explicit,
        };
        let source = self.word().parse().ok();
        let Shape { x0, x1, top, bottom, width, height } = self.shape();
        Edge { vertical, kind, x0, x1, top, bottom, width, height, source }
    }
    fn settings(&mut self) -> TableSettings {
        TableSettings {
            vertical_strategy: self.strategy(),
            horizontal_strategy: self.strategy(),
            snap_x_tolerance: self.num(),
            snap_y_tolerance: self.num(),
            join_x_tolerance: self.num(),
            join_y_tolerance: self.num(),
            edge_min_length: self.num(),
            edge_min_length_prefilter: self.num(),
            min_words_vertical: self.int(),
            min_words_horizontal: self.int(),
            intersection_x_tolerance: self.num(),
            intersection_y_tolerance: self.num(),
        }
    }
}

fn blank_word([x0, x1, top, bottom]: Rect) -> Word {
    Word {
        text: String::new(),
        x0,
        x1,
        top,
        doctop: top,
        bottom,
        upright: true,
        height: bottom - top,
        width: x1 - x0,
        direction: Dir::Ltr,
        chars: Vec::new(),
    }
}

fn blank_char([x0, x1, top, bottom]: Rect, index: usize) -> PChar {
    PChar {
        x0,
        x1,
        top,
        bottom,
        doctop: top,
        width: x1 - x0,
        height: bottom - top,
        size: Num::ONE,
        upright: true,
        text: index.to_string().into(),
        extra: 0,
    }
}

fn put(out: &mut String, n: Num) {
    let _ = write!(out, " {}{:016x}", if n.int { 'i' } else { 'f' }, n.v.to_bits());
}

fn put_all(out: &mut String, ns: &[Num]) {
    ns.iter().for_each(|&n| put(out, n));
}

fn put_edges(out: &mut String, edges: &[Edge]) {
    let _ = write!(out, "E{}", edges.len());
    for e in edges {
        let kept = !matches!(e.kind, EdgeKind::Explicit | EdgeKind::Word);
        let source = e.source.filter(|_| kept).map_or("-".into(), |s| s.to_string());
        let _ = write!(out, " {} {source}", if e.vertical { 'v' } else { 'h' });
        let length = if e.vertical { e.height } else { e.width };
        put_all(out, &[e.x0, e.x1, e.top, e.bottom, length]);
    }
}

fn put_tables(out: &mut String, tables: &[Vec<Rect>]) {
    let _ = write!(out, " T{}", tables.len());
    for t in tables {
        let _ = write!(out, " t{}", t.len());
        t.iter().for_each(|c| put_all(out, c));
    }
}

fn put_groups(out: &mut String, groups: &[Vec<Option<Rect>>]) {
    for g in groups {
        out.push_str(" g");
        put_all(out, &row_bbox(g).expect("a group has cells"));
        for cell in g {
            match cell {
                Some(c) => put_all(out, c),
                None => out.push_str(" None"),
            }
        }
    }
}

fn find(input: &mut Input) -> Result<String> {
    let compensated = input.int() == 1;
    let settings = input.settings();
    let page = input.list(Input::edge);
    let words = input.list(|i| blank_word(i.rect()));
    let bbox = input.rect();
    let mut explicit = |vertical| {
        input.list(|i| match i.word() {
            "n" => explicit_edge(i.num(), vertical, &bbox, 0),
            _ => i.edge(),
        })
    };
    let (v, h) = (explicit(true), explicit(false));
    let start = Instant::now();
    let found = find_tables_with(&page, &words, &v, &h, &settings, compensated, sum);
    let nanos = start.elapsed().as_nanos();
    let found = found?;
    let mut out = String::new();
    put_edges(&mut out, &found.edges);
    let _ = write!(out, " P{}", found.intersections.len());
    for (point, vs, hs) in &found.intersections {
        put_all(&mut out, &[point.0, point.1]);
        let _ = write!(out, " {vs:?} {hs:?}");
    }
    let _ = write!(out, " C{}", found.cells.len());
    found.cells.iter().for_each(|c| put_all(&mut out, c));
    put_tables(&mut out, &found.tables);
    let _ = write!(out, "\t{nanos}");
    Ok(out)
}

fn layout_base() -> TextMapOptions {
    TextMapOptions {
        layout: true,
        layout_width: Num::ZERO,
        layout_height: Num::ZERO,
        layout_width_chars: 0,
        layout_height_chars: 0,
        layout_bbox: [Num::ZERO; 4],
        x_density: Num::ONE,
        y_density: Num::ONE,
        x_shift: Num::ZERO,
        y_shift: Num::ZERO,
        y_tolerance: Num::ONE,
        line_dir: Dir::Ttb,
        char_dir: Dir::Ltr,
        line_dir_render: Dir::Ttb,
        char_dir_render: Dir::Ltr,
        use_text_flow: false,
        presorted: false,
        expand_ligatures: true,
    }
}

fn extract(input: &mut Input) -> Result<String> {
    let cells = input.list(Input::rect);
    let mut index = 0;
    let chars = input.list(|i| {
        index += 1;
        blank_char(i.rect(), index - 1)
    });
    let base = layout_base();
    let table = extract_table_with(&cells, &chars, |cell, inside| {
        let layout = cell_layout(&base, cell);
        let mut text = inside.iter().map(|&i| &*chars[i as usize].text).collect::<Vec<_>>().join(",");
        put_all(&mut text, &[layout.layout_width, layout.layout_height]);
        put_all(&mut text, &layout.layout_bbox);
        Ok(text)
    })?;
    let mut out = String::from("X");
    put_all(&mut out, &cells_bbox(&cells).expect("tables have cells"));
    put_groups(&mut out, &table_rows(&cells));
    out.push_str(" columns");
    put_groups(&mut out, &table_columns(&cells));
    for row in table {
        out.push_str(" row");
        for cell in row {
            let _ = write!(out, " <{}>", cell.as_deref().unwrap_or("None"));
        }
    }
    Ok(out)
}

fn respond(line: &str) -> Result<String> {
    let mut input = Input(line.split_ascii_whitespace());
    let mut out = String::new();
    match input.word() {
        "find" => return find(&mut input),
        "extract" => return extract(&mut input),
        "shapes" => {
            let lines = input.list(Input::shape);
            let rects = input.list(Input::shape);
            let curves = input.list(|i| i.list(|i| (i.num(), i.num())));
            put_edges(&mut out, &page_edges(&lines, &rects, &curves));
        }
        "group" => put_tables(&mut out, &cells_to_tables(&input.list(Input::rect))),
        op => panic!("unknown op {op}"),
    }
    Ok(out)
}

fn main() {
    let stdout = std::io::stdout();
    let mut stdout = std::io::BufWriter::new(stdout.lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let reply = match respond(&line) {
            Ok(reply) => reply,
            Err(PdfError::Unsupported(why)) => format!("?{why}"),
            Err(PdfError::Raises(class)) => format!("!{class}"),
        };
        writeln!(stdout, "{reply}").expect("stdout");
    }
}
