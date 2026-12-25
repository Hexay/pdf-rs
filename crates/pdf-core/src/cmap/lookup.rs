//! `CMapDB._load_data`: which bundled file a name resolves to.
//!
//! The original joins the name to its cmap directory, resolves the path and requires the result to
//! stay inside, so `x/../H` finds `H`. We resolve lexically; a path that leaves the directory (or is
//! absolute) and could only be inside again by naming the installation directory is Unsupported.
use super::embedded::{self, Entry};
use crate::error::{PdfError, Result};
use std::path::Path;

const DEFAULT_CMAP_PATH: &str = "/usr/share/pdfminer/";
const AMBIGUOUS: PdfError = PdfError::Unsupported("cmap name depends on the file system");

fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// Ok(None) is CMapNotFound.
pub(super) fn load_data(name: &str) -> Result<Option<&'static Entry>> {
    if std::env::var_os("CMAP_PATH").is_some() || Path::new(DEFAULT_CMAP_PATH).exists() {
        return Err(PdfError::Unsupported("external cmap directory"));
    }
    if name.contains('\0') { resolve(&name.replace('\0', "")) } else { resolve(name) }
}

fn resolve(name: &str) -> Result<Option<&'static Entry>> {
    let has_drive = cfg!(windows) && name.contains(':');
    if !has_drive && !name.contains(is_separator) {
        return find_file(name);
    }
    // Win32 strips trailing dots and spaces, and realpath() raises for some such paths.
    let odd = |p: &str| p.ends_with(['.', ' ']) && p != "." && p != "..";
    if cfg!(windows) && name.split(is_separator).any(odd) {
        return Err(AMBIGUOUS);
    }
    let file = name.rsplit(|c| is_separator(c) || (has_drive && c == ':')).next().unwrap_or(name);
    if matches!(find_file(file), Ok(None)) {
        return Ok(None);
    }
    if has_drive || name.starts_with(is_separator) {
        return Err(AMBIGUOUS);
    }

    let mut ups = 0;
    let mut stack: Vec<&str> = Vec::new();
    for part in name.split(is_separator) {
        match part {
            "" | "." => {}
            ".." if stack.pop().is_none() => ups += 1,
            ".." => {}
            _ => stack.push(part),
        }
    }
    match (ups, stack.len()) {
        (0, 1) => find_file(file),
        (0, _) | (_, 1) => Ok(None),
        (ups, depth) if depth > ups + 1 => Ok(None),
        _ => Err(AMBIGUOUS),
    }
}

fn find_file(name: &str) -> Result<Option<&'static Entry>> {
    if let Some(entry) = embedded::find(name) {
        return Ok(Some(entry));
    }
    let ignores_case = cfg!(any(windows, target_os = "macos"));
    if ignores_case && embedded::find_ignoring_case(name).is_some() {
        return Err(AMBIGUOUS);
    }
    // APFS and HFS+ also fold some non-ASCII characters to ASCII.
    if cfg!(target_os = "macos") && !name.is_ascii() {
        return Err(AMBIGUOUS);
    }
    Ok(None)
}
