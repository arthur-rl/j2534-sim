//! Thread-safe state shared between the UI, the IPC server and the ECU bus.
use crate::SimConfig;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
/// Milliseconds since the first call (process-relative clock for log stamps).
pub fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogKind {
    Api04,
    Api05,
    Can,
    IsoTp,
    Uds,
    Info,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    Tx,
    Rx,
    None,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub ts_ms: u64,
    pub kind: LogKind,
    pub dir: Dir,
    pub text: String,
}

const MAX_LOG: usize = 5000;

/// Everything the engine and UI need to see each other's changes instantly.
pub struct SimShared {
    pub cfg: Mutex<SimConfig>,
    pub log: Mutex<VecDeque<LogEntry>>,
    /// open channel count per API version string ("04.04" / "05.00")
    pub channels: Mutex<HashMap<String, u32>>,
}

impl SimShared {
    pub fn new(cfg: SimConfig) -> Arc<Self> {
        Arc::new(Self {
            cfg: Mutex::new(cfg),
            log: Mutex::new(VecDeque::new()),
            channels: Mutex::new(HashMap::new()),
        })
    }
    pub fn log(&self, kind: LogKind, dir: Dir, text: impl Into<String>) {
        let mut l = self.log.lock().unwrap();
        if l.len() >= MAX_LOG {
            l.pop_front();
        }
        l.push_back(LogEntry { ts_ms: now_ms(), kind, dir, text: text.into() });
    }
    pub fn log_snapshot(&self) -> Vec<LogEntry> {
        self.log.lock().unwrap().iter().cloned().collect()
    }
    pub fn clear_log(&self) {
        self.log.lock().unwrap().clear();
    }
    pub fn set_channels(&self, api: &str, count: u32) {
        self.channels.lock().unwrap().insert(api.to_string(), count);
    }
    pub fn channel_count(&self, api: &str) -> u32 {
        *self.channels.lock().unwrap().get(api).unwrap_or(&0)
    }
}
