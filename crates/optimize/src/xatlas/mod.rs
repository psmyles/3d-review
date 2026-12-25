//! The vendored xatlas (`third_party/xatlas`), behind the Unwrap operation.
//! [`ffi`] is the whole of the `unsafe`; everything here is safe.

mod ffi;

pub(crate) use ffi::{PackOptions, pack};
