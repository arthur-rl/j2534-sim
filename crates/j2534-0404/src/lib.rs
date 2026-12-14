//! J2534-1 **API 04.04** C-ABI shim. Thin: every call converts C structs to
//! neutral types and delegates to `j2534_core::Manager`.
//!
//! On 32-bit Windows the exports are `__stdcall` (`extern "system"`); see
//! build.rs for the undecorated-name handling.
#![allow(clippy::missing_safety_doc)]
use ecu_sim::default_backend;
use j2534_core::consts::*;
use j2534_core::ffi::{code, ioctl_dispatch, trace_msgs, write_cstr};
use j2534_core::message::Msg04;
use j2534_core::{read_blocking, ApiVersion, Manager, Message, Res};
use std::os::raw::{c_char, c_long, c_ulong, c_void};
use std::sync::{Mutex, MutexGuard, OnceLock};

static MGR: OnceLock<Mutex<Manager>> = OnceLock::new();
fn mgr() -> &'static Mutex<Manager> {
    MGR.get_or_init(|| Mutex::new(Manager::new(ApiVersion::V0404, default_backend)))
}
fn lock() -> MutexGuard<'static, Manager> {
    mgr().lock().unwrap_or_else(|e| e.into_inner())
}
fn rc<T>(r: Res<T>) -> c_long {
    code(r) as c_long
}
const NULLP: c_long = ERR_NULLPARAMETER as c_long;

