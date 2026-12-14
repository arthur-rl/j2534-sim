//! J2534 Pass-Thru + ECU simulator — GPUI front-end.
//!
//! The app owns the live `SimShared` state (ECU profiles, DTCs, log) and the
//! ECU bus, and exposes them to the shim DLLs over a loopback TCP server.
//! Every edit made here is applied to `SimShared.cfg`, which the bus reads on
//! each request — so the next diagnostic request sees the new data.
mod registry;

use ecu_sim::{server, Bus};
use gpui::{
    div, prelude::*, px, rgb, size, AnyElement, App, Application, Bounds, Context, ElementId, FontWeight,
    SharedString, Stateful, Div, Window, WindowBounds, WindowOptions,
};
use registry::{Api, RegStatus};
use shared::{
    default_powertrain, dtc_status as st, dtc_status_text, dtc_to_string, parse_dtc, Dir, DtcEntry, LogEntry,
    LogKind, SimConfig, SimShared,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BG: u32 = 0x14161b;
const PANEL: u32 = 0x1c1f26;
const ROW: u32 = 0x232733;
const SEL: u32 = 0x2b3a55;
const FG: u32 = 0xd7dae0;
const DIM: u32 = 0x8a90a0;
const ACCENT: u32 = 0x5b8def;
const GOOD: u32 = 0x7ee787;
const WARN: u32 = 0xe3b341;
const BAD: u32 = 0xff7b72;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Devices,
    Ecus,
    Live,
    Dtcs,
    Traffic,
    Settings,
    Help,
}
const TABS: [(Tab, &str); 7] = [
    (Tab::Devices, "Devices / Channels"),
    (Tab::Ecus, "Virtual ECUs"),
    (Tab::Live, "Live Data"),
    (Tab::Dtcs, "Fault Codes"),
    (Tab::Traffic, "Traffic / Log"),
    (Tab::Settings, "Settings"),
    (Tab::Help, "Help / About"),
];

const DTC_PRESETS: [(&str, &str); 7] = [
    ("P0171", "System too lean (bank 1)"),
    ("P0300", "Random/multiple cylinder misfire"),
    ("P0113", "Intake air temp sensor high"),
    ("P0500", "Vehicle speed sensor malfunction"),
    ("U0121", "Lost communication with ABS"),
    ("C0035", "Left front wheel speed sensor"),
    ("B1000", "ECU internal fault"),
];

const ADDR: &str = shared::ipc::DEFAULT_ADDR;

struct Root {
    shared: Arc<SimShared>,
    bus: Arc<Mutex<Bus>>,
    tab: Tab,
    sel_ecu: usize,
    sel_dtc: Option<usize>,
    show: [bool; 6],
    paused: Option<Vec<LogEntry>>,
    reg: [Vec<RegStatus>; 2],
    reg_msg: String,
    cfg_path: PathBuf,
    ipc: Result<(), String>,
}

fn config_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    base.join("j2534-sim").join("config.json")
}

fn btn(id: impl Into<ElementId>, label: &str) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(SEL))
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(ACCENT)))
        .child(SharedString::from(label.to_string()))
}
fn sid(prefix: &str, i: usize) -> SharedString {
    SharedString::from(format!("{prefix}{i}"))
}
fn txt(s: impl Into<String>, color: u32) -> Div {
    div().text_color(rgb(color)).child(SharedString::from(s.into()))
}
fn heading(s: &str) -> Div {
    div().text_lg().font_weight(FontWeight::BOLD).pb_2().child(SharedString::from(s.to_string()))
}

