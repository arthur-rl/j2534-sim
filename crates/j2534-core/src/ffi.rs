//! C-ABI helpers shared by both shim crates.
use crate::consts::*;
use crate::manager::Manager;
use crate::message::{SConfigList};
use std::os::raw::{c_char, c_ulong, c_void};

/// Copy `s` into a caller buffer (J2534 buffers are ≥80 bytes; version
/// strings ≤80), NUL-terminated.
///
/// # Safety
/// `dst` must be valid for `max` bytes.
pub unsafe fn write_cstr(dst: *mut c_char, s: &str, max: usize) {
    if dst.is_null() || max == 0 {
        return;
    }
    let n = s.len().min(max - 1);
    std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, dst, n);
    *dst.add(n) = 0;
}

pub fn code<T>(r: Result<T, u32>) -> u32 {
    match r {
        Ok(_) => STATUS_NOERROR,
        Err(c) => c,
    }
}

/// Shared PassThruIoctl implementation (identical for 04.04 and 05.00 for the
/// ioctls implemented so far).
///
/// # Safety
/// `input`/`output` must be valid pointers of the type each ioctl documents.
pub unsafe fn ioctl_dispatch(m: &mut Manager, handle: u32, id: u32, input: *mut c_void, output: *mut c_void) -> u32 {
    let name = match id {
        GET_CONFIG => "GET_CONFIG",
        SET_CONFIG => "SET_CONFIG",
        READ_VBATT => "READ_VBATT",
        _ => "other",
    };
    m.trace(&format!("PassThruIoctl handle={handle} id={id:#X} ({name})"));
    match id {
        GET_CONFIG | SET_CONFIG => {
            if input.is_null() {
                return ERR_NULLPARAMETER;
            }
            let list = &mut *(input as *mut SConfigList);
            if list.num_of_params > 0 && list.config_ptr.is_null() {
                return ERR_NULLPARAMETER;
            }
            for i in 0..list.num_of_params as usize {
                let c = &mut *list.config_ptr.add(i);
                if id == GET_CONFIG {
                    match m.get_config(handle, c.parameter as u32) {
                        Ok(v) => c.value = v as c_ulong,
                        Err(e) => return e,
                    }
                } else if let Err(e) = m.set_config(handle, c.parameter as u32, c.value as u32) {
                    return e;
                }
            }
            STATUS_NOERROR
        }
        READ_VBATT | READ_PROG_VOLTAGE => {
            if output.is_null() {
                return ERR_NULLPARAMETER;
            }
            match if id == READ_VBATT { m.vbatt(handle) } else { m.vbatt(handle).map(|_| 0) } {
                Ok(v) => {
                    *(output as *mut c_ulong) = v as c_ulong;
                    STATUS_NOERROR
                }
                Err(e) => e,
            }
        }
        CLEAR_TX_BUFFER | CLEAR_RX_BUFFER | CLEAR_PERIODIC_MSGS | CLEAR_MSG_FILTERS => code(m.clear(handle, id)),
        // K-line / J1850PWM only; those buses are not simulated yet.
        FAST_INIT | FIVE_BAUD_INIT | CLEAR_FUNCT_MSG_LOOKUP_TABLE | ADD_TO_FUNCT_MSG_LOOKUP_TABLE | DELETE_FROM_FUNCT_MSG_LOOKUP_TABLE => ERR_NOT_SUPPORTED,
        _ => ERR_INVALID_IOCTL_ID,
    }
}

/// Compact trace line for Read/Write calls (first message only, ≤24 bytes).
pub fn trace_msgs(label: &str, ch: u32, msgs: &[crate::message::Message]) -> String {
    let first = msgs
        .first()
        .map(|m| {
            let h: Vec<String> = m.data.iter().take(24).map(|b| format!("{b:02X}")).collect();
            format!(" first=[{}{}]", h.join(" "), if m.data.len() > 24 { " …" } else { "" })
        })
        .unwrap_or_default();
    format!("{label} ch={ch} n={}{first}", msgs.len())
}
