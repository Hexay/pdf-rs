//! Interpreter calls that pyo3 has no equally direct wrapper for; the gains are for `extract_pages`.
use super::Any;
use pyo3::exceptions::PyRuntimeError;
use pyo3::ffi;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyString, PyTuple, PyType};
use std::mem::transmute;
use std::ptr::null_mut;

/// `object.__new__(cls)`. `PyType_GenericNew` would leave out the inline attribute values.
pub fn new_instance<'py>(cls: &Bound<'py, PyType>) -> PyResult<Any<'py>> {
    static NEW: PyOnceLock<(ffi::newfunc, Py<PyTuple>)> = PyOnceLock::new();
    let py = cls.py();
    let (new, no_args) = NEW.get_or_try_init(py, || {
        // SAFETY: `object` is a static type that is never freed.
        let slot = unsafe { ffi::PyType_GetSlot(&raw mut ffi::PyBaseObject_Type, ffi::Py_tp_new) };
        if slot.is_null() {
            return Err(PyRuntimeError::new_err("object has no tp_new"));
        }
        // SAFETY: the type of this slot.
        Ok((unsafe { transmute::<*mut _, ffi::newfunc>(slot) }, PyTuple::empty(py).unbind()))
    })?;
    // SAFETY: the arguments `type.__call__` passes. 5% fewer instructions than calling `__new__`.
    unsafe {
        let obj = new(cls.as_type_ptr(), no_args.as_ptr(), null_mut());
        Bound::from_owned_ptr_or_err(py, obj)
    }
}

#[inline]
pub fn set<'py>(obj: &Any<'py>, name: &Bound<'py, PyString>, value: &Any<'py>) -> PyResult<()> {
    // SAFETY: live objects. 8% fewer instructions than `setattr`, which looks this function up.
    match unsafe { ffi::PyObject_GenericSetAttr(obj.as_ptr(), name.as_ptr(), value.as_ptr()) } {
        0 => Ok(()),
        _ => Err(PyErr::fetch(obj.py())),
    }
}

/// For a tuple of plain numbers, as the collector itself does on its first pass.
pub fn untracked<'py>(tuple: Bound<'py, PyTuple>) -> Bound<'py, PyTuple> {
    // SAFETY: a live tuple. 7% fewer instructions, as collections skip two of three objects.
    unsafe { ffi::PyObject_GC_UnTrack(tuple.as_ptr().cast()) }
    tuple
}
