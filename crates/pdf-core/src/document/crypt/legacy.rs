//! Key derivation for revisions 2, 3 and 4 (MD5 and RC4).
use super::Params;
use super::cipher::rc4;
use crate::document::xref::py_slice;
use crate::error::{PdfError, Result};
use md5::{Digest, Md5};

const PADDING: [u8; 32] = *b"(\xbfN^Nu\x8aAd\x00NV\xff\xfa\x01\x08..\x00\xb6\xd0h>\x80/\x0c\xa9\xfedSiz";

/// `authenticate`: the user password first, then the owner password. None is a wrong password.
pub(super) fn authenticate(
    params: &Params,
    docid: &[u8],
    password: &str,
) -> Result<Option<Vec<u8>>> {
    let latin1: Option<Vec<u8>> = password.chars().map(|c| u8::try_from(c).ok()).collect();
    let password = latin1.ok_or(PdfError::Raises("UnicodeEncodeError"))?;
    match user_key(params, docid, &password)? {
        None => user_key(params, docid, &user_password(params, &password)?),
        key => Ok(key),
    }
}

/// `authenticate_user_password`
fn user_key(params: &Params, docid: &[u8], password: &[u8]) -> Result<Option<Vec<u8>>> {
    let key = encryption_key(params, docid, password)?;
    let ok = if params.revision == 2 {
        rc4(&key, &PADDING)? == *params.u
    } else {
        let mut hash = Md5::new();
        hash.update(PADDING);
        hash.update(docid);
        let mut result = rc4(&key, &hash.finalize())?;
        for i in 1..20 {
            result = rc4(&xor(&key, i), &result)?;
        }
        result[..] == params.u[..params.u.len().min(16)]
    };
    Ok(ok.then_some(key))
}

/// `compute_encryption_key`
fn encryption_key(params: &Params, docid: &[u8], password: &[u8]) -> Result<Vec<u8>> {
    let permissions =
        u32::try_from(params.permissions).map_err(|_| PdfError::Raises("struct.error"))?;
    let mut hash = Md5::new();
    hash.update(pad(password));
    hash.update(&params.o);
    hash.update(permissions.to_le_bytes());
    hash.update(docid);
    if params.revision >= 4 && !params.encrypt_metadata {
        hash.update([0xff; 4]);
    }
    let mut result: [u8; 16] = hash.finalize().into();
    let len = key_len(params);
    if params.revision >= 3 {
        for _ in 0..50 {
            result = Md5::digest(py_slice(&result, 0, len)).into();
        }
    }
    Ok(py_slice(&result, 0, len).to_vec())
}

/// The user password recovered with the owner password (`authenticate_owner_password`).
fn user_password(params: &Params, password: &[u8]) -> Result<Vec<u8>> {
    let mut hash: [u8; 16] = Md5::digest(pad(password)).into();
    if params.revision >= 3 {
        for _ in 0..50 {
            hash = Md5::digest(hash).into();
        }
    }
    let key = py_slice(&hash, 0, key_len(params));
    if params.revision == 2 {
        return rc4(key, &params.o);
    }
    let mut result = params.o.to_vec();
    for i in (0..20).rev() {
        result = rc4(&xor(key, i), &result)?;
    }
    Ok(result)
}

/// Slice end in bytes; may be negative, which Python counts from the end.
fn key_len(params: &Params) -> i64 {
    if params.revision == 2 { 5 } else { params.length.div_euclid(8) }
}

/// `(password + PADDING)[:32]`
fn pad(password: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    for (slot, &c) in out.iter_mut().zip(password.iter().chain(&PADDING)) {
        *slot = c;
    }
    out
}

fn xor(key: &[u8], i: u8) -> Vec<u8> {
    key.iter().map(|c| c ^ i).collect()
}
