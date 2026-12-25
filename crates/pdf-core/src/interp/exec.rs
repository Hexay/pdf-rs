//! PDFPageInterpreter: state, `execute` and `do_Do`. Operators are in `ops`.
use super::convert::{check_matrix_ints, exact_nums, truthy};
use super::env::{Content, Env, dict_value, list_value, stream_value};
use super::resources::Resources;
use super::text::{TextSeq, TextState};
use super::{Device, GraphicState, PathOp};
use crate::error::{PdfError, Result};
use crate::num::{MATRIX_IDENTITY, Matrix, Num, Rect, mult_matrix};
use crate::object::{Obj, Stream};
use crate::parser::Operator;
use std::sync::Arc;

/// Deeper form nesting is left to the original, which hits its recursion limit further on.
const MAX_DEPTH: usize = 100;

const UNIT_SQUARE: Rect = [Num::ZERO, Num::ZERO, Num::ONE, Num::ONE];

/// State shared by an interpreter and its sub-interpreters.
pub(super) struct Shared<'a, E: Env, D> {
    pub env: &'a mut E,
    pub device: &'a mut D,
    /// `device.ctm`. A form leaves its own matrix here, which text shown after it then uses.
    pub device_ctm: Matrix,
    /// Ids of the streams being executed, outermost first.
    pub active: Vec<i64>,
    pub depth: usize,
    pub cids: Vec<i64>,
    /// `rsrcmgr.get_font(None, {})`
    pub default_font: Option<Arc<E::Font>>,
}

pub(super) struct Interp<'s, 'a, E: Env, D> {
    pub cx: &'s mut Shared<'a, E, D>,
    pub res: Arc<Resources<E::Font>>,
    pub ctm: Matrix,
    pub text: TextState<E::Font>,
    pub gs: Arc<GraphicState>,
    pub gstack: Vec<(Matrix, TextState<E::Font>, Arc<GraphicState>)>,
    pub path: Vec<PathOp>,
    pub args: Vec<Obj>,
}

/// `render_contents` for any environment.
pub fn run_contents<E: Env, D: Device<E::Font>>(
    env: &mut E,
    device: &mut D,
    resources: &Obj,
    streams: &[Obj],
    ctm: &Matrix,
) -> Result<()> {
    check_matrix_ints(ctm)?;
    let res = Arc::new(Resources::load(env, resources.clone())?);
    let mut cx = Shared {
        env,
        device,
        device_ctm: *ctm,
        active: Vec::new(),
        depth: 0,
        cids: Vec::new(),
        default_font: None,
    };
    Interp::run(&mut cx, res, streams, *ctm)
}

impl<'s, 'a, E: Env, D: Device<E::Font>> Interp<'s, 'a, E, D> {
    fn run(
        cx: &'s mut Shared<'a, E, D>,
        res: Arc<Resources<E::Font>>,
        streams: &[Obj],
        ctm: Matrix,
    ) -> Result<()> {
        let mut interp = Interp {
            cx,
            res,
            ctm,
            text: TextState::new(),
            gs: Arc::new(GraphicState::default()),
            gstack: Vec::new(),
            path: Vec::new(),
            args: Vec::new(),
        };
        interp.set_ctm(ctm);
        interp.execute(streams)
    }

    pub fn set_ctm(&mut self, ctm: Matrix) {
        self.ctm = ctm;
        self.cx.device_ctm = ctm;
        self.cx.device.set_ctm(&ctm);
    }

    fn execute(&mut self, streams: &[Obj]) -> Result<()> {
        let parents = self.cx.active.len();
        let mut valid = Vec::with_capacity(streams.len());
        for obj in streams {
            if let Some(stream) = stream_value(self.cx.env, obj)?
                && let Some(id) = stream.objid
                && !self.cx.active[..parents].contains(&id)
            {
                self.cx.active.push(id);
                valid.push(stream);
            }
        }
        if !valid.is_empty() {
            let mut content = self.cx.env.content(&valid)?;
            while let Some(operator) = content.next_operator(&mut self.args)? {
                match operator {
                    Operator::Word(name) => self.operator(name)?,
                    Operator::Owned(name) => self.operator(&name)?,
                    Operator::Show(pieces) => self.show(TextSeq::Pieces(pieces))?,
                }
            }
        }
        self.cx.active.truncate(parents);
        Ok(())
    }

    pub fn do_xobject(&mut self, name: &Obj) -> Result<()> {
        let res = self.res.clone();
        let Some((name, xobj)) = res.xobject(name)? else { return Ok(()) };
        let Some(xobj) = stream_value(self.cx.env, xobj)? else { return Ok(()) };
        let Some(subtype) = xobj.attrs.get("Subtype") else { return Ok(()) };
        if subtype.is_name("Form") && xobj.attrs.contains("BBox") {
            self.do_form(name, xobj)
        } else if subtype.is_name("Image")
            && xobj.attrs.contains("Width")
            && xobj.attrs.contains("Height")
        {
            self.do_image(name, &xobj)
        } else {
            Ok(())
        }
    }

    pub fn do_image(&mut self, name: &str, stream: &Arc<Stream>) -> Result<()> {
        self.cx.device.begin_figure(name, &UNIT_SQUARE, &MATRIX_IDENTITY)?;
        self.cx.device.render_image(name, stream)?;
        self.cx.device.end_figure()
    }

    fn do_form(&mut self, name: &str, xobj: Arc<Stream>) -> Result<()> {
        let bbox = list_value(self.cx.env, xobj.attrs.get("BBox").unwrap_or(&Obj::Null))?;
        let matrix = match xobj.attrs.get("Matrix") {
            Some(m) => Some(list_value(self.cx.env, m)?),
            None => None,
        };
        let own = match xobj.attrs.get("Resources") {
            Some(r) if truthy(r) => Some(Obj::Dict(dict_value(self.cx.env, r)?)),
            // `self.resources.copy()` exists on dicts and lists only.
            _ if matches!(self.res.raw, Obj::Dict(_) | Obj::Array(_)) => None,
            _ => return Err(PdfError::Raises("AttributeError")),
        };
        let matrix = matrix.map_or(Ok(MATRIX_IDENTITY), |m| exact_nums(&m))?;
        let bbox = exact_nums(&bbox)?;
        check_matrix_ints(&matrix)?;
        let ctm = mult_matrix(&matrix, &self.ctm);
        check_matrix_ints(&ctm)?;
        if self.cx.depth >= MAX_DEPTH {
            return Err(PdfError::Unsupported("deeply nested forms"));
        }
        self.cx.device.begin_figure(name, &bbox, &matrix)?;
        let res = match own {
            Some(raw) => Arc::new(Resources::load(self.cx.env, raw)?),
            None => self.res.clone(),
        };
        self.cx.depth += 1;
        Interp::run(self.cx, res, &[Obj::Stream(xobj)], ctm)?;
        self.cx.depth -= 1;
        self.cx.device.end_figure()
    }
}
