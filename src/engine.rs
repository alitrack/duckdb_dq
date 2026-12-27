//! Each registration owns a separate secondary connection. DuckDB callbacks
//! cannot issue queries on the connection that is executing the statement.
use libduckdb_sys::*;
use quack_rs::{connection::Connection, prelude::ExtensionError, table::BindInfo};
use std::cell::RefCell;
use std::error::Error;
use std::ffi::{c_void, CStr, CString};
use std::mem;
use std::ptr;
use std::sync::{Arc, Mutex};

struct Handle(duckdb_connection);
// SAFETY: a handle can move between threads but is only used under its mutex.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { duckdb_disconnect(&mut self.0) };
    }
}

#[derive(Clone)]
pub(crate) struct Engine(Arc<Mutex<Option<Handle>>>);

// Only the synchronous callback can see its own engine. Never fall back to
// another database, including on a worker thread or after an error.
thread_local! {
    static CURRENT: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        CURRENT.with(|slot| slot.take());
    }
}

impl Engine {
    pub fn connect(con: &Connection) -> Result<Self, ExtensionError> {
        // The database pointer is only valid inside extension initialization.
        let mut raw = ptr::null_mut();
        if unsafe { duckdb_connect(con.as_raw_database(), &mut raw) } != DuckDBSuccess {
            return Err(ExtensionError::new("cannot open DQ secondary connection"));
        }
        Ok(Self(Arc::new(Mutex::new(Some(Handle(raw))))))
    }

    pub fn scope<T>(&self, f: impl FnOnce() -> T) -> Result<T, ExtensionError> {
        CURRENT.with(|slot| {
            if slot.borrow().is_some() {
                return Err(ExtensionError::new("nested DQ calls are unsupported"));
            }
            slot.replace(Some(self.clone()));
            let _reset = Reset;
            Ok(f())
        })
    }

    pub fn bind<S>(&self, f: impl Fn(&BindInfo) -> Result<S, ExtensionError> + Send + Sync + 'static)
        -> impl Fn(&BindInfo) -> Result<S, ExtensionError> + Send + Sync + 'static
    {
        let engine = self.clone();
        move |info| engine.scope(|| f(info))?
    }

    // The catalog owns our callbacks and the connection retains the database.
    // Break that cycle before the host closes its last connection.
    pub fn disconnect(&self) -> bool {
        let Ok(mut guard) = self.0.try_lock() else { return false };
        let handle = guard.take();
        drop(guard);
        drop(handle);
        true
    }

    pub fn scalar_data(&self) -> *mut c_void {
        Box::into_raw(Box::new(self.clone())).cast()
    }
}

// SAFETY: registered exactly once for each Box allocated by scalar_data.
pub(crate) unsafe extern "C" fn destroy_engine(data: *mut c_void) {
    unsafe { drop(Box::from_raw(data.cast::<Engine>())) };
}

fn with_conn<T>(
    f: impl FnOnce(&mut duckdb_connection) -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let engine = CURRENT.with(|slot| slot.borrow().clone()).ok_or("missing DQ context")?;
    let mut guard = engine.0.lock().map_err(|_| "DQ connection unavailable")?;
    let handle = guard.as_mut().ok_or("DQ connection has been disconnected")?;
    f(&mut handle.0)
}

/// Run a query and return all rows as Vec<Vec<String>> (NULL → empty string).
pub fn run_query_rows(sql: &str) -> Result<Vec<Vec<String>>, Box<dyn Error>> {
    with_conn(|con| unsafe {
        let sql_c = CString::new(sql.as_bytes())?;
        let mut result: duckdb_result = mem::zeroed();
        let rc = duckdb_query(*con, sql_c.as_ptr(), &mut result);

        if rc != DuckDBSuccess {
            let err = CStr::from_ptr(duckdb_result_error(&mut result))
                .to_string_lossy()
                .into_owned();
            duckdb_destroy_result(&mut result);
            return Err(err.into());
        }

        let ncols = duckdb_column_count(&mut result) as usize;
        let nrows = duckdb_row_count(&mut result) as usize;

        let mut rows: Vec<Vec<String>> = Vec::with_capacity(nrows);
        for r in 0..nrows {
            let mut row = Vec::with_capacity(ncols);
            for c in 0..ncols {
                if duckdb_value_is_null(&mut result, c as u64, r as u64) {
                    row.push(String::new());
                } else {
                    let p = duckdb_value_varchar(&mut result, c as u64, r as u64);
                    if p.is_null() {
                        row.push(String::new());
                    } else {
                        row.push(CStr::from_ptr(p).to_string_lossy().into_owned());
                        duckdb_free(p.cast());
                    }
                }
            }
            rows.push(row);
        }

        duckdb_destroy_result(&mut result);
        Ok(rows)
    })
}

/// Run a statement (DDL/DML, no result set) — multi-statement supported.
pub fn run_exec(sql: &str) -> Result<(), Box<dyn Error>> {
    with_conn(|con| unsafe {
        let sql_c = CString::new(sql.as_bytes())?;
        let mut result: duckdb_result = mem::zeroed();
        let rc = duckdb_query(*con, sql_c.as_ptr(), &mut result);
        if rc != DuckDBSuccess {
            let err = CStr::from_ptr(duckdb_result_error(&mut result))
                .to_string_lossy()
                .into_owned();
            duckdb_destroy_result(&mut result);
            return Err(err.into());
        }
        duckdb_destroy_result(&mut result);
        Ok(())
    })
}
