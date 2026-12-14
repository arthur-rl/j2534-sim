//! UDS (ISO 14229-1) service handlers for one ECU. Pure functions over
//! `EcuProfile` + `Runtime` so they are trivially unit-testable.
use shared::{DtcEntry, EcuProfile};
use std::time::Instant;

pub const NRC_SERVICE_NOT_SUPPORTED: u8 = 0x11;
pub const NRC_SUBFUNCTION_NOT_SUPPORTED: u8 = 0x12;
pub const NRC_INCORRECT_LENGTH: u8 = 0x13;
pub const NRC_RESPONSE_TOO_LONG: u8 = 0x14;
pub const NRC_REQUEST_SEQUENCE_ERROR: u8 = 0x24;
pub const NRC_REQUEST_OUT_OF_RANGE: u8 = 0x31;
pub const NRC_SECURITY_ACCESS_DENIED: u8 = 0x33;
pub const NRC_INVALID_KEY: u8 = 0x35;
pub const NRC_SUBFUNC_NOT_SUPPORTED_IN_SESSION: u8 = 0x7E;
pub const NRC_SERVICE_NOT_SUPPORTED_IN_SESSION: u8 = 0x7F;

const AVAILABILITY_MASK: u8 = 0xFF;

/// Per-ECU volatile state.
pub struct Runtime {
    pub session: u8,
    pub unlocked: bool,
    pub seed: Option<u32>,
    pub dtc_setting_on: bool,
    pub last_activity: Instant,
    seed_ctr: u32,
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            session: 1,
            unlocked: false,
            seed: None,
            dtc_setting_on: true,
            last_activity: Instant::now(),
            seed_ctr: 0x1234_5678,
        }
    }
    pub fn reset(&mut self) {
        self.session = 1;
        self.unlocked = false;
        self.seed = None;
        self.dtc_setting_on = true;
    }
}
impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

fn neg(sid: u8, nrc: u8) -> Option<Vec<u8>> {
    Some(vec![0x7F, sid, nrc])
}

pub fn nrc_name(n: u8) -> &'static str {
    match n {
        0x10 => "generalReject",
        0x11 => "serviceNotSupported",
        0x12 => "subFunctionNotSupported",
        0x13 => "incorrectMessageLengthOrInvalidFormat",
        0x14 => "responseTooLong",
        0x22 => "conditionsNotCorrect",
        0x24 => "requestSequenceError",
        0x31 => "requestOutOfRange",
        0x33 => "securityAccessDenied",
        0x35 => "invalidKey",
        0x7E => "subFunctionNotSupportedInActiveSession",
        0x7F => "serviceNotSupportedInActiveSession",
        _ => "unknownNRC",
    }
}

pub fn service_name(sid: u8) -> &'static str {
    match sid {
        0x10 => "DiagnosticSessionControl",
        0x11 => "ECUReset",
        0x14 => "ClearDiagnosticInformation",
        0x19 => "ReadDTCInformation",
        0x22 => "ReadDataByIdentifier",
        0x27 => "SecurityAccess",
        0x2E => "WriteDataByIdentifier",
        0x3E => "TesterPresent",
        0x85 => "ControlDTCSetting",
        _ => crate::obd::service_name(sid).unwrap_or("UnknownService"),
    }
}

