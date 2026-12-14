//! Models, traffic log and IPC messages shared by the simulator app, the ECU
//! engine and the J2534 shims. No J2534-version-specific code lives here.
pub mod ipc;
mod log;
mod model;
pub use log::*;
pub use model::*;
