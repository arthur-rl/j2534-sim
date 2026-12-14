//! Register / unregister the shim libraries so OEM tools discover them.
//!
//! Windows: `HKLM\SOFTWARE\PassThruSupport.04.04\J2534 Simulator` and
//! `HKLM\SOFTWARE\PassThruSupport.05.00\J2534 Simulator`, written in BOTH the
//! 64-bit and the 32-bit (WOW6432Node) registry views, because most OEM tools
//! are 32-bit processes and only see the WOW6432Node view. Needs admin rights.
//!
//! Other OSes: a JSON manifest under `~/.config/j2534-sim/` (there is no
//! standard Linux discovery mechanism; tools that support one can be pointed at it).
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Api {
    V0404,
    V0500,
}

impl Api {
    pub fn label(self) -> &'static str {
        match self {
            Api::V0404 => "04.04",
            Api::V0500 => "05.00",
        }
    }
    fn support_key(self) -> String {
        format!("PassThruSupport.{}", self.label())
    }
    fn lib(self) -> &'static str {
        match self {
            Api::V0404 => "j2534_0404",
            Api::V0500 => "j2534_0500",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RegStatus {
    pub view: &'static str,
    pub registered: bool,
    pub path: String,
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default()
}

/// Where the shim for `api` is expected. Looks in `x86/` / `x64/` next to the
/// app first (so both bitnesses can ship side by side), then the app folder.
pub fn dll_path(api: Api, is32: bool) -> PathBuf {
    let file = if cfg!(windows) { format!("{}.dll", api.lib()) } else { format!("lib{}.so", api.lib()) };
    let sub = exe_dir().join(if is32 { "x86" } else { "x64" }).join(&file);
    if sub.exists() { sub } else { exe_dir().join(file) }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use winreg::{enums::*, RegKey};

    const VIEWS: [(&str, u32, bool); 2] = [("64-bit view", KEY_WOW64_64KEY, false), ("32-bit view (WOW6432Node)", KEY_WOW64_32KEY, true)];
    fn path(api: Api) -> String {
        format!(r"SOFTWARE\{}\J2534 Simulator", api.support_key())
    }

    pub fn status(api: Api) -> Vec<RegStatus> {
        VIEWS
            .iter()
            .map(|(view, flag, _)| {
                let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path(api), KEY_READ | flag).ok();
                let lib: Option<String> = k.and_then(|k| k.get_value("FunctionLibrary").ok());
                RegStatus { view, registered: lib.is_some(), path: lib.unwrap_or_default() }
            })
            .collect()
    }

    pub fn register(api: Api) -> Result<String, String> {
        let mut done = vec![];
        for (view, flag, is32) in VIEWS {
            let dll = dll_path(api, is32);
            if !dll.exists() {
                done.push(format!("{view}: skipped, {} not found", dll.display()));
                continue;
            }
            let (k, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
                .create_subkey_with_flags(path(api), KEY_WRITE | flag)
                .map_err(|e| format!("{e} (run the simulator as Administrator)"))?;
            let w = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
            w(k.set_value("Name", &"J2534 Simulator"))?;
            w(k.set_value("Vendor", &"j2534-sim"))?;
            w(k.set_value("FunctionLibrary", &dll.to_string_lossy().to_string()))?;
            w(k.set_value("ConfigApplication", &std::env::current_exe().unwrap_or_default().to_string_lossy().to_string()))?;
            w(k.set_value("CAN", &1u32))?;
            w(k.set_value("ISO15765", &1u32))?;
            done.push(format!("{view}: registered {}", dll.display()));
        }
        Ok(done.join("; "))
    }

    pub fn unregister(api: Api) -> Result<String, String> {
        for (_, flag, _) in VIEWS {
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let _ = hklm.delete_subkey_with_flags(path(api), flag); // already absent is fine
        }
        Ok(format!("Unregistered API {}", api.label()))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    fn manifest(api: Api) -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".config/j2534-sim").join(api.support_key()).join("J2534 Simulator.json")
    }
    pub fn status(api: Api) -> Vec<RegStatus> {
        let m = manifest(api);
        vec![RegStatus { view: "manifest", registered: m.exists(), path: m.display().to_string() }]
    }
    pub fn register(api: Api) -> Result<String, String> {
        let m = manifest(api);
        std::fs::create_dir_all(m.parent().unwrap()).map_err(|e| e.to_string())?;
        let body = serde_json::json!({
            "Name": "J2534 Simulator", "Vendor": "j2534-sim", "ApiVersion": api.label(),
            "FunctionLibrary": dll_path(api, false).to_string_lossy(), "CAN": 1, "ISO15765": 1
        });
        std::fs::write(&m, serde_json::to_string_pretty(&body).unwrap()).map_err(|e| e.to_string())?;
        Ok(format!("Wrote {}", m.display()))
    }
    pub fn unregister(api: Api) -> Result<String, String> {
        let _ = std::fs::remove_file(manifest(api));
        Ok(format!("Removed manifest for API {}", api.label()))
    }
}

pub use imp::{register, status, unregister};
