//! The layout objects of a page in the order `Page.parse_objects` meets them.
use pdf_core::num::{Point, Rect};
use pdf_layout::items::{
    Container, CurveKind, LineItem, LtChar, LtCurve, LtFigure, LtImage, LtItem, LtPage, LtTextBox,
    LtTextLine,
};
use pdf_plumber::chars::PageGeometry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Char,
    Line,
    Rect,
    Curve,
    Image,
    Figure,
    Box { vertical: bool },
    TextLine { vertical: bool },
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Char => "char",
            Kind::Line => "line",
            Kind::Rect => "rect",
            Kind::Curve => "curve",
            Kind::Image => "image",
            Kind::Figure => "figure",
            Kind::Box { vertical: false } => "textboxhorizontal",
            Kind::Box { vertical: true } => "textboxvertical",
            Kind::TextLine { vertical: false } => "textlinehorizontal",
            Kind::TextLine { vertical: true } => "textlinevertical",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Item<'a> {
    Char(&'a LtChar),
    Curve(&'a LtCurve),
    Image(&'a LtImage),
    Figure(&'a LtFigure),
    Box(&'a LtTextBox, &'a Container),
    TextLine(&'a LtTextLine, &'a Container),
}

impl Item<'_> {
    pub fn kind(&self) -> Kind {
        match self {
            Item::Char(_) => Kind::Char,
            Item::Curve(c) => match c.kind {
                CurveKind::Line => Kind::Line,
                CurveKind::Rect => Kind::Rect,
                CurveKind::Curve => Kind::Curve,
            },
            Item::Image(_) => Kind::Image,
            Item::Figure(_) => Kind::Figure,
            Item::Box(b, _) => Kind::Box { vertical: b.vertical },
            Item::TextLine(l, _) => Kind::TextLine { vertical: l.vertical },
        }
    }

    pub fn bbox(&self) -> &Rect {
        match self {
            Item::Char(c) => &c.bbox,
            Item::Curve(c) => &c.bbox,
            Item::Image(i) => &i.bbox,
            Item::Figure(f) => &f.bbox,
            Item::Box(b, _) => &b.bbox,
            Item::TextLine(l, _) => &l.bbox,
        }
    }
}

pub struct Root {
    pub page: LtPage,
    pub geometry: PageGeometry,
    /// `pdf.laparams is not None`: containers become objects themselves.
    pub containers: bool,
}

impl Root {
    pub fn items(&self) -> Vec<Item<'_>> {
        let mut out = Vec::with_capacity(self.page.body.chars.len() + self.page.body.items.len());
        self.for_each_item(|item| out.push(item));
        out
    }

    /// `Page.iter_layout_objects`, without the LTAnnos `parse_objects` drops.
    pub fn for_each_item<'a>(&'a self, mut visit: impl FnMut(Item<'a>)) {
        // An explicit stack: figure nesting comes from the file.
        let mut stack = vec![(&self.page.body, self.page.body.items.iter())];
        while let Some((body, items)) = stack.last_mut() {
            let body = *body;
            match items.next() {
                None => {
                    stack.pop();
                }
                Some(LtItem::Char(i)) => {
                    if let Some(c) = body.chars.get(*i as usize) {
                        visit(Item::Char(c));
                    }
                }
                Some(LtItem::Curve(c)) => visit(Item::Curve(c)),
                Some(LtItem::Image(i)) => visit(Item::Image(i)),
                Some(LtItem::Figure(f)) => {
                    if self.containers {
                        visit(Item::Figure(f));
                    }
                    stack.push((&f.body, f.body.items.iter()));
                }
                Some(LtItem::TextBox(b)) => {
                    if self.containers {
                        visit(Item::Box(b, body));
                    }
                    b.lines.iter().for_each(|l| self.text_line(l, body, &mut visit));
                }
                Some(LtItem::TextLine(l)) => self.text_line(l, body, &mut visit),
            }
        }
    }

    fn text_line<'a>(
        &self,
        line: &'a LtTextLine,
        body: &'a Container,
        visit: &mut impl FnMut(Item<'a>),
    ) {
        if self.containers {
            visit(Item::TextLine(line, body));
        }
        for item in &line.items {
            if let LineItem::Char(i) = item
                && let Some(c) = body.chars.get(*i as usize)
            {
                visit(Item::Char(c));
            }
        }
    }

    /// `Page.point2coord`
    pub fn point(&self, (x, y): Point) -> Point {
        let g = &self.geometry;
        (g.mb_x0 + x, g.mb_top + g.height - y)
    }
}
