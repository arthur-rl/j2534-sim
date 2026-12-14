//! Virtual ECUs + a synchronous virtual CAN bus. UI-independent: the GUI,
//! the IPC server and the shims' embedded fallback all reuse this crate.
pub mod bus;
pub mod obd;
pub mod server;
pub mod uds;

pub use bus::{Bus, EcuStatus};

use j2534_core::{ApiVersion, BusBackend, RemoteBackend};
use shared::{ipc::DEFAULT_ADDR, CanFrame, SimConfig, SimShared};
use std::sync::{Arc, Mutex};

/// Headless engine used when no GUI is running.
pub struct EmbeddedBackend {
    bus: Arc<Mutex<Bus>>,
    shared: Arc<SimShared>,
}

impl EmbeddedBackend {
    pub fn new(cfg: SimConfig) -> Self {
        let shared = SimShared::new(cfg);
        Self {
            bus: Arc::new(Mutex::new(Bus::new(shared.clone()))),
            shared,
        }
    }
}

impl BusBackend for EmbeddedBackend {
    fn exchange(&mut self, _api: ApiVersion, frames: &[CanFrame]) -> Result<Vec<CanFrame>, String> {
        let mut bus = self.bus.lock().unwrap();
        Ok(frames.iter().flat_map(|f| bus.process_frame(f)).collect())
    }
    fn vbatt_mv(&mut self) -> u32 {
        self.shared.cfg.lock().unwrap().vbatt_mv
    }
    fn name(&self) -> &'static str {
        "embedded (headless)"
    }
}

/// Backend used by the shims: the running GUI if reachable
/// (`J2534_SIM_ADDR`, default 127.0.0.1:2534), otherwise an embedded engine.
pub fn default_backend() -> Box<dyn BusBackend> {
    let addr = std::env::var("J2534_SIM_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.to_string());
    match RemoteBackend::connect(&addr) {
        Ok(r) => Box::new(r),
        Err(_) => Box::new(EmbeddedBackend::new(SimConfig::default())),
    }
}
