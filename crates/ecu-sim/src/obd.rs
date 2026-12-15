//! OBD-II (SAE J1979 / ISO 15765-4) services for one ECU.
//!
//! Lives alongside `uds.rs` and shares the same `EcuProfile` / `Runtime`.
//! Mode 01/02 PIDs are served from DIDs 0xF400 | pid, so the existing
//! live editing and animation apply to OBD for free.
use crate::uds::Runtime;
use shared::{dtc_status, EcuProfile};

/// Base DID that OBD PIDs map onto: PID 0x0C -> DID 0xF40C.
const PID_DID_BASE: u16 = 0xF400;

/// Reuse the UDS NRC values; J1979 on CAN uses the same negative response format.
use crate::uds::{NRC_INCORRECT_LENGTH, NRC_REQUEST_OUT_OF_RANGE, NRC_SERVICE_NOT_SUPPORTED};

fn neg(sid: u8, nrc: u8) -> Option<Vec<u8>> {
    Some(vec![0x7F, sid, nrc])
}

/// Entry point, called from `uds::handle` for SIDs 0x01..=0x0A.
pub fn handle(p: &mut EcuProfile, rt: &mut Runtime, req: &[u8]) -> Option<Vec<u8>> {
    let sid = *req.first()?;
    let _ = rt; // not needed yet: OBD works in every session
    match sid {
        0x01 => mode_01(p, req),
        0x02 => mode_02(p, req),
        0x03 => mode_03(p),
        0x04 => mode_04(p),
        0x07 => mode_07(p),
        0x09 => mode_09(p, req),
        // 0x0A => mode_0a(p),  // permanent DTCs: needs a model field first
        _ => neg(sid, NRC_SERVICE_NOT_SUPPORTED),
    }
}

pub fn service_name(sid: u8) -> Option<&'static str> {
    Some(match sid {
        0x01 => "OBD ShowCurrentData",
        0x02 => "OBD ShowFreezeFrameData",
        0x03 => "OBD ShowStoredDTCs",
        0x04 => "OBD ClearDTCs",
        0x07 => "OBD ShowPendingDTCs",
        0x09 => "OBD RequestVehicleInfo",
        0x0A => "OBD ShowPermanentDTCs",
        _ => return None,
    })
}

// ------------------------------------------------------------ helpers ----

/// True if `pid` is answerable (not counting the 0x00/0x20/... bitmap PIDs).
fn pid_supported(p: &EcuProfile, pid: u8) -> bool {
    // TODO: PID 0x01 is computed, so it's always supported.
    //       Otherwise: does a DID 0xF400 | pid exist in p.dids?
    todo!()
}

/// 4-byte "PIDs supported [base+1 ..= base+0x20]" bitmap.
/// Bit 31 (MSB of byte A) = PID base+1, bit 0 = PID base+0x20.
/// Set the last bit if *any* PID above base+0x20 is supported (chaining).
fn supported_bitmap(base: u8, is_supported: impl Fn(u8) -> bool) -> [u8; 4] {
    todo!()
}

/// Data bytes for one Mode 01 PID (without the PID byte itself).
fn pid_data(p: &EcuProfile, pid: u8) -> Option<Vec<u8>> {
    // TODO:
    //  - 0x00, 0x20, 0x40, ... -> supported_bitmap(pid, |x| pid_supported(p, x))
    //  - 0x01 -> monitor_status(p)
    //  - otherwise look up DID PID_DID_BASE | pid and return its value
    todo!()
}

/// PID 0x01: A = MIL (bit 7) | confirmed DTC count (bits 0..6),
/// B..D = readiness/monitor bits (a fixed value is fine to start).
fn monitor_status(p: &EcuProfile) -> Vec<u8> {
    // hint: dtc_status::WARNING_INDICATOR, dtc_status::CONFIRMED
    todo!()
}

/// Mode 03/07/0A response: [sid+0x40, count, hi, lo, hi, lo, ...]
/// OBD DTCs are 2 bytes: drop the UDS failure-type byte (code >> 8).
fn dtc_list(resp_sid: u8, p: &EcuProfile, status_mask: u8) -> Vec<u8> {
    let mut response_vector: Vec<u8> = vec![resp_sid, 0];
    for dtc in p.dtcs.iter() {
        if (dtc.status & status_mask) != 0 {
            response_vector.push((dtc.code >> 16) as u8);
            response_vector.push((dtc.code >> 8) as u8);
            response_vector[1] += 1;
        }
    }
    return response_vector;
}

// ------------------------------------------------------------- modes -----

