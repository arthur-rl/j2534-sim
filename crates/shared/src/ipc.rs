//! Line-delimited JSON protocol spoken between a J2534 shim DLL and the
//! running simulator app over 127.0.0.1 (default port 2534).
use crate::CanFrame;
use serde::{Deserialize, Serialize};

pub const DEFAULT_ADDR: &str = "127.0.0.1:2534";

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Put frames on the virtual bus; reply carries everything ECUs answered.
    Exchange { api: String, frames: Vec<CanFrame> },
    VBatt,
    /// Free-form J2534 API call trace for the UI log.
    Log { api: String, text: String },
    /// Number of open channels (physical + logical) for this API version.
    Channels { api: String, count: u32 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    Ok,
    Frames { frames: Vec<CanFrame> },
    VBatt { mv: u32 },
    Err { msg: String },
}
