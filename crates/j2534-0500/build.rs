//! 32-bit Windows: __stdcall symbols are decorated (`_PassThruOpen@8`); tools
//! expect the plain name. Emit a .def (MSVC) or --kill-at (GNU) accordingly.
const EXPORTS: &[(&str, u32)] = &[
    ("PassThruScanForDevices", 1), ("PassThruGetNextDevice", 1), ("PassThruOpen", 2), ("PassThruClose", 1),
    ("PassThruConnect", 5), ("PassThruDisconnect", 1), ("PassThruLogicalConnect", 5), ("PassThruLogicalDisconnect", 1),
    ("PassThruReadMsgs", 4), ("PassThruQueueMsgs", 3), ("PassThruWriteMsgs", 4), ("PassThruSelect", 3),
    ("PassThruStartPeriodicMsg", 4), ("PassThruStopPeriodicMsg", 2), ("PassThruStartMsgFilter", 6),
    ("PassThruStopMsgFilter", 2), ("PassThruSetProgrammingVoltage", 3), ("PassThruReadVersion", 4),
    ("PassThruGetLastError", 1), ("PassThruIoctl", 4),
];
fn main() {
    let t = std::env::var("TARGET").unwrap_or_default();
    if !(t.starts_with("i686") && t.contains("windows")) {
        return;
    }
    if t.contains("msvc") {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("exports.def");
        let mut s = String::from("EXPORTS\n");
        for (n, args) in EXPORTS {
            s += &format!("  {n}=_{n}@{}\n", args * 4);
        }
        std::fs::write(&out, s).unwrap();
        println!("cargo:rustc-cdylib-link-arg=/DEF:{}", out.display());
    } else {
        println!("cargo:rustc-cdylib-link-arg=-Wl,--kill-at");
    }
}
