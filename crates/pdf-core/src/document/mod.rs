//! pdfdocument.py (xrefs, object streams, security handlers, page labels), pdfpage.py,
//! data_structures.py and the object helpers of pdftypes.py.
//!
//! `store` holds the object graph and caches, `xref`/`xref_load` the cross-reference sections,
//! `value` the `*_value` helpers, `decode` PDFStream.decode, `crypt` the security handlers.
mod crypt;
mod decode;
mod labels;
mod open;
mod page;
mod saslprep;
mod store;
mod text;
mod value;
mod xref;
mod xref_load;

use crate::error::Result;
use crate::num::{Num, Rect};
use crate::object::{Dict, Obj, Stream};
use std::sync::Arc;
use store::{Ctx, Store};

pub use text::decode_text;

/// Must stay Send + Sync: Python holds it across threads.
pub struct Document {
    pub data: Arc<[u8]>,
    pub catalog: Arc<Dict>,
    pub info: Vec<Arc<Dict>>,
    pub is_extractable: bool,
    store: Store,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Document>()
};

/// PDFPage. Boxes are floats after `parse_rect`.
#[derive(Debug, Clone)]
pub struct Page {
    pub objid: i64,
    pub attrs: Arc<Dict>,
    pub label: Option<String>,
    pub resources: Obj,
    pub mediabox: Rect,
    pub cropbox: Rect,
    pub contents: Vec<Obj>,
    pub rotate: i64,
}

impl Document {
    pub fn open(data: Arc<[u8]>, password: &str) -> Result<Document> {
        open::open(data, password)
    }
    /// `PDFObjRef.resolve`: a missing object resolves to `Obj::Null`.
    pub fn get_object(&self, objid: i64) -> Result<Obj> {
        self.ctx().resolve(objid)
    }
    pub fn resolve1(&self, o: &Obj) -> Result<Obj> {
        self.ctx().resolve1(o)
    }
    /// Unlike the original, leaves the cached dicts untouched.
    pub fn resolve_all(&self, o: &Obj) -> Result<Obj> {
        self.ctx().resolve_all(o)
    }
    // The `*_value` helpers with settings.STRICT == False: a wrong type gives the empty default.
    pub fn int_value(&self, o: &Obj) -> Result<i64> {
        self.ctx().int_value(o)
    }
    /// Ints give the default 0.0, as in the original.
    pub fn float_value(&self, o: &Obj) -> Result<f64> {
        self.ctx().float_value(o)
    }
    pub fn num_value(&self, o: &Obj) -> Result<Num> {
        self.ctx().num_value(o)
    }
    pub fn str_value(&self, o: &Obj) -> Result<Arc<[u8]>> {
        self.ctx().str_value(o)
    }
    pub fn list_value(&self, o: &Obj) -> Result<Arc<Vec<Obj>>> {
        self.ctx().list_value(o)
    }
    pub fn dict_value(&self, o: &Obj) -> Result<Arc<Dict>> {
        self.ctx().dict_value(o)
    }
    pub fn stream_value(&self, o: &Obj) -> Result<Arc<Stream>> {
        self.ctx().stream_value(o)
    }
    /// Decrypted and filtered bytes (`PDFStream.get_data`), cached on the stream.
    pub fn stream_data(&self, s: &Stream) -> Result<Arc<[u8]>> {
        self.ctx().stream_data(s)
    }
    /// `PDFPage.create_pages`
    pub fn pages(&self) -> Result<Vec<Page>> {
        page::create_pages(&self.ctx(), &self.catalog)
    }
    /// Trailers in `PDFDocument.xrefs` order.
    pub fn trailers(&self) -> impl Iterator<Item = &Dict> {
        self.store.xrefs.iter().map(|x| x.trailer())
    }
    /// `get_objids()` of every xref section, in order.
    pub fn xref_objids(&self) -> Result<Vec<Vec<i64>>> {
        self.store.xrefs.iter().map(|x| x.objids()).collect()
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx::root(&self.store)
    }
}
