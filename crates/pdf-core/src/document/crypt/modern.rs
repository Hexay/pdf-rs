//! Key derivation for revisions 5 and 6 (SHA-2 and AES-256).
use super::Params;
use super::cipher::{aes_cbc_decrypt, aes128_cbc_encrypt};
use crate::document::saslprep::saslprep;
use crate::document::xref::py_slice;
use crate::error::Result;
use sha2::{Digest, Sha256, Sha384, Sha512};

/// `authenticate`: the owner password first, then the user password. None is a wrong password.
pub(super) fn authenticate(
    params: &Params,
    oe: &[u8],
    ue: &[u8],
    password: &str,
) -> Result<Option<Vec<u8>>> {
    let password = normalize(params.revision, password)?;
    let hash = |salt: &[u8], vector: &[u8]| match params.revision {
        5 => digest_r5(&password, salt, vector),
        _ => digest_r6(&password, py_slice(salt, 0, 8), vector),
    };
    let candidates: [(&[u8], &[u8], &[u8]); 2] = [(&params.o, oe, &params.u), (&params.u, ue, b"")];
    for (entry, wrapped_key, vector) in candidates {
        let part = |start, stop| py_slice(entry, start, stop);
        if hash(part(32, 40), vector)[..] == *part(0, 32) {
            let key = hash(part(40, i64::MAX), vector);
            return aes_cbc_decrypt(&key, &[0; 16], wrapped_key).map(Some);
        }
    }
    Ok(None)
}

/// `_normalize_password`: UTF-8, cut at 127 bytes even inside a character.
fn normalize(revision: i64, password: &str) -> Result<Vec<u8>> {
    let mut bytes = match password {
        "" => Vec::new(),
        _ if revision == 6 => saslprep(password)?.into_bytes(),
        _ => password.as_bytes().to_vec(),
    };
    bytes.truncate(127);
    Ok(bytes)
}

/// `_r5_password`
fn digest_r5(password: &[u8], salt: &[u8], vector: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(password);
    hash.update(salt);
    hash.update(vector);
    hash.finalize().into()
}

/// `_r6_password`
fn digest_r6(password: &[u8], salt: &[u8], vector: &[u8]) -> [u8; 32] {
    // k is 32, 48 or 64 bytes long, in a fixed buffer.
    let mut k = [0u8; 64];
    let mut k_len = 32;
    k[..32].copy_from_slice(&digest_r5(password, salt, vector));
    let mut e = Vec::new();
    let mut round = 0;
    let mut last = 0i32;
    while round < 64 || last > round - 32 {
        e.clear();
        for _ in 0..64 {
            e.extend_from_slice(password);
            e.extend_from_slice(&k[..k_len]);
            e.extend_from_slice(vector);
        }
        let mut key = [0; 16];
        let mut iv = [0; 16];
        key.copy_from_slice(&k[..16]);
        iv.copy_from_slice(&k[16..32]);
        aes128_cbc_encrypt(&key, &iv, &mut e);
        k_len = match e[..16].iter().map(|&b| b as u32).sum::<u32>() % 3 {
            0 => store(&mut k, &Sha256::digest(&e)),
            1 => store(&mut k, &Sha384::digest(&e)),
            _ => store(&mut k, &Sha512::digest(&e)),
        };
        last = e[e.len() - 1] as i32;
        round += 1;
    }
    let mut out = [0; 32];
    out.copy_from_slice(&k[..32]);
    out
}

fn store(k: &mut [u8; 64], digest: &[u8]) -> usize {
    k[..digest.len()].copy_from_slice(digest);
    digest.len()
}
