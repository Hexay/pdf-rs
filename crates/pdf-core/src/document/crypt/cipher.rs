//! RC4 and AES-CBC with the exceptions of arcfour.py and `cryptography`.
use crate::error::{PdfError, Result};
use aes::cipher::array::Array;
use aes::cipher::{BlockCipherDecrypt, BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit};
use aes::{Aes128, Aes192, Aes256};

const BAD_KEY_OR_IV: PdfError = PdfError::Raises("ValueError");

pub(super) fn rc4(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err(PdfError::Raises("ZeroDivisionError"));
    }
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    let crypt = |&c: &u8| {
        i = i.wrapping_add(1);
        let a = s[i as usize];
        j = j.wrapping_add(a);
        let b = s[j as usize];
        s[i as usize] = b;
        s[j as usize] = a;
        c ^ s[a.wrapping_add(b) as usize]
    };
    Ok(data.iter().map(crypt).collect())
}

/// `Cipher(AES(key), CBC(iv)).decryptor().update(data)`: a trailing partial block is dropped.
pub(super) fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    fn run<C>(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>>
    where
        C: BlockCipherDecrypt + KeyInit,
        cbc::Decryptor<C>: KeyIvInit + BlockModeDecrypt,
    {
        let mut cipher =
            cbc::Decryptor::<C>::new_from_slices(key, iv).map_err(|_| BAD_KEY_OR_IV)?;
        let mut out = data[..data.len() / 16 * 16].to_vec();
        cipher.decrypt_blocks(Array::slice_as_chunks_mut(&mut out).0);
        Ok(out)
    }
    match key.len() {
        16 => run::<Aes128>(key, iv, data),
        24 => run::<Aes192>(key, iv, data),
        32 => run::<Aes256>(key, iv, data),
        _ => Err(BAD_KEY_OR_IV),
    }
}

/// AES-128-CBC in place; `data` is a whole number of blocks.
pub(super) fn aes128_cbc_encrypt(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8]) {
    let mut cipher = cbc::Encryptor::<Aes128>::new(key.into(), iv.into());
    cipher.encrypt_blocks(Array::slice_as_chunks_mut(data).0);
}
