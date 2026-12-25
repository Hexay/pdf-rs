//! `init_resources`, `PDFResourceManager.get_font` and pdfcolor.py.
use super::ColorSpace;
use super::convert::{find_key, truthy};
use super::env::{Env, dict_value, list_value, resolve, stream_value};
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj};
use std::sync::{Arc, OnceLock};

const PREDEFINED: [(&str, i64); 9] = [
    ("DeviceGray", 1),
    ("CalRGB", 3),
    ("CalGray", 1),
    ("Lab", 3),
    ("DeviceRGB", 3),
    ("DeviceCMYK", 4),
    ("Separation", 1),
    ("Indexed", 1),
    ("Pattern", 1),
];
pub(super) const GRAY: usize = 0;
pub(super) const RGB: usize = 4;
pub(super) const CMYK: usize = 5;

/// `ncomponents` of an ICCBased space whose /N is not an int. Never reaches a device.
const BAD_NCOMPONENTS: i64 = i64::MIN;

type Spaces = [Arc<ColorSpace>; PREDEFINED.len()];

pub(super) fn predefined() -> &'static Spaces {
    static SPACES: OnceLock<Spaces> = OnceLock::new();
    SPACES.get_or_init(|| {
        PREDEFINED.map(|(name, ncomponents)| Arc::new(ColorSpace { name: name.into(), ncomponents }))
    })
}

pub(super) struct Resources<F> {
    pub raw: Obj,
    fonts: Vec<(Arc<str>, Arc<F>)>,
    xobjects: Arc<Dict>,
    /// Indexed like PREDEFINED: a resource may redefine these names.
    spaces: Spaces,
    extra_spaces: Vec<(Arc<str>, Arc<ColorSpace>)>,
}

impl<F> Resources<F> {
    pub fn load<E: Env<Font = F>>(env: &mut E, raw: Obj) -> Result<Self> {
        let mut res = Resources {
            raw,
            fonts: Vec::new(),
            xobjects: Arc::default(),
            spaces: predefined().clone(),
            extra_spaces: Vec::new(),
        };
        if !truthy(&res.raw) {
            return Ok(res);
        }
        let dict = dict_value(env, &res.raw)?;
        for (key, value) in &dict.entries {
            match &**key {
                "Font" => {
                    for (id, spec) in &dict_value(env, value)?.entries {
                        res.fonts.push((id.clone(), get_font(env, spec)?));
                    }
                }
                "ColorSpace" => {
                    for (id, spec) in &dict_value(env, value)?.entries {
                        let spec = resolve(env, spec)?;
                        if let Some(space) = parse_space(env, &spec)? {
                            res.define_space(id, space);
                        }
                    }
                }
                "ProcSet" => {
                    list_value(env, value)?;
                }
                "XObject" => res.xobjects = dict_value(env, value)?,
                _ => {}
            }
        }
        Ok(res)
    }

    fn define_space(&mut self, id: &Arc<str>, space: Arc<ColorSpace>) {
        match PREDEFINED.iter().position(|(name, _)| *name == &**id) {
            Some(i) => self.spaces[i] = space,
            None => self.extra_spaces.push((id.clone(), space)),
        }
    }

    pub fn device_space(&self, index: usize) -> Result<&Arc<ColorSpace>> {
        check_space(&self.spaces[index])
    }

    pub fn space(&self, name: &Obj) -> Result<Option<&Arc<ColorSpace>>> {
        let names = PREDEFINED.iter().map(|(n, _)| *n);
        let found = find_key(name, names.chain(self.extra_spaces.iter().map(|(n, _)| &**n)))?;
        let Some(i) = found else { return Ok(None) };
        let space = self.spaces.get(i).unwrap_or_else(|| &self.extra_spaces[i - PREDEFINED.len()].1);
        check_space(space).map(Some)
    }

    #[inline]
    pub fn font(&self, name: &Obj) -> Result<Option<&Arc<F>>> {
        Ok(find_key(name, self.fonts.iter().map(|(n, _)| &**n))?.map(|i| &self.fonts[i].1))
    }

    pub fn xobject(&self, name: &Obj) -> Result<Option<&(Arc<str>, Obj)>> {
        let entries = &self.xobjects.entries;
        Ok(find_key(name, entries.iter().map(|(n, _)| &**n))?.map(|i| &entries[i]))
    }
}

fn check_space(space: &Arc<ColorSpace>) -> Result<&Arc<ColorSpace>> {
    if space.ncomponents == BAD_NCOMPONENTS {
        return Err(PdfError::Unsupported("ICCBased /N is not an int"));
    }
    Ok(space)
}

fn get_font<E: Env>(env: &mut E, spec: &Obj) -> Result<Arc<E::Font>> {
    // Object 0 is falsy in the original, hence never cached.
    let objid = match spec {
        Obj::Ref(id) if *id != 0 => Some(*id),
        _ => None,
    };
    if let Some(id) = objid
        && let Some(font) = env.font_cache().0.get(&id)
    {
        return Ok(font.clone());
    }
    let dict = dict_value(env, spec)?;
    let font = Arc::new(env.load_font(&dict)?);
    if let Some(id) = objid
        && let (cache, true) = env.font_cache()
    {
        cache.insert(id, font.clone());
    }
    Ok(font)
}

fn parse_space<E: Env>(env: &mut E, spec: &Obj) -> Result<Option<Arc<ColorSpace>>> {
    let (head, param) = match spec {
        Obj::Array(a) => (a.first().ok_or(PdfError::Raises("IndexError"))?, a.get(1)),
        _ => (spec, None),
    };
    let make = |name: &str, ncomponents| {
        Ok(Some(Arc::new(ColorSpace { name: name.into(), ncomponents })))
    };
    if let Some(param) = param {
        if head.is_name("ICCBased") {
            let stream = stream_value(env, param)?;
            let n = stream.as_ref().and_then(|s| s.attrs.get("N"));
            return match n.ok_or(PdfError::Raises("PDFKeyError"))? {
                Obj::Int(n) if *n != BAD_NCOMPONENTS => make("ICCBased", *n),
                _ => make("ICCBased", BAD_NCOMPONENTS),
            };
        }
        if head.is_name("DeviceN") {
            return make("DeviceN", list_value(env, param)?.len() as i64);
        }
    }
    let index = PREDEFINED.iter().position(|(name, _)| head.is_name(name));
    Ok(index.map(|i| predefined()[i].clone()))
}