fn hex(d: &[u8]) -> String {
    d.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Human-readable one-liner for the traffic log.
pub fn describe(msg: &[u8]) -> String {
    match msg {
        [] => "(empty)".into(),
        [0x7F, sid, nrc, ..] => format!(
            "NRC {} → 0x{nrc:02X} {}",
            service_name(*sid),
            nrc_name(*nrc)
        ),
        [s, rest @ ..]
            if *s >= 0x40 && (*s ^ 0x40) < 0x40
                || [0x50, 0x51, 0x54, 0x59, 0x62, 0x67, 0x6E, 0x7E, 0xC5].contains(s) =>
        {
            format!("+{} [{}]", service_name(s ^ 0x40), hex(rest))
        }
        [s, rest @ ..] => format!("{} [{}]", service_name(*s), hex(rest)),
    }
}

/// Process one UDS request. `None` = no response (suppressPosRspMsgIndicationBit).
pub fn handle(p: &mut EcuProfile, rt: &mut Runtime, req: &[u8], now: Instant) -> Option<Vec<u8>> {
    let sid = *req.first()?;
    // S3 timeout: fall back to the default session if the tester went silent.
    if rt.session != 1 && now.duration_since(rt.last_activity).as_millis() as u32 > p.timing.s3_ms {
        rt.reset();
    }
    rt.last_activity = now;
    match sid {
        0x10 => svc_10(p, rt, req),
        0x11 => svc_11(rt, req),
        0x14 => svc_14(p, req),
        0x19 => svc_19(p, req),
        0x22 => svc_22(p, rt, req),
        0x27 => svc_27(p, rt, req),
        0x2E => svc_2e(p, rt, req),
        0x3E => svc_3e(req),
        0x85 => svc_85(rt, req),
        0x01..=0x0A => crate::obd::handle(p, rt, req),
        _ => neg(sid, NRC_SERVICE_NOT_SUPPORTED),
    }
}

fn svc_10(p: &EcuProfile, rt: &mut Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() != 2 {
        return neg(0x10, NRC_INCORRECT_LENGTH);
    }
    let sub = req[1] & 0x7F;
    match sub {
        // 0x02 = programming session: *simulated only*, no flashing exists.
        1..=3 => {
            rt.session = sub;
            if sub == 1 {
                rt.unlocked = false;
            }
            if req[1] & 0x80 != 0 {
                return None;
            }
            let p2s = p.timing.p2star_ms / 10;
            Some(vec![
                0x50,
                sub,
                (p.timing.p2_ms >> 8) as u8,
                p.timing.p2_ms as u8,
                (p2s >> 8) as u8,
                p2s as u8,
            ])
        }
        _ => neg(0x10, NRC_SUBFUNCTION_NOT_SUPPORTED),
    }
}

fn svc_11(rt: &mut Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() != 2 {
        return neg(0x11, NRC_INCORRECT_LENGTH);
    }
    let sub = req[1] & 0x7F;
    if !(1..=3).contains(&sub) {
        return neg(0x11, NRC_SUBFUNCTION_NOT_SUPPORTED);
    }
    rt.reset();
    if req[1] & 0x80 != 0 {
        None
    } else {
        Some(vec![0x51, sub])
    }
}

fn svc_14(p: &mut EcuProfile, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() != 4 {
        return neg(0x14, NRC_INCORRECT_LENGTH);
    }
    let group = (req[1] as u32) << 16 | (req[2] as u32) << 8 | req[3] as u32;
    if group == 0xFF_FFFF {
        for d in &mut p.dtcs {
            d.status = 0;
        }
    } else {
        let hit: Vec<_> = p.dtcs.iter_mut().filter(|d| d.code == group).collect();
        if hit.is_empty() {
            return neg(0x14, NRC_REQUEST_OUT_OF_RANGE);
        }
        for d in hit {
            d.status = 0;
        }
    }
    Some(vec![0x54])
}

fn push_dtc(out: &mut Vec<u8>, d: &DtcEntry) {
    out.extend_from_slice(&[
        (d.code >> 16) as u8,
        (d.code >> 8) as u8,
        d.code as u8,
        d.status,
    ]);
}

fn svc_19(p: &EcuProfile, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() < 2 {
        return neg(0x19, NRC_INCORRECT_LENGTH);
    }
    match req[1] & 0x7F {
        0x01 => {
            if req.len() != 3 {
                return neg(0x19, NRC_INCORRECT_LENGTH);
            }
            let n = p.dtcs.iter().filter(|d| d.status & req[2] != 0).count() as u16;
            // 0x01 = DTCFormatIdentifier ISO14229-1 (3-byte DTC)
            Some(vec![
                0x59,
                0x01,
                AVAILABILITY_MASK,
                0x01,
                (n >> 8) as u8,
                n as u8,
            ])
        }
        0x02 => {
            if req.len() != 3 {
                return neg(0x19, NRC_INCORRECT_LENGTH);
            }
            let mut out = vec![0x59, 0x02, AVAILABILITY_MASK];
            p.dtcs
                .iter()
                .filter(|d| d.status & req[2] != 0)
                .for_each(|d| push_dtc(&mut out, d));
            Some(out)
        }
        0x04 => {
            if req.len() != 6 {
                return neg(0x19, NRC_INCORRECT_LENGTH);
            }
            let code = (req[2] as u32) << 16 | (req[3] as u32) << 8 | req[4] as u32;
            let Some(d) = p.dtcs.iter().find(|d| d.code == code) else {
                return neg(0x19, NRC_REQUEST_OUT_OF_RANGE);
            };
            let mut out = vec![0x59, 0x04, req[2], req[3], req[4], d.status];
            // Record 0x01 is the only stored snapshot; 0xFF = all records.
            if (req[5] == 0x01 || req[5] == 0xFF) && !d.snapshot.is_empty() {
                out.push(0x01);
                out.push(d.snapshot.len() as u8);
                for s in &d.snapshot {
                    out.extend_from_slice(&s.did.to_be_bytes());
                    out.extend_from_slice(&s.data);
                }
            }
            Some(out)
        }
        0x0A => {
            if req.len() != 2 {
                return neg(0x19, NRC_INCORRECT_LENGTH);
            }
            let mut out = vec![0x59, 0x0A, AVAILABILITY_MASK];
            p.dtcs.iter().for_each(|d| push_dtc(&mut out, d));
            Some(out)
        }
        _ => neg(0x19, NRC_SUBFUNCTION_NOT_SUPPORTED),
    }
}

fn svc_22(p: &EcuProfile, rt: &Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() < 3 || req.len() % 2 == 0 {
        return neg(0x22, NRC_INCORRECT_LENGTH);
    }
    let mut out = vec![0x62];
    for c in req[1..].chunks(2) {
        let did = u16::from_be_bytes([c[0], c[1]]);
        let Some(d) = p.dids.iter().find(|d| d.did == did) else {
            return neg(0x22, NRC_REQUEST_OUT_OF_RANGE);
        };
        if d.requires_unlock && p.security.enabled && !rt.unlocked {
            return neg(0x22, NRC_SECURITY_ACCESS_DENIED);
        }
        out.extend_from_slice(&did.to_be_bytes());
        out.extend_from_slice(&d.value);
    }
    if out.len() > 4095 {
        return neg(0x22, NRC_RESPONSE_TOO_LONG);
    }
    Some(out)
}

fn svc_27(p: &EcuProfile, rt: &mut Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if !p.security.enabled {
        return neg(0x27, NRC_SERVICE_NOT_SUPPORTED);
    }
    if req.len() < 2 {
        return neg(0x27, NRC_INCORRECT_LENGTH);
    }
    let sub = req[1] & 0x7F;
    if sub % 2 == 1 {
        if req.len() != 2 {
            return neg(0x27, NRC_INCORRECT_LENGTH);
        }
        let seed = if rt.unlocked {
            0
        } else {
            // xorshift seed generator; adequate for a simulator
            rt.seed_ctr ^= rt.seed_ctr << 13;
            rt.seed_ctr ^= rt.seed_ctr >> 17;
            rt.seed_ctr ^= rt.seed_ctr << 5;
            rt.seed = Some(rt.seed_ctr);
            rt.seed_ctr
        };
        let mut out = vec![0x67, sub];
        out.extend_from_slice(&seed.to_be_bytes());
        Some(out)
    } else {
        if req.len() != 6 {
            return neg(0x27, NRC_INCORRECT_LENGTH);
        }
        let Some(seed) = rt.seed.take() else {
            return neg(0x27, NRC_REQUEST_SEQUENCE_ERROR);
        };
        let key = u32::from_be_bytes([req[2], req[3], req[4], req[5]]);
        if key == seed ^ p.security.key_xor {
            rt.unlocked = true;
            Some(vec![0x67, sub])
        } else {
            neg(0x27, NRC_INVALID_KEY)
        }
    }
}

fn svc_2e(p: &mut EcuProfile, rt: &Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if !p.allow_write {
        return neg(0x2E, NRC_SERVICE_NOT_SUPPORTED);
    }
    if req.len() < 4 {
        return neg(0x2E, NRC_INCORRECT_LENGTH);
    }
    if rt.session == 1 {
        return neg(0x2E, NRC_SERVICE_NOT_SUPPORTED_IN_SESSION);
    }
    let did = u16::from_be_bytes([req[1], req[2]]);
    let secured = p.security.enabled;
    let Some(d) = p.dids.iter_mut().find(|d| d.did == did) else {
        return neg(0x2E, NRC_REQUEST_OUT_OF_RANGE);
    };
    if !d.writable {
        return neg(0x2E, NRC_REQUEST_OUT_OF_RANGE);
    }
    if d.requires_unlock && secured && !rt.unlocked {
        return neg(0x2E, NRC_SECURITY_ACCESS_DENIED);
    }
    if req[3..].len() != d.value.len() {
        return neg(0x2E, NRC_INCORRECT_LENGTH);
    }
    d.value = req[3..].to_vec();
    Some(vec![0x6E, req[1], req[2]])
}

fn svc_3e(req: &[u8]) -> Option<Vec<u8>> {
    if req.len() != 2 {
        return neg(0x3E, NRC_INCORRECT_LENGTH);
    }
    match req[1] {
        0x00 => Some(vec![0x7E, 0x00]),
        0x80 => None,
        _ => neg(0x3E, NRC_SUBFUNCTION_NOT_SUPPORTED),
    }
}

fn svc_85(rt: &mut Runtime, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() < 2 {
        return neg(0x85, NRC_INCORRECT_LENGTH);
    }
    if rt.session == 1 {
        return neg(0x85, NRC_SERVICE_NOT_SUPPORTED_IN_SESSION);
    }
    let sub = req[1] & 0x7F;
    match sub {
        1 | 2 => {
            rt.dtc_setting_on = sub == 1;
            if req[1] & 0x80 != 0 {
                None
            } else {
                Some(vec![0xC5, sub])
            }
        }
        _ => neg(0x85, NRC_SUBFUNCTION_NOT_SUPPORTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::default_powertrain;

    fn run(req: &[u8]) -> Vec<u8> {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        handle(&mut p, &mut rt, req, Instant::now()).unwrap()
    }
    #[test]
    fn read_did() {
        let r = run(&[0x22, 0xF1, 0x8C]);
        assert_eq!(&r[..3], &[0x62, 0xF1, 0x8C]);
        assert_eq!(&r[3..], b"SN-000123");
    }
    #[test]
    fn unknown_did_is_31() {
        assert_eq!(run(&[0x22, 0xDE, 0xAD]), vec![0x7F, 0x22, 0x31]);
    }
    #[test]
    fn dtc_count_and_clear() {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        let r = handle(&mut p, &mut rt, &[0x19, 0x01, 0x08], Instant::now()).unwrap();
        assert_eq!(r, vec![0x59, 0x01, 0xFF, 0x01, 0x00, 0x02]); // P0301 + U0100 confirmed
        assert_eq!(
            handle(&mut p, &mut rt, &[0x14, 0xFF, 0xFF, 0xFF], Instant::now()).unwrap(),
            vec![0x54]
        );
        let r = handle(&mut p, &mut rt, &[0x19, 0x01, 0xFF], Instant::now()).unwrap();
        assert_eq!(r[4..], [0, 0]);
    }
    #[test]
    fn write_requires_session() {
        assert_eq!(run(&[0x2E, 0x02, 0x00, 0x20]), vec![0x7F, 0x2E, 0x7F]);
    }
    #[test]
    fn security_flow() {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        let t = Instant::now();
        assert_eq!(
            handle(&mut p, &mut rt, &[0x22, 0x03, 0x00], t).unwrap(),
            vec![0x7F, 0x22, 0x33]
        );
        let s = handle(&mut p, &mut rt, &[0x27, 0x01], t).unwrap();
        let seed = u32::from_be_bytes([s[2], s[3], s[4], s[5]]);
        let key = (seed ^ p.security.key_xor).to_be_bytes();
        let mut k = vec![0x27, 0x02];
        k.extend_from_slice(&key);
        assert_eq!(handle(&mut p, &mut rt, &k, t).unwrap(), vec![0x67, 0x02]);
        assert_eq!(
            handle(&mut p, &mut rt, &[0x22, 0x03, 0x00], t).unwrap()[0],
            0x62
        );
    }
    #[test]
    fn tester_present_suppress() {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        assert!(handle(&mut p, &mut rt, &[0x3E, 0x80], Instant::now()).is_none());
    }
}
