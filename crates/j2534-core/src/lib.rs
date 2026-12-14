//! Version-agnostic J2534 device model. The 04.04 and 05.00 shims are thin
//! C-ABI wrappers around [`Manager`]; both talk to a [`BusBackend`] which is
//! either the running GUI app (TCP/JSON) or an embedded ECU engine.
pub mod backend;
pub mod consts;
pub mod ffi;
pub mod isotp;
pub mod manager;
pub mod message;

pub use backend::{ApiVersion, BusBackend, RemoteBackend};
pub use manager::{read_blocking, Manager, Res};
pub use message::Message;
