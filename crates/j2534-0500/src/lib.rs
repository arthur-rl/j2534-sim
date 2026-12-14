//! J2534-1 **API 05.00** C-ABI shim: pointer-based PASSTHRU_MSG, device
//! enumeration (ScanForDevices / GetNextDevice), logical channels and
//! PassThruSelect / PassThruQueueMsgs, on top of the same
//! `j2534_core::Manager` used by the 04.04 shim.
//!
//! Signatures follow my reading of the 05.00 header; verify against the
//! licensed SAE J2534-1 (2019) text before relying on them in production.
#![allow(clippy::missing_safety_doc)]
use ecu_sim::default_backend;
use j2534_core::consts::*;
use j2534_core::ffi::{code, ioctl_dispatch, trace_msgs, write_cstr};
use j2534_core::message::{Msg05, SChannelSet, SDevice};
use j2534_core::{read_blocking, ApiVersion, Manager, Message, Res};
use std::ffi::CStr;
use std::os::raw::{c_char, c_long, c_ulong, c_void};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

static MGR: OnceLock<Mutex<Manager>> = OnceLock::new();
fn mgr() -> &'static Mutex<Manager> {
    MGR.get_or_init(|| Mutex::new(Manager::new(ApiVersion::V0500, default_backend)))
}
fn lock() -> MutexGuard<'static, Manager> {
    mgr().lock().unwrap_or_else(|e| e.into_inner())
}
fn rc<T>(r: Res<T>) -> c_long {
    code(r) as c_long
}
const NULLP: c_long = ERR_NULLPARAMETER as c_long;

// ---------------------------------------------------------- discovery ----

#[no_mangle]
pub unsafe extern "system" fn PassThruScanForDevices(p_device_count: *mut c_ulong) -> c_long {
    if p_device_count.is_null() {
        return NULLP;
    }
    *p_device_count = lock().scan_devices() as c_ulong;
    0
}

#[no_mangle]
pub unsafe extern "system" fn PassThruGetNextDevice(ps_device: *mut SDevice) -> c_long {
    if ps_device.is_null() {
        return NULLP;
    }
    match lock().next_device() {
        Ok(name) => {
            let d = &mut *ps_device;
            write_cstr(d.device_name.as_mut_ptr(), name, 80);
            // Status / media constants are placeholders until verified against the 05.00 tables.
            d.device_available = 1;
            d.device_dll_fw_status = 0;
            d.device_connect_media = 0;
            d.device_connect_speed = 0;
            d.device_signal_quality = 100;
            d.device_signal_strength = 100;
            0
        }
        Err(e) => e as c_long,
    }
}

// ------------------------------------------------------ device / channel --

