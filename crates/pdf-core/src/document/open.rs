//! `PDFDocument.__init__`
use super::Document;
use super::crypt::Handler;
use super::store::{Ctx, SYNTAX, Store};
use super::xref::XRef;
use super::xref_load::{NO_VALID_XREF, find_xref, load_fallback, read_xref_from};
use crate::error::{PdfError, Result};
use std::sync::Arc;

pub(super) fn open(data: Arc<[u8]>, password: &str) -> Result<Document> {
    let mut store = Store::new(data.clone());
    let loaded = find_xref(&data).and_then(|pos| read_xref_from(&mut store, pos, &mut Vec::new()));
    match loaded {
        Err(e) if e == NO_VALID_XREF => {
            store.fallback = true;
            let table = load_fallback(&Ctx::root(&store))?;
            store.xrefs.push(XRef::Table(table));
        }
        other => other?,
    }

    let mut info = Vec::new();
    let mut is_extractable = true;
    for i in 0..store.xrefs.len() {
        let trailer = store.xrefs[i].trailer();
        let get = |key| trailer.get(key).cloned();
        let (encrypt, id) = (get("Encrypt"), get("ID"));
        let (trailer_info, root) = (get("Info"), get("Root"));

        if let Some(encrypt) = encrypt {
            let ctx = Ctx::root(&store);
            let id = id.map(|id| ctx.list_value(&id)).transpose()?;
            let param = ctx.dict_value(&encrypt)?;
            let handler = Handler::new(&ctx, id.as_deref().map(|v| &v[..]), &param, password)?;
            // Streams keep the handler they were parsed under; one per document is enough here.
            if store.handler.as_deref().is_some_and(|old| *old != handler) {
                return Err(PdfError::Unsupported("trailers with different encryption"));
            }
            is_extractable = handler.is_extractable();
            store.handler = Some(Arc::new(handler));
            store.fallback = false;
        }
        if let Some(trailer_info) = trailer_info {
            info.push(Ctx::root(&store).dict_value(&trailer_info)?);
        }
        if let Some(root) = root {
            let catalog = Ctx::root(&store).dict_value(&root)?;
            return Ok(Document { data, catalog, info, is_extractable, store });
        }
    }
    Err(SYNTAX)
}
