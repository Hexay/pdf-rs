//! Keeps the cyclic garbage collector off while a page is built: a new page holds no garbage, and
//! every pass over its many objects is wasted.
use pdf_core::object::{Name, Obj};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use std::cell::Cell;

struct Functions {
    is_enabled: Py<PyAny>,
    enable: Py<PyAny>,
    disable: Py<PyAny>,
}

fn functions(py: Python<'_>) -> PyResult<&'static Functions> {
    static CELL: PyOnceLock<Functions> = PyOnceLock::new();
    CELL.get_or_try_init(py, || {
        let gc = py.import("gc")?;
        Ok(Functions {
            is_enabled: gc.getattr("isenabled")?.unbind(),
            enable: gc.getattr("enable")?.unbind(),
            disable: gc.getattr("disable")?.unbind(),
        })
    })
}

/// The collector is off from `new` to drop, except during `outside`. The switch is process-wide,
/// so no Python code may run in between: it could let another thread see or change it.
pub struct Pause<'py> {
    py: Python<'py>,
    gc: &'static Functions,
    /// False when the caller had disabled the collector.
    active: Cell<bool>,
}

impl<'py> Pause<'py> {
    pub fn new(py: Python<'py>) -> PyResult<Self> {
        let pause = Pause { py, gc: functions(py)?, active: Cell::new(false) };
        pause.start()?;
        Ok(pause)
    }

    fn start(&self) -> PyResult<()> {
        if self.gc.is_enabled.bind(self.py).call0()?.is_truthy()? {
            self.gc.disable.bind(self.py).call0()?;
            self.active.set(true);
        }
        Ok(())
    }

    fn stop(&self) -> PyResult<()> {
        if self.active.replace(false) {
            self.gc.enable.bind(self.py).call0()?;
        }
        Ok(())
    }

    /// For work that runs Python code.
    pub fn outside<T>(&self, work: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
        self.stop()?;
        let result = work();
        self.start()?;
        result
    }
}

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        if let Err(e) = self.stop() {
            e.write_unraisable(self.py, None);
        }
    }
}

/// Whether `obj_to_py` calls pdfminer's own functions for this object.
pub fn runs_python(obj: &Obj) -> bool {
    match obj {
        Obj::Name(Name::Str(_) | Name::Bytes(_)) | Obj::Keyword(_) => true,
        Obj::Array(items) => items.iter().any(runs_python),
        Obj::Dict(d) => d.entries.iter().any(|(_, v)| runs_python(v)),
        Obj::Stream(s) => s.attrs.entries.iter().any(|(_, v)| runs_python(v)),
        _ => false,
    }
}