#[no_mangle]
pub unsafe extern "system" fn PassThruOpen(p_name: *const c_void, p_device_id: *mut c_ulong) -> c_long {
    if p_device_id.is_null() {
        return NULLP;
    }
    let name = (!p_name.is_null()).then(|| CStr::from_ptr(p_name as *const c_char).to_string_lossy().into_owned());
    match lock().open(name.as_deref()) {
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

/// Simulator interpretation of the descriptor: two big-endian u32
/// (tester TX CAN id, ECU response CAN id). See README.
#[no_mangle]
pub unsafe extern "system" fn PassThruLogicalConnect(physical_channel_id: c_ulong, protocol_id: c_ulong, flags: c_ulong, p_channel_descriptor: *const c_void, p_channel_id: *mut c_ulong) -> c_long {
    if p_channel_descriptor.is_null() || p_channel_id.is_null() {
        return NULLP;
    }
    let desc = std::slice::from_raw_parts(p_channel_descriptor as *const u8, 8);
    match lock().logical_connect(physical_channel_id as u32, protocol_id as u32, flags as u32, desc) {
        Ok(id) => {
            *p_channel_id = id as c_ulong;
            0
        }
        Err(e) => e as c_long,
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruLogicalDisconnect(channel_id: c_ulong) -> c_long {
    rc(lock().disconnect(channel_id as u32))
}

// ------------------------------------------------------------- messages --

#[no_mangle]
pub unsafe extern "system" fn PassThruReadMsgs(channel_id: c_ulong, p_msg: *mut Msg05, p_num_msgs: *mut c_ulong, timeout: c_ulong) -> c_long {
    if p_msg.is_null() || p_num_msgs.is_null() {
        return NULLP;
    }
    let want = *p_num_msgs as usize;
    if want == 0 {
        return 0;
    }
    let (msgs, mut status) = read_blocking(mgr(), channel_id as u32, want, timeout as u32);
    let mut delivered = 0;
    for (i, m) in msgs.iter().enumerate() {
        if !(*p_msg.add(i)).fill(m) {
            status = ERR_BUFFER_OVERFLOW; // caller's DataBuffer too small
            break;
        }
        delivered += 1;
    }
    *p_num_msgs = delivered as c_ulong;
    if delivered > 0 {
        lock().trace(&trace_msgs("PassThruReadMsgs", channel_id as u32, &msgs[..delivered]));
    }
    status as c_long
}

unsafe fn queue(channel_id: c_ulong, p_msg: *const Msg05, p_num_msgs: *mut c_ulong, label: &str) -> c_long {
    if p_msg.is_null() || p_num_msgs.is_null() {
        return NULLP;
    }
    let msgs: Vec<Message> = (0..*p_num_msgs as usize).map(|i| (*p_msg.add(i)).to_message()).collect();
    let mut m = lock();
    m.trace(&trace_msgs(label, channel_id as u32, &msgs));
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
pub unsafe extern "system" fn PassThruQueueMsgs(channel_id: c_ulong, p_msg: *const Msg05, p_num_msgs: *mut c_ulong) -> c_long {
    queue(channel_id, p_msg, p_num_msgs, "PassThruQueueMsgs")
}

/// Kept so tools that probe both entry points work against this shim.
#[no_mangle]
pub unsafe extern "system" fn PassThruWriteMsgs(channel_id: c_ulong, p_msg: *const Msg05, p_num_msgs: *mut c_ulong, _timeout: c_ulong) -> c_long {
    queue(channel_id, p_msg, p_num_msgs, "PassThruWriteMsgs")
}

#[no_mangle]
pub unsafe extern "system" fn PassThruSelect(p_channel_set: *mut SChannelSet, select_type: c_ulong, timeout: c_ulong) -> c_long {
    if p_channel_set.is_null() || (*p_channel_set).channel_list_ptr.is_null() {
        return NULLP;
    }
    if select_type as u32 != READABLE_TYPE {
        return ERR_NOT_SUPPORTED as c_long;
    }
    let set = &mut *p_channel_set;
    let chans: Vec<u32> = (0..set.channel_count as usize).map(|i| *set.channel_list_ptr.add(i) as u32).collect();
    let deadline = Instant::now() + Duration::from_millis(timeout as u64);
    loop {
        match lock().readable(&chans) {
            Err(e) => return e as c_long,
            Ok(ready) if !ready.is_empty() => {
                for (i, c) in ready.iter().enumerate() {
                    *set.channel_list_ptr.add(i) = *c as c_ulong;
                }
                set.channel_count = ready.len() as c_ulong;
                return 0;
            }
            Ok(_) => {}
        }
        if Instant::now() >= deadline {
            set.channel_count = 0;
            return ERR_TIMEOUT as c_long;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[no_mangle]
pub unsafe extern "system" fn PassThruStartPeriodicMsg(channel_id: c_ulong, p_msg: *const Msg05, p_msg_id: *mut c_ulong, time_interval: c_ulong) -> c_long {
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
pub unsafe extern "system" fn PassThruStartMsgFilter(channel_id: c_ulong, filter_type: c_ulong, p_mask: *const Msg05, p_pattern: *const Msg05, p_flow: *const Msg05, p_filter_id: *mut c_ulong) -> c_long {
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
    use j2534_core::manager::DEVICE_NAME;
    #[test]
    fn c_abi_discovery_logical_and_pointer_messages() {
        unsafe {
            let mut n: c_ulong = 0;
            assert_eq!(PassThruScanForDevices(&mut n), 0);
            assert_eq!(n, 1);
            let mut d: SDevice = std::mem::zeroed();
            assert_eq!(PassThruGetNextDevice(&mut d), 0);
            assert_eq!(CStr::from_ptr(d.device_name.as_ptr()).to_str().unwrap(), DEVICE_NAME);
            assert_eq!(PassThruGetNextDevice(&mut d), ERR_BUFFER_EMPTY as c_long);

            let (mut dev, mut phys, mut lch) = (0 as c_ulong, 0 as c_ulong, 0 as c_ulong);
            assert_eq!(PassThruOpen(std::ptr::null(), &mut dev), 0);
            assert_eq!(PassThruConnect(dev, CAN as c_ulong, 0, 500_000, &mut phys), 0);
            let desc: [u8; 8] = [0, 0, 7, 0xE0, 0, 0, 7, 0xE8];
            assert_eq!(PassThruLogicalConnect(phys, ISO15765 as c_ulong, 0, desc.as_ptr() as *const c_void, &mut lch), 0);

            let mut tx = [0u8, 0, 7, 0xE0, 0x22, 0xF1, 0x8C];
            let mut m = Msg05 { msg_handle: 0, protocol_id: ISO15765 as c_ulong, rx_status: 0, tx_flags: 0, timestamp: 0, data_length: tx.len() as c_ulong, extra_data_index: 0, data_buffer_size: tx.len() as c_ulong, data_buffer: tx.as_mut_ptr() };
            let mut cnt: c_ulong = 1;
            assert_eq!(PassThruQueueMsgs(lch, &m, &mut cnt), 0);

            let mut rxbuf = [0u8; 64];
            let mut rx = Msg05 { data_buffer_size: 64, data_buffer: rxbuf.as_mut_ptr(), ..std::ptr::read(&m) };
            // TX indication, START_OF_MESSAGE indication, then the reassembled response
            let mut got = 0;
            let mut found = false;
            for _ in 0..3 {
                cnt = 1;
                if PassThruReadMsgs(lch, &mut rx, &mut cnt, 100) == 0 && cnt == 1 {
                    got += 1;
                    found |= rxbuf[..rx.data_length as usize].ends_with(b"SN-000123");
                }
            }
            assert_eq!(got, 3);
            assert!(found);
            m.data_buffer = std::ptr::null_mut();
            assert_eq!(PassThruLogicalDisconnect(lch), 0);
            assert_eq!(PassThruClose(dev), 0);
        }
    }
}
