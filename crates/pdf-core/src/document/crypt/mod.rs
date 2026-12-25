//! PDFStandardSecurityHandler (V1, V2), V4 and V5.
mod cipher;
mod legacy;
mod modern;

use super::store::{Ctx, TYPE_ERROR};
use super::value::truthy;
use crate::error::{PdfError, Result};
use crate::object::{Dict, Name, Obj};
use md5::{Digest, Md5};
use std::borrow::Cow;
use std::sync::Arc;

const ENCRYPTION_ERROR: PdfError = PdfError::Raises("PDFEncryptionError");
const PASSWORD_INCORRECT: PdfError = PdfError::Raises("PDFPasswordIncorrect");
const KEY_ERROR: PdfError = PdfError::Raises("KeyError");
const STRUCT_ERROR: PdfError = PdfError::Raises("struct.error");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Rc4,
    Aes128,
    Aes256,
    Identity,
}

#[derive(PartialEq)]
pub(crate) struct Handler {
    key: Vec<u8>,
    method: Method,
    permissions: i64,
    /// Streams of /Type /Metadata stay as they are (V4 and later, /EncryptMetadata false).
    skip_metadata: bool,
}

/// `init_params`, common part.
struct Params {
    revision: i64,
    permissions: i64,
    o: Arc<[u8]>,
    u: Arc<[u8]>,
    /// /Length in bits
    length: i64,
    encrypt_metadata: bool,
}

impl Handler {
    /// `_initialize_password`. `docid` None is a trailer without /ID.
    pub fn new(
        ctx: &Ctx<'_>,
        docid: Option<&[Obj]>,
        param: &Dict,
        password: &str,
    ) -> Result<Handler> {
        if !param.get("Filter").is_some_and(|f| f.is_name("Standard")) {
            return Err(ENCRYPTION_ERROR);
        }
        let version = ctx.int_or(param, "V", 0)?;
        if !matches!(version, 1 | 2 | 4 | 5) {
            return Err(ENCRYPTION_ERROR);
        }
        let need = |key| param.get(key).ok_or(KEY_ERROR);
        let p = ctx.int_value(need("P")?)?;
        let mut params = Params {
            revision: ctx.int_value(need("R")?)?,
            // uint_value(P, 32)
            permissions: if p > 0 { p } else { p + (1 << 32) },
            o: ctx.str_value(need("O")?)?,
            u: ctx.str_value(need("U")?)?,
            length: ctx.int_or(param, "Length", 40)?,
            encrypt_metadata: true,
        };
        let method = if version >= 4 {
            params.length = 128;
            params.encrypt_metadata = param.get("EncryptMetadata").is_none_or(truthy);
            crypt_filter(ctx, param, version)?
        } else {
            Method::Rc4
        };
        let key = if version == 5 {
            let oe = ctx.str_value(need("OE")?)?;
            let ue = ctx.str_value(need("UE")?)?;
            if !matches!(params.revision, 5 | 6) {
                return Err(ENCRYPTION_ERROR);
            }
            modern::authenticate(&params, &oe, &ue, password)?
        } else {
            let supported: &[i64] = if version == 4 { &[4] } else { &[2, 3] };
            if !supported.contains(&params.revision) {
                return Err(ENCRYPTION_ERROR);
            }
            legacy::authenticate(&params, first_id(docid)?, password)?
        };
        Ok(Handler {
            key: key.ok_or(PASSWORD_INCORRECT)?,
            method,
            permissions: params.permissions,
            skip_metadata: !params.encrypt_metadata,
        })
    }

    pub fn is_extractable(&self) -> bool {
        self.permissions & 16 != 0
    }