/// 01 PID [PID ...] (up to 6 PIDs on CAN) -> 41 PID data [PID data ...]
fn mode_01(p: &EcuProfile, req: &[u8]) -> Option<Vec<u8>> {
    // TODO: length check (1..=6 PIDs), skip unsupported PIDs,
    //       NRC 0x31 if *none* of them are supported.
    //       Don't mix bitmap PIDs (0x00, 0x20...) with data PIDs: J1979 forbids it.
    todo!()
}

/// 02 PID FRAME -> 42 PID FRAME data
/// Freeze frame 0 = snapshot of the DTC that set the MIL (first match).
/// PID 0x02 here returns that DTC's 2-byte code.
fn mode_02(p: &EcuProfile, req: &[u8]) -> Option<Vec<u8>> {
    // hint: DtcEntry.snapshot holds SnapshotItem { did: 0xF40C, data }
    todo!()
}

fn mode_03(p: &EcuProfile) -> Option<Vec<u8>> {
    Some(dtc_list(0x43, p, dtc_status::CONFIRMED))
}

fn mode_07(p: &EcuProfile) -> Option<Vec<u8>> {
    Some(dtc_list(0x47, p, dtc_status::PENDING))
}

/// 04 -> 44. Clears all DTCs + freeze frames. Same effect as UDS 14 FF FF FF.
fn mode_04(p: &mut EcuProfile) -> Option<Vec<u8>> {
    for dtc in p.dtcs.iter_mut() {
        dtc.status = 0;
    }
    return Some(vec![0x44]);
}

/// 09 INFOTYPE -> 49 INFOTYPE count data
///   00 -> supported bitmap
///   02 -> VIN (DID F190), count = 1, 17 ASCII bytes
///   04 -> CALID (DID F1A0), 16 bytes, NUL-padded
///   0A -> ECU name, 20 bytes, NUL-padded (from p.name)
fn mode_09(p: &EcuProfile, req: &[u8]) -> Option<Vec<u8>> {
    if req.len() != 2 {
        return neg(0x09, NRC_INCORRECT_LENGTH);
    }
    let _ = (p, NRC_REQUEST_OUT_OF_RANGE, PID_DID_BASE);
    todo!()
}

// -------------------------------------------------------------- tests ----

#[cfg(test)]
mod tests {
    use super::*;
    use shared::default_powertrain;

    fn run(req: &[u8]) -> Option<Vec<u8>> {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        handle(&mut p, &mut rt, req)
    }

    #[test]
    fn rpm() {
        // default ECU: RPM is animated, so only check the header
        let r = run(&[0x01, 0x0C]).unwrap();
        assert_eq!(&r[..2], &[0x41, 0x0C]);
        assert_eq!(r.len(), 4);
    }
    #[test]
    fn coolant() {
        assert_eq!(run(&[0x01, 0x05]).unwrap(), vec![0x41, 0x05, 130]); // 90 °C
    }
    #[test]
    fn supported_pids_00() {
        let r = run(&[0x01, 0x00]).unwrap();
        assert_eq!(&r[..2], &[0x41, 0x00]);
        // PID 0x0C supported -> bit for 0x0C set
        let bits = u32::from_be_bytes([r[2], r[3], r[4], r[5]]);
        assert!(bits & (1 << (32 - 0x0C)) != 0);
    }
    #[test]
    fn multi_pid() {
        let r = run(&[0x01, 0x05, 0x0F]).unwrap();
        assert_eq!(r, vec![0x41, 0x05, 130, 0x0F, 68]); // 90 °C, 28 °C
    }
    #[test]
    fn unsupported_pid() {
        assert_eq!(run(&[0x01, 0x99]).unwrap(), vec![0x7F, 0x01, 0x31]);
    }
    #[test]
    fn monitor_status_mil_on() {
        let r = run(&[0x01, 0x01]).unwrap();
        assert_eq!(r[2] & 0x80, 0x80); // P0301 has MIL set
    }
    #[test]
    fn stored_dtcs() {
        // P0301 + U0100 confirmed
        assert_eq!(
            run(&[0x03]).unwrap(),
            vec![0x43, 0x02, 0x03, 0x01, 0xC1, 0x00]
        );
    }
    #[test]
    fn pending_dtcs() {
        assert_eq!(run(&[0x07]).unwrap(), vec![0x47, 0x01, 0x04, 0x20]); // P0420
    }
    #[test]
    fn clear_then_empty() {
        let mut p = default_powertrain();
        let mut rt = Runtime::new();
        assert_eq!(handle(&mut p, &mut rt, &[0x04]).unwrap(), vec![0x44]);
        assert_eq!(handle(&mut p, &mut rt, &[0x03]).unwrap(), vec![0x43, 0x00]);
    }
    #[test]
    fn vin() {
        let r = run(&[0x09, 0x02]).unwrap();
        assert_eq!(&r[..3], &[0x49, 0x02, 0x01]);
        assert_eq!(&r[3..], b"SIMJ2534TEST00001");
    }
}