#[no_mangle]
pub unsafe extern "system" fn PassThruOpen(_p_name: *const c_void, p_device_id: *mut c_ulong) -> c_long {
    if p_device_id.is_null() {
        return NULLP;
    }
    match lock().open(None) {
        Ok(id) => {
            *p_device_id = id as c_ulong;
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruClose(device_id: c_ulong) -> c_long {
    rc(lock().close(device_id as u32))
}

#[no_mangle]
pub unsafe extern "system" fn PassThruConnect(device_id: c_ulong, protocol_id: c_ulong, flags: c_ulong, baud: c_ulong, p_channel_id: *mut c_ulong) -> c_long {
    if p_channel_id.is_null() {
        return NULLP;
    }
    match lock().connect(device_id as u32, protocol_id as u32, flags as u32, baud as u32) {
        Ok(id) => {
            *p_channel_id = id as c_ulong;
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruDisconnect(channel_id: c_ulong) -> c_long {
    rc(lock().disconnect(channel_id as u32))
}

#[no_mangle]
pub unsafe extern "system" fn PassThruReadMsgs(channel_id: c_ulong, p_msg: *mut Msg04, p_num_msgs: *mut c_ulong, timeout: c_ulong) -> c_long {
    if p_msg.is_null() || p_num_msgs.is_null() {
        return NULLP;
    }
    let want = *p_num_msgs as usize;
    if want == 0 {
        return 0;
    }
    let (msgs, status) = read_blocking(mgr(), channel_id as u32, want, timeout as u32);
    for (i, m) in msgs.iter().enumerate() {
        (*p_msg.add(i)).fill(m);
    }
    *p_num_msgs = msgs.len() as c_ulong;
    if !msgs.is_empty() {
        lock().trace(&trace_msgs("PassThruReadMsgs", channel_id as u32, &msgs));
    }
    status as c_long
}

#[no_mangle]
pub unsafe extern "system" fn PassThruWriteMsgs(channel_id: c_ulong, p_msg: *const Msg04, p_num_msgs: *mut c_ulong, _timeout: c_ulong) -> c_long {
    if p_msg.is_null() || p_num_msgs.is_null() {
        return NULLP;
    }
    let msgs: Vec<Message> = (0..*p_num_msgs as usize).map(|i| (*p_msg.add(i)).to_message()).collect();
    let mut m = lock();
    m.trace(&trace_msgs("PassThruWriteMsgs", channel_id as u32, &msgs));
    match m.write(channel_id as u32, &msgs) {
        Ok(n) => {
            *p_num_msgs = n as c_ulong;
            0
        }
        Err(e) => {
            *p_num_msgs = 0;
            e as c_long
        }
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruStartPeriodicMsg(channel_id: c_ulong, p_msg: *const Msg04, p_msg_id: *mut c_ulong, time_interval: c_ulong) -> c_long {
    if p_msg.is_null() || p_msg_id.is_null() {
        return NULLP;
    }
    match lock().start_periodic(channel_id as u32, &(*p_msg).to_message(), time_interval as u32) {
        Ok(id) => {
            *p_msg_id = id as c_ulong;
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruStopPeriodicMsg(channel_id: c_ulong, msg_id: c_ulong) -> c_long {
    rc(lock().stop_periodic(channel_id as u32, msg_id as u32))
}

#[no_mangle]
pub unsafe extern "system" fn PassThruStartMsgFilter(channel_id: c_ulong, filter_type: c_ulong, p_mask: *const Msg04, p_pattern: *const Msg04, p_flow: *const Msg04, p_filter_id: *mut c_ulong) -> c_long {
    if p_mask.is_null() || p_pattern.is_null() || p_filter_id.is_null() {
        return NULLP;
    }
    let flow = (!p_flow.is_null()).then(|| (*p_flow).to_message());
    match lock().start_filter(channel_id as u32, filter_type as u32, &(*p_mask).to_message(), &(*p_pattern).to_message(), flow.as_ref()) {
        Ok(id) => {
            *p_filter_id = id as c_ulong;
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruStopMsgFilter(channel_id: c_ulong, filter_id: c_ulong) -> c_long {
    rc(lock().stop_filter(channel_id as u32, filter_id as u32))
}

#[no_mangle]
pub unsafe extern "system" fn PassThruSetProgrammingVoltage(device_id: c_ulong, pin: c_ulong, voltage: c_ulong) -> c_long {
    rc(lock().set_programming_voltage(device_id as u32, pin as u32, voltage as u32))
}

#[no_mangle]
pub unsafe extern "system" fn PassThruReadVersion(device_id: c_ulong, p_fw: *mut c_char, p_dll: *mut c_char, p_api: *mut c_char) -> c_long {
    if p_fw.is_null() || p_dll.is_null() || p_api.is_null() {
        return NULLP;
    }
    match lock().read_version(device_id as u32) {
        Ok((fw, dll, api)) => {
            write_cstr(p_fw, &fw, 80);
            write_cstr(p_dll, &dll, 80);
            write_cstr(p_api, &api, 80);
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruGetLastError(p_error_description: *mut c_char) -> c_long {
    if p_error_description.is_null() {
        return NULLP;
    }
    write_cstr(p_error_description, lock().last_error(), 80);
    0
}

#[no_mangle]
pub unsafe extern "system" fn PassThruIoctl(handle_id: c_ulong, ioctl_id: c_ulong, p_input: *mut c_void, p_output: *mut c_void) -> c_long {
    ioctl_dispatch(&mut lock(), handle_id as u32, ioctl_id as u32, p_input, p_output) as c_long
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c_abi_roundtrip() {
        unsafe {
            let (mut dev, mut ch) = (0 as c_ulong, 0 as c_ulong);
            assert_eq!(PassThruOpen(std::ptr::null(), &mut dev), 0);
            assert_eq!(PassThruConnect(dev, ISO15765 as c_ulong, 0, 500_000, &mut ch), 0);
            let mut ver = [[0 as c_char; 80]; 3];
            assert_eq!(PassThruReadVersion(dev, ver[0].as_mut_ptr(), ver[1].as_mut_ptr(), ver[2].as_mut_ptr()), 0);
            assert_eq!(ver[2][0] as u8, b'0');
            assert_eq!(ver[2][1] as u8, b'4');
            let mut mv: c_ulong = 0;
            assert_eq!(PassThruIoctl(dev, READ_VBATT as c_ulong, std::ptr::null_mut(), &mut mv as *mut _ as *mut c_void), 0);
            assert_eq!(mv, 12_600);
            assert_eq!(PassThruDisconnect(ch), 0);
            assert_eq!(PassThruClose(dev), 0);
            assert_eq!(PassThruClose(dev), ERR_INVALID_DEVICE_ID as c_long);
        }
    }
}