    /// `decrypt`; `attrs` are given for streams only.
    pub fn decrypt<'d>(
        &self,
        objid: i64,
        genno: i64,
        data: &'d [u8],
        attrs: Option<&Dict>,
    ) -> Result<Cow<'d, [u8]>> {
        if let (true, Some(attrs)) = (self.skip_metadata, attrs)
            && attrs.get("Type").is_some_and(|t| t.is_name("Metadata"))
        {
            return Ok(Cow::Borrowed(data));
        }
        Ok(match self.method {
            Method::Identity => Cow::Borrowed(data),
            Method::Rc4 => {
                let (key, len) = self.object_key(objid, genno, b"")?;
                Cow::Owned(cipher::rc4(&key[..len], data)?)
            }
            Method::Aes128 => {
                let (key, len) = self.object_key(objid, genno, b"sAlT")?;
                Cow::Owned(decrypt_aes(&key[..len], data)?)
            }
            Method::Aes256 => Cow::Owned(decrypt_aes(&self.key, data)?),
        })
    }

    /// Per-object key and its length.
    fn object_key(&self, objid: i64, genno: i64, salt: &[u8]) -> Result<([u8; 16], usize)> {
        let objid = u32::try_from(objid).map_err(|_| STRUCT_ERROR)?;
        let genno = u32::try_from(genno).map_err(|_| STRUCT_ERROR)?;
        let mut hash = Md5::new();
        hash.update(&self.key);
        hash.update(&objid.to_le_bytes()[..3]);
        hash.update(&genno.to_le_bytes()[..2]);
        hash.update(salt);
        let len = self.key.len() + 5 + salt.len();
        Ok((hash.finalize().into(), len.min(16)))
    }
}

fn decrypt_aes(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let (iv, ciphertext) = data.split_at(data.len().min(16));
    let mut out = cipher::aes_cbc_decrypt(key, iv, ciphertext)?;
    unpad_aes(&mut out);
    Ok(out)
}

fn unpad_aes(data: &mut Vec<u8>) {
    let Some(&padding) = data.last() else { return };
    // A zero "padding" byte selects nothing but still drops everything: x[:-0] is empty.
    let keep = match padding {
        0 if data.iter().all(|&b| b == 0) => 0,
        1..=16 if data.ends_with(&[padding; 16][..padding as usize]) => {
            data.len() - padding as usize
        }
        _ => return,
    };
    data.truncate(keep);
}

/// The method behind /StmF and /StrF, once every entry of /CF is known to be supported.
fn crypt_filter(ctx: &Ctx<'_>, param: &Dict, version: i64) -> Result<Method> {
    let filters = param.get("CF").map_or(Ok(Arc::default()), |cf| ctx.dict_value(cf))?;
    let name = |key| match param.get(key) {
        Some(Obj::Name(Name::Str(name))) => Ok(name),
        Some(_) => Err(PdfError::Unsupported("crypt filter is not a name")),
        None => Err(KEY_ERROR),
    };
    let wanted = name("StmF")?;
    if wanted != name("StrF")? {
        return Err(ENCRYPTION_ERROR);
    }
    let mut found = None;
    for (key, filter) in &filters.entries {
        let Obj::Dict(filter) = filter else { return Err(TYPE_ERROR) };
        let cfm = filter.get("CFM").ok_or(KEY_ERROR)?;
        let method = match version {
            5 if cfm.is_name("AESV3") => Method::Aes256,
            4 if cfm.is_name("V2") => Method::Rc4,
            4 if cfm.is_name("AESV2") => Method::Aes128,
            _ => return Err(ENCRYPTION_ERROR),
        };
        if key == wanted {
            found = Some(method);
        }
    }
    if &**wanted == "Identity" {
        found = Some(Method::Identity);
    }
    found.ok_or(ENCRYPTION_ERROR)
}

/// `self.docid[0]`, used unresolved.
fn first_id(docid: Option<&[Obj]>) -> Result<&[u8]> {
    match docid {
        None => Ok(b""),
        Some([]) => Err(PdfError::Raises("IndexError")),
        Some([Obj::Str(id), ..]) => Ok(id),
        Some(_) => Err(TYPE_ERROR),
    }
}
