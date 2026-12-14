//! Persistent / live simulation model: ECU profiles, DIDs, DTCs, timing.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CanFrame {
    pub id: u32,
    /// true = 29-bit identifier
    pub ext: bool,
    pub data: Vec<u8>,
}

// ---------------------------------------------------------------- DIDs ----

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum DidFormat {
    U8,
    U16,
    U32,
    Ascii,
}

/// Optional automatic value animation (uses `min`/`max`/`period_s` of the DID).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SimMode {
    Off,
    Sine,
    Ramp,
    Random,
}
impl SimMode {
    pub fn next(self) -> Self {
        match self {
            SimMode::Off => SimMode::Sine,
            SimMode::Sine => SimMode::Ramp,
            SimMode::Ramp => SimMode::Random,
            SimMode::Random => SimMode::Off,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DidDef {
    pub did: u16,
    pub name: String,
    pub unit: String,
    pub format: DidFormat,
    /// Raw bytes exactly as returned to the tester.
    pub value: Vec<u8>,
    /// physical = raw * scale + offset (numeric formats only)
    pub scale: f64,
    pub offset: f64,
    pub min: f64,
    pub max: f64,
    /// UI +/- increment in physical units
    pub step: f64,
    pub period_s: f64,
    pub writable: bool,
    /// Requires security access to read (NRC 0x33 otherwise)
    pub requires_unlock: bool,
    pub sim: SimMode,
}

impl DidDef {
    pub fn ascii(did: u16, name: &str, text: &str) -> Self {
        Self {
            did,
            name: name.into(),
            unit: String::new(),
            format: DidFormat::Ascii,
            value: text.as_bytes().to_vec(),
            scale: 1.0,
            offset: 0.0,
            min: 0.0,
            max: 0.0,
            step: 0.0,
            period_s: 10.0,
            writable: false,
            requires_unlock: false,
            sim: SimMode::Off,
        }
    }
    pub fn numeric(did: u16, name: &str, unit: &str, format: DidFormat, scale: f64, offset: f64) -> Self {
        let len = Self::fmt_len(format);
        Self {
            did,
            name: name.into(),
            unit: unit.into(),
            format,
            value: vec![0; len],
            scale,
            offset,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            period_s: 10.0,
            writable: false,
            requires_unlock: false,
            sim: SimMode::Off,
        }
    }
    pub fn with_range(mut self, min: f64, max: f64, step: f64) -> Self {
        self.min = min;
        self.max = max;
        self.step = step;
        self
    }
    pub fn with_value(mut self, v: f64) -> Self {
        self.set_physical(v);
        self
    }
    pub fn with_sim(mut self, m: SimMode) -> Self {
        self.sim = m;
        self
    }
    pub fn writable(mut self) -> Self {
        self.writable = true;
        self
    }
    fn fmt_len(f: DidFormat) -> usize {
        match f {
            DidFormat::U8 => 1,
            DidFormat::U16 => 2,
            DidFormat::U32 => 4,
            DidFormat::Ascii => 0,
        }
    }
    pub fn is_numeric(&self) -> bool {
        self.format != DidFormat::Ascii
    }
    /// Decode the raw bytes into a physical value (None for ASCII DIDs).
    pub fn physical(&self) -> Option<f64> {
        if !self.is_numeric() {
            return None;
        }
        let raw = self.value.iter().fold(0u32, |a, b| (a << 8) | *b as u32);
        Some(raw as f64 * self.scale + self.offset)
    }
    /// Encode a physical value (clamped to the raw range of the format).
    pub fn set_physical(&mut self, v: f64) {
        if !self.is_numeric() {
            return;
        }
        let len = Self::fmt_len(self.format);
        let max_raw = if len == 4 { u32::MAX as f64 } else { ((1u64 << (8 * len)) - 1) as f64 };
        let raw = ((v - self.offset) / self.scale).round().clamp(0.0, max_raw) as u32;
        self.value = raw.to_be_bytes()[4 - len..].to_vec();
    }
    pub fn hex(&self) -> String {
        self.value.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
    }
    pub fn display_value(&self) -> String {
        match self.physical() {
            Some(p) => format!("{p:.2}"),
            None => String::from_utf8_lossy(&self.value).to_string(),
        }
    }
}

// ---------------------------------------------------------------- DTCs ----

pub mod dtc_status {
    pub const TEST_FAILED: u8 = 0x01;
    pub const TEST_FAILED_THIS_OP: u8 = 0x02;
    pub const PENDING: u8 = 0x04;
    pub const CONFIRMED: u8 = 0x08;
    pub const NOT_COMPLETED_SINCE_CLEAR: u8 = 0x10;
    pub const FAILED_SINCE_CLEAR: u8 = 0x20;
    pub const NOT_COMPLETED_THIS_OP: u8 = 0x40;
    pub const WARNING_INDICATOR: u8 = 0x80;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotItem {
    pub did: u16,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DtcEntry {
    /// 24-bit UDS DTC: high byte, low byte, failure-type byte.
    pub code: u32,
    pub status: u8,
    pub description: String,
    pub snapshot: Vec<SnapshotItem>,
}

/// "P0301" or "P0301-1C" -> 24-bit UDS DTC.
pub fn parse_dtc(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_uppercase();
    let (main, ftb) = match s.split_once('-') {
        Some((m, f)) => (m.to_string(), u8::from_str_radix(f, 16).ok()?),
        None => (s, 0),
    };
    if main.len() != 5 {
        return None;
    }
    let letter = match main.as_bytes()[0] {
        b'P' => 0u32,
        b'C' => 1,
        b'B' => 2,
        b'U' => 3,
        _ => return None,
    };
    let hex = u32::from_str_radix(&main[1..], 16).ok()?;
    if hex > 0x3FFF {
        return None;
    }
    Some((((letter << 14) | hex) << 8) | ftb as u32)
}

pub fn dtc_to_string(code: u32) -> String {
    let hi = (code >> 8) & 0xFFFF;
    let letter = ['P', 'C', 'B', 'U'][(hi >> 14) as usize & 3];
    let ftb = code & 0xFF;
    if ftb == 0 {
        format!("{letter}{:04X}", hi & 0x3FFF)
    } else {
        format!("{letter}{:04X}-{ftb:02X}", hi & 0x3FFF)
    }
}

pub fn dtc_status_text(s: u8) -> String {
    use dtc_status::*;
    let names = [
        (TEST_FAILED, "failed"),
        (TEST_FAILED_THIS_OP, "failedThisOp"),
        (PENDING, "pending"),
        (CONFIRMED, "confirmed"),
        (NOT_COMPLETED_SINCE_CLEAR, "notDoneSinceClr"),
        (FAILED_SINCE_CLEAR, "failedSinceClr"),
        (NOT_COMPLETED_THIS_OP, "notDoneThisOp"),
        (WARNING_INDICATOR, "MIL"),
    ];
    let v: Vec<_> = names.iter().filter(|(m, _)| s & m != 0).map(|(_, n)| *n).collect();
    if v.is_empty() { "none".into() } else { v.join(",") }
}

// ----------------------------------------------------------------- ECU ----

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Timing {
    pub p2_ms: u16,
    pub p2star_ms: u16,
    /// ISO-TP STmin advertised in our flow-control frames (raw byte)
    pub stmin: u8,
    pub block_size: u8,
    /// Non-default session falls back to default after this long without any request
    pub s3_ms: u32,
}
impl Default for Timing {
    fn default() -> Self {
        Self { p2_ms: 50, p2star_ms: 5000, stmin: 0, block_size: 0, s3_ms: 5000 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Security {
    pub enabled: bool,
    /// key = seed XOR key_xor (deliberately trivial; simulation only)
    pub key_xor: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EcuProfile {
    pub name: String,
    pub enabled: bool,
    pub req_id: u32,
    pub resp_id: u32,
    pub ext_ids: bool,
    /// For the (planned) DoIP front-end
    pub doip_logical_addr: u16,
    pub dids: Vec<DidDef>,
    pub dtcs: Vec<DtcEntry>,
    pub timing: Timing,
    pub security: Security,
    pub allow_write: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimConfig {
    pub ecus: Vec<EcuProfile>,
    pub vbatt_mv: u32,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self { ecus: vec![default_powertrain()], vbatt_mv: 12_600 }
    }
}

impl SimConfig {
    pub fn load_or_default(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)
    }

    /// Advance animated DIDs to time `t` seconds. Called before every request
    /// so a tester always sees current values.
    pub fn tick(&mut self, t: f64) {
        for e in &mut self.ecus {
            for d in &mut e.dids {
                if d.sim == SimMode::Off || !d.is_numeric() {
                    continue;
                }
                let span = d.max - d.min;
                let p = d.period_s.max(0.1);
                let v = match d.sim {
                    SimMode::Sine => d.min + span * (0.5 + 0.5 * (std::f64::consts::TAU * t / p).sin()),
                    SimMode::Ramp => d.min + span * ((t / p).fract()),
                    SimMode::Random => {
                        let n = ((t * 10.0).floor() * 12.9898).sin() * 43758.5453;
                        d.min + span * n.fract().abs()
                    }
                    SimMode::Off => unreachable!(),
                };
                d.set_physical(v);
            }
        }
    }
}

/// Out-of-the-box generic powertrain ECU (OBD-style DIDs F4xx mirror J1979 PIDs).
pub fn default_powertrain() -> EcuProfile {
    use dtc_status::*;
    use DidFormat::*;
    let mut dids = vec![
        DidDef::ascii(0xF190, "VIN", "SIMJ2534TEST00001"),
        DidDef::ascii(0xF18C, "ECU Serial Number", "SN-000123"),
        DidDef::ascii(0xF187, "Spare Part Number", "PCM-1234-AB"),
        DidDef::ascii(0xF189, "Software Version", "SW 1.0.4"),
        DidDef::ascii(0xF191, "Hardware Version", "HW 2.1"),
        DidDef::ascii(0xF1A0, "Calibration ID", "CAL-2026.12"),
        DidDef::numeric(0xF40C, "Engine Speed", "rpm", U16, 0.25, 0.0)
            .with_range(0.0, 7000.0, 100.0).with_value(850.0).with_sim(SimMode::Sine),
        DidDef::numeric(0xF40D, "Vehicle Speed", "km/h", U8, 1.0, 0.0)
            .with_range(0.0, 250.0, 5.0).with_value(0.0),
        DidDef::numeric(0xF405, "Coolant Temperature", "°C", U8, 1.0, -40.0)
            .with_range(-40.0, 215.0, 1.0).with_value(90.0),
        DidDef::numeric(0xF40F, "Intake Air Temperature", "°C", U8, 1.0, -40.0)
            .with_range(-40.0, 215.0, 1.0).with_value(28.0),
        DidDef::numeric(0xF411, "Throttle Position", "%", U8, 100.0 / 255.0, 0.0)
            .with_range(0.0, 100.0, 1.0).with_value(14.0),
        DidDef::numeric(0xF442, "Control Module Voltage", "V", U16, 0.001, 0.0)
            .with_range(6.0, 16.0, 0.1).with_value(14.1),
        DidDef::numeric(0x0200, "Idle Trim (writable)", "", U8, 1.0, 0.0)
            .with_range(0.0, 255.0, 1.0).with_value(10.0).writable(),
    ];
    // A protected DID to demonstrate 0x27 SecurityAccess.
    let mut prot = DidDef::ascii(0x0300, "Immobilizer Data (secured)", "IMMO-0000");
    prot.requires_unlock = true;
    dids.push(prot);

    let snap = |rpm: u16| vec![SnapshotItem { did: 0xF40C, data: rpm.to_be_bytes().to_vec() }, SnapshotItem { did: 0xF405, data: vec![130] }];
    EcuProfile {
        name: "Powertrain (PCM)".into(),
        enabled: true,
        req_id: 0x7E0,
        resp_id: 0x7E8,
        ext_ids: false,
        doip_logical_addr: 0x0E80,
        dids,
        dtcs: vec![
            DtcEntry { code: parse_dtc("P0301").unwrap(), status: TEST_FAILED | CONFIRMED | WARNING_INDICATOR | FAILED_SINCE_CLEAR, description: "Cylinder 1 misfire detected".into(), snapshot: snap(3200) },
            DtcEntry { code: parse_dtc("P0420").unwrap(), status: PENDING | FAILED_SINCE_CLEAR, description: "Catalyst efficiency below threshold".into(), snapshot: snap(2100) },
            DtcEntry { code: parse_dtc("U0100").unwrap(), status: CONFIRMED, description: "Lost communication with ECM/PCM".into(), snapshot: vec![] },
        ],
        timing: Timing::default(),
        security: Security { enabled: true, key_xor: 0xA5A5_5A5A },
        allow_write: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dtc_roundtrip() {
        assert_eq!(parse_dtc("P0301"), Some(0x030100));
        assert_eq!(dtc_to_string(0x030100), "P0301");
        assert_eq!(parse_dtc("U0100"), Some(0xC10000));
        assert_eq!(dtc_to_string(parse_dtc("C1234-1C").unwrap()), "C1234-1C");
        assert_eq!(parse_dtc("X1234"), None);
    }
    #[test]
    fn did_scaling() {
        let d = DidDef::numeric(1, "rpm", "rpm", DidFormat::U16, 0.25, 0.0).with_value(850.0);
        assert_eq!(d.value, vec![0x0D, 0x48]);
        assert_eq!(d.physical(), Some(850.0));
    }
}