impl Root {
    fn new(cx: &mut Context<Self>) -> Self {
        let cfg_path = config_path();
        let shared = SimShared::new(SimConfig::load_or_default(&cfg_path));
        let bus = Arc::new(Mutex::new(Bus::new(shared.clone())));
        let ipc = server::serve(ADDR, shared.clone(), bus.clone()).map(|_| ()).map_err(|e| e.to_string());
        if let Err(e) = &ipc {
            shared.log(LogKind::Info, Dir::None, format!("IPC server failed: {e} (another instance running?)"));
        }
        // UI refresh + autosave (every ~10 s)
        cx.spawn(async move |this, cx| {
            let mut n = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                n += 1;
                if this.update(cx, |t, cx| {
                    if n % 40 == 0 {
                        t.save();
                    }
                    cx.notify();
                }).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut r = Self {
            shared,
            bus,
            tab: Tab::Live,
            sel_ecu: 0,
            sel_dtc: None,
            show: [true; 6],
            paused: None,
            reg: [vec![], vec![]],
            reg_msg: String::new(),
            cfg_path,
            ipc,
        };
        r.refresh_reg();
        r
    }

    fn save(&self) {
        let cfg = self.shared.cfg.lock().unwrap();
        if let Err(e) = cfg.save(&self.cfg_path) {
            self.shared.log(LogKind::Info, Dir::None, format!("config save failed: {e}"));
        }
    }
    fn refresh_reg(&mut self) {
        self.reg = [registry::status(Api::V0404), registry::status(Api::V0500)];
    }
    /// Run `f` on the selected ECU's profile under the config lock.
    fn with_ecu<R>(&self, f: impl FnOnce(&mut shared::EcuProfile) -> R) -> Option<R> {
        let mut cfg = self.shared.cfg.lock().unwrap();
        cfg.ecus.get_mut(self.sel_ecu).map(f)
    }

    // ------------------------------------------------------------ pages --

    fn page_devices(&self) -> AnyElement {
        let (c04, c05) = (self.shared.channel_count("04.04"), self.shared.channel_count("05.00"));
        let ipc = match &self.ipc {
            Ok(()) => txt(format!("Shim bridge listening on {ADDR}"), GOOD),
            Err(e) => txt(format!("Bridge not running: {e}"), BAD),
        };
        div().flex().flex_col().gap_2()
            .child(heading("Devices / Channels"))
            .child(ipc)
            .child(txt(format!("API 04.04 clients: {c04} open channel(s)"), if c04 > 0 { GOOD } else { DIM }))
            .child(txt(format!("API 05.00 clients: {c05} open channel(s) incl. logical"), if c05 > 0 { GOOD } else { DIM }))
            .child(txt("Device name reported to tools: \"J2534 Simulator\". If no GUI is running a shim falls back to an embedded headless ECU.", DIM))
            .into_any_element()
    }

    fn page_ecus(&self, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.shared.cfg.lock().unwrap().clone();
        let status = self.bus.lock().unwrap().status();
        let mut list = div().flex().flex_col().gap_1();
        for (i, e) in cfg.ecus.iter().enumerate() {
            let s = status.get(i);
            let sess = match s.map(|s| s.session) {
                Some(2) => "Programming (simulated)",
                Some(3) => "Extended",
                _ => "Default",
            };
            let sec = if s.map_or(false, |s| s.unlocked) { "unlocked" } else { "locked" };
            let addr = format!("req {:X} / resp {:X}{} · DoIP LA {:04X} · {} DIDs · {} DTCs", e.req_id, e.resp_id, if e.ext_ids { " (29-bit)" } else { "" }, e.doip_logical_addr, e.dids.len(), e.dtcs.len());
            list = list.child(
                div().id(sid("ecu", i)).flex().items_center().gap_3().p_2().rounded_md().cursor_pointer()
                    .bg(rgb(if i == self.sel_ecu { SEL } else { ROW }))
                    .on_click(cx.listener(move |t, _, _, cx| { t.sel_ecu = i; t.sel_dtc = None; cx.notify(); }))
                    .child(div().flex_1().flex().flex_col()
                        .child(txt(e.name.clone(), FG).font_weight(FontWeight::BOLD))
                        .child(txt(addr, DIM).text_xs())
                        .child(txt(format!("session: {sess} · security: {sec}"), DIM).text_xs()))
                    .child(btn(sid("en", i), if e.enabled { "Enabled" } else { "Disabled" })
                        .text_color(rgb(if e.enabled { GOOD } else { BAD }))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            if let Some(e) = t.shared.cfg.lock().unwrap().ecus.get_mut(i) { e.enabled = !e.enabled; }
                            cx.notify();
                        }))),
            );
        }
        div().flex().flex_col().gap_2()
            .child(heading("Virtual ECUs"))
            .child(div().flex().gap_2()
                .child(btn("add_ecu", "Add ECU").on_click(cx.listener(|t, _, _, cx| {
                    let mut c = t.shared.cfg.lock().unwrap();
                    let n = c.ecus.len() as u32;
                    let mut e = default_powertrain();
                    e.name = format!("ECU {}", n + 1);
                    e.req_id = 0x7E0 + n;
                    e.resp_id = 0x7E8 + n;
                    e.doip_logical_addr += n as u16;
                    c.ecus.push(e);
                    cx.notify();
                })))
                .child(btn("rm_ecu", "Remove selected").on_click(cx.listener(|t, _, _, cx| {
                    let mut c = t.shared.cfg.lock().unwrap();
                    if t.sel_ecu < c.ecus.len() && c.ecus.len() > 1 {
                        c.ecus.remove(t.sel_ecu);
                        t.sel_ecu = 0;
                    }
                    cx.notify();
                }))))
            .child(list)
            .into_any_element()
    }

    fn page_live(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(ecu) = self.shared.cfg.lock().unwrap().ecus.get(self.sel_ecu).cloned() else {
            return txt("No ECU selected", DIM).into_any_element();
        };
        let mut rows = div().flex().flex_col().gap_1();
        for (i, d) in ecu.dids.iter().enumerate() {
            let mut r = div().flex().items_center().gap_3().px_2().py_1().rounded_md().bg(rgb(ROW))
                .child(txt(format!("{:04X}", d.did), ACCENT).w(px(60.)))
                .child(txt(d.name.clone(), FG).w(px(230.)))
                .child(txt(format!("{} {}", d.display_value(), d.unit), GOOD).w(px(150.)))
                .child(txt(d.hex(), DIM).text_xs().flex_1());
            if d.is_numeric() {
                r = r
                    .child(btn(sid("dm", i), "−").on_click(cx.listener(move |t, _, _, cx| { t.nudge(i, -1.0); cx.notify(); })))
                    .child(btn(sid("dp", i), "+").on_click(cx.listener(move |t, _, _, cx| { t.nudge(i, 1.0); cx.notify(); })))
                    .child(btn(sid("ds", i), &format!("sim: {:?}", d.sim)).w(px(100.)).on_click(cx.listener(move |t, _, _, cx| {
                        t.with_ecu(|e| if let Some(d) = e.dids.get_mut(i) { d.sim = d.sim.next(); });
                        cx.notify();
                    })));
            }
            if d.writable { r = r.child(txt("W", WARN)); }
            if d.requires_unlock { r = r.child(txt("🔒", WARN)); }
            rows = rows.child(r);
        }
        div().flex().flex_col().gap_2()
            .child(heading(&format!("Live Data — {}", ecu.name)))
            .child(txt("− / + change the value (and stop animation); \"sim\" cycles Off → Sine → Ramp → Random using the DID's min/max.", DIM).text_xs())
            .child(rows)
            .into_any_element()
    }

    fn nudge(&self, i: usize, dir: f64) {
        self.with_ecu(|e| {
            if let Some(d) = e.dids.get_mut(i) {
                if let Some(p) = d.physical() {
                    d.set_physical((p + dir * d.step).clamp(d.min, d.max));
                    d.sim = shared::SimMode::Off;
                }
            }
        });
    }

    fn page_dtcs(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(ecu) = self.shared.cfg.lock().unwrap().ecus.get(self.sel_ecu).cloned() else {
            return txt("No ECU selected", DIM).into_any_element();
        };
        let mut rows = div().flex().flex_col().gap_1();
        for (i, d) in ecu.dtcs.iter().enumerate() {
            let col = if d.status & st::CONFIRMED != 0 { BAD } else if d.status & st::PENDING != 0 { WARN } else { DIM };
            rows = rows.child(
                div().id(sid("dtc", i)).flex().items_center().gap_3().px_2().py_1().rounded_md().cursor_pointer()
                    .bg(rgb(if self.sel_dtc == Some(i) { SEL } else { ROW }))
                    .on_click(cx.listener(move |t, _, _, cx| { t.sel_dtc = Some(i); cx.notify(); }))
                    .child(txt(dtc_to_string(d.code), col).w(px(90.)).font_weight(FontWeight::BOLD))
                    .child(txt(format!("0x{:02X}", d.status), FG).w(px(50.)))
                    .child(txt(d.description.clone(), FG).w(px(300.)))
                    .child(txt(dtc_status_text(d.status), DIM).text_xs().flex_1())
                    .child(txt(if d.snapshot.is_empty() { "" } else { "freeze-frame" }, DIM).text_xs()),
            );
        }
        let set = |label: &'static str, id: &'static str, status: u8, cx: &mut Context<Self>| {
            btn(id, label).on_click(cx.listener(move |t, _, _, cx| {
                if let Some(i) = t.sel_dtc { t.with_ecu(|e| if let Some(d) = e.dtcs.get_mut(i) { d.status = status; }); }
                cx.notify();
            }))
        };
        div().flex().flex_col().gap_2()
            .child(heading(&format!("Fault Codes — {}", ecu.name)))
            .child(div().flex().flex_wrap().gap_2()
                .child(btn("dtc_add", "Add DTC").on_click(cx.listener(|t, _, _, cx| {
                    t.with_ecu(|e| {
                        let next = DTC_PRESETS.iter().find(|(c, _)| !e.dtcs.iter().any(|d| Some(d.code) == parse_dtc(c)));
                        if let Some((c, desc)) = next {
                            e.dtcs.push(DtcEntry { code: parse_dtc(c).unwrap(), status: st::TEST_FAILED | st::PENDING | st::FAILED_SINCE_CLEAR, description: desc.to_string(), snapshot: vec![] });
                        }
                    });
                    cx.notify();
                })))
                .child(set("Set confirmed", "dtc_conf", st::TEST_FAILED | st::CONFIRMED | st::FAILED_SINCE_CLEAR | st::WARNING_INDICATOR, cx))
                .child(set("Set pending", "dtc_pend", st::TEST_FAILED | st::PENDING | st::FAILED_SINCE_CLEAR, cx))
                .child(set("Clear selected status", "dtc_clr", 0, cx))
                .child(btn("dtc_del", "Delete selected").on_click(cx.listener(|t, _, _, cx| {
                    if let Some(i) = t.sel_dtc.take() { t.with_ecu(|e| if i < e.dtcs.len() { e.dtcs.remove(i); }); }
                    cx.notify();
                })))
                .child(btn("dtc_clr_all", "Clear all (status → 0)").on_click(cx.listener(|t, _, _, cx| {
                    t.with_ecu(|e| e.dtcs.iter_mut().for_each(|d| d.status = 0));
                    cx.notify();
                }))))
            .child(txt("Status 0x00 = DTC is supported but not active (what a tester sees after 0x14 ClearDiagnosticInformation).", DIM).text_xs())
            .child(rows)
            .into_any_element()
    }

    fn page_traffic(&self, cx: &mut Context<Self>) -> AnyElement {
        const KINDS: [(LogKind, &str); 6] = [
            (LogKind::Api04, "API 04.04"), (LogKind::Api05, "API 05.00"), (LogKind::Can, "CAN"),
            (LogKind::IsoTp, "ISO-TP"), (LogKind::Uds, "UDS"), (LogKind::Info, "Info"),
        ];
        let entries = self.paused.clone().unwrap_or_else(|| self.shared.log_snapshot());
        let mut bar = div().flex().flex_wrap().gap_2();
        for (i, (_, name)) in KINDS.iter().enumerate() {
            let on = self.show[i];
            bar = bar.child(btn(sid("f", i), name).text_color(rgb(if on { GOOD } else { DIM }))
                .on_click(cx.listener(move |t, _, _, cx| { t.show[i] = !t.show[i]; cx.notify(); })));
        }
        bar = bar
            .child(btn("pause", if self.paused.is_some() { "Resume" } else { "Pause" }).on_click(cx.listener(|t, _, _, cx| {
                t.paused = if t.paused.is_some() { None } else { Some(t.shared.log_snapshot()) };
                cx.notify();
            })))
            .child(btn("clear", "Clear").on_click(cx.listener(|t, _, _, cx| { t.shared.clear_log(); t.paused = None; cx.notify(); })));
        let mut lines = div().flex().flex_col().text_xs();
        let visible: Vec<_> = entries.iter().filter(|e| KINDS.iter().position(|(k, _)| *k == e.kind).map_or(true, |i| self.show[i])).collect();
        for e in visible.iter().rev().take(300).rev() {
            let color = match (e.kind, e.dir) {
                (LogKind::Api04 | LogKind::Api05, _) => WARN,
                (LogKind::Uds, _) => 0xd2a8ff,
                (_, Dir::Tx) => 0x79c0ff,
                (_, Dir::Rx) => GOOD,
                _ => DIM,
            };
            let d = match e.dir { Dir::Tx => "TX", Dir::Rx => "RX", Dir::None => "··" };
            let k = KINDS.iter().find(|(k, _)| *k == e.kind).map(|(_, n)| *n).unwrap_or("");
            lines = lines.child(txt(format!("{:>9.3}  {d}  {k:<9} {}", e.ts_ms as f64 / 1000.0, e.text), color));
        }
        div().flex().flex_col().gap_2()
            .child(heading("Traffic / Log"))
            .child(bar)
            .child(lines)
            .into_any_element()
    }

    fn page_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.shared.cfg.lock().unwrap().clone();
        let mut reg = div().flex().flex_col().gap_2().child(heading("Driver registration"));
        for (n, api) in [Api::V0404, Api::V0500].into_iter().enumerate() {
            let mut st_lines = div().flex().flex_col();
            for s in &self.reg[n] {
                st_lines = st_lines.child(txt(
                    format!("{}: {}{}", s.view, if s.registered { "registered" } else { "not registered" }, if s.registered { format!(" → {}", s.path) } else { String::new() }),
                    if s.registered { GOOD } else { DIM }).text_xs());
            }
            reg = reg.child(div().flex().items_center().gap_3().p_2().rounded_md().bg(rgb(ROW))
                .child(div().w(px(90.)).child(SharedString::from(format!("API {}", api.label()))))
                .child(btn(sid("reg", n), "Register").on_click(cx.listener(move |t, _, _, cx| {
                    t.reg_msg = registry::register(api).unwrap_or_else(|e| format!("Error: {e}"));
                    t.refresh_reg(); cx.notify();
                })))
                .child(btn(sid("unreg", n), "Unregister").on_click(cx.listener(move |t, _, _, cx| {
                    t.reg_msg = registry::unregister(api).unwrap_or_else(|e| format!("Error: {e}"));
                    t.refresh_reg(); cx.notify();
                })))
                .child(st_lines));
        }
        reg = reg
            .child(txt(self.reg_msg.clone(), WARN).text_xs())
            .child(txt(format!("Expected DLLs: {}  ·  {}", registry::dll_path(Api::V0404, true).display(), registry::dll_path(Api::V0500, true).display()), DIM).text_xs());

        let t = cfg.ecus.get(self.sel_ecu).map(|e| e.timing.clone()).unwrap_or_default();
        let stepper = |label: &str, value: String, id: &'static str, f: fn(&mut shared::Timing, i32), cx: &mut Context<Self>| {
            div().flex().items_center().gap_2()
                .child(div().w(px(220.)).child(SharedString::from(label.to_string())))
                .child(btn(SharedString::from(format!("{id}-")), "−").on_click(cx.listener(move |t, _, _, cx| { t.with_ecu(|e| f(&mut e.timing, -1)); cx.notify(); })))
                .child(txt(value, GOOD).w(px(90.)))
                .child(btn(SharedString::from(format!("{id}+")), "+").on_click(cx.listener(move |t, _, _, cx| { t.with_ecu(|e| f(&mut e.timing, 1)); cx.notify(); })))
        };
        let sim = div().flex().flex_col().gap_2().child(heading("Simulation options (selected ECU)"))
            .child(div().flex().items_center().gap_2()
                .child(div().w(px(220.)).child("Battery voltage"))
                .child(btn("vb-", "−").on_click(cx.listener(|t, _, _, cx| { let mut c = t.shared.cfg.lock().unwrap(); c.vbatt_mv = c.vbatt_mv.saturating_sub(100).max(6000); cx.notify(); })))
                .child(txt(format!("{:.1} V", cfg.vbatt_mv as f64 / 1000.0), GOOD).w(px(90.)))
                .child(btn("vb+", "+").on_click(cx.listener(|t, _, _, cx| { let mut c = t.shared.cfg.lock().unwrap(); c.vbatt_mv = (c.vbatt_mv + 100).min(18000); cx.notify(); }))))
            .child(stepper("P2 server max (ms)", t.p2_ms.to_string(), "p2", |t, d| t.p2_ms = (t.p2_ms as i32 + 10 * d).clamp(10, 5000) as u16, cx))
            .child(stepper("ISO-TP STmin (raw)", t.stmin.to_string(), "stmin", |t, d| t.stmin = (t.stmin as i32 + d).clamp(0, 127) as u8, cx))
            .child(stepper("ISO-TP block size", t.block_size.to_string(), "bs", |t, d| t.block_size = (t.block_size as i32 + d).clamp(0, 255) as u8, cx))
            .child(stepper("S3 timeout (ms)", t.s3_ms.to_string(), "s3", |t, d| t.s3_ms = (t.s3_ms as i32 + 1000 * d).clamp(1000, 60000) as u32, cx))
            .child(div().flex().gap_2()
                .child(btn("tgl_write", "Toggle 0x2E writes").on_click(cx.listener(|t, _, _, cx| { t.with_ecu(|e| e.allow_write = !e.allow_write); cx.notify(); })))
                .child(btn("tgl_sec", "Toggle 0x27 security").on_click(cx.listener(|t, _, _, cx| { t.with_ecu(|e| e.security.enabled = !e.security.enabled); cx.notify(); })))
                .child(btn("save", "Save config now").on_click(cx.listener(|t, _, _, cx| { t.save(); cx.notify(); }))))
            .child(txt(format!("Config file: {}", self.cfg_path.display()), DIM).text_xs());
        div().flex().flex_col().gap_4().child(reg).child(sim).into_any_element()
    }

    fn page_help(&self) -> AnyElement {
        let lines = [
            "How to use with a real diagnostic tool",
            "1. Settings → Register API 04.04 and/or 05.00 (Windows: run this app as Administrator once).",
            "2. Leave this app running; start your OEM/aftermarket tool and choose \"J2534 Simulator\".",
            "3. The tool loads the shim DLL, which connects to this app on 127.0.0.1:2534. Calls appear in Traffic / Log.",
            "4. Edit Live Data or Fault Codes at any time — the next request sees the new values.",
            "Most OEM tools are 32-bit: build/register the i686 shim (WOW6432Node). See README.",
            "API 04.04 tools call PassThruWriteMsgs with inline PASSTHRU_MSG; API 05.00 tools use pointer buffers, PassThruQueueMsgs, ScanForDevices and LogicalConnect.",
            "Safety: nothing here drives real hardware. Programming session (0x10 02) and programming voltage are simulated no-ops.",
        ];
        let mut d = div().flex().flex_col().gap_2().child(heading("Help / About"));
        for l in lines { d = d.child(txt(l, FG)); }
        d.into_any_element()
    }
}

impl Render for Root {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut nav = div().flex().flex_col().gap_1().w(px(200.)).p_2().bg(rgb(PANEL));
        for (i, (tab, label)) in TABS.iter().enumerate() {
            let tab = *tab;
            nav = nav.child(
                div().id(sid("nav", i)).px_3().py_2().rounded_md().cursor_pointer()
                    .bg(rgb(if self.tab == tab { SEL } else { PANEL }))
                    .hover(|s| s.bg(rgb(SEL)))
                    .on_click(cx.listener(move |t, _, _, cx| { t.tab = tab; cx.notify(); }))
                    .child(SharedString::from(label.to_string())),
            );
        }
        let page = match self.tab {
            Tab::Devices => self.page_devices(),
            Tab::Ecus => self.page_ecus(cx),
            Tab::Live => self.page_live(cx),
            Tab::Dtcs => self.page_dtcs(cx),
            Tab::Traffic => self.page_traffic(cx),
            Tab::Settings => self.page_settings(cx),
            Tab::Help => self.page_help(),
        };
        let vbatt = self.shared.cfg.lock().unwrap().vbatt_mv as f64 / 1000.0;
        let reg_txt = |n: usize, l: &str| format!("{l} {}", if self.reg[n].iter().any(|s| s.registered) { "✔" } else { "✘" });
        let status = div().flex().gap_6().px_3().py_1().bg(rgb(PANEL)).text_xs().text_color(rgb(DIM))
            .child(SharedString::from(format!("Driver: {} · {}", reg_txt(0, "04.04"), reg_txt(1, "05.00"))))
            .child(SharedString::from(format!("Channels: 04.04 = {} · 05.00 = {}", self.shared.channel_count("04.04"), self.shared.channel_count("05.00"))))
            .child(SharedString::from(format!("VBATT {vbatt:.1} V")))
            .child(txt(if self.ipc.is_ok() { "● bridge up" } else { "● bridge down" }, if self.ipc.is_ok() { GOOD } else { BAD }));
        div().size_full().flex().flex_col().bg(rgb(BG)).text_color(rgb(FG)).text_sm()
            .child(div().flex_1().min_h_0().flex()
                .child(nav)
                .child(div().id("content").flex_1().p_4().overflow_y_scroll().child(page)))
            .child(status)
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.), px(780.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            |_, cx| cx.new(Root::new),
        )
        .expect("open window");
        cx.activate(true);
    });
}
