//! Version-neutral message plus the two on-the-wire C layouts.
use std::os::raw::{c_char, c_ulong};

/// Neutral message: `data` = 4-byte big-endian CAN ID followed by payload,
/// exactly what J2534 clients exchange for CAN / ISO15765.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub protocol: u32,
    pub rx_status: u32,
    pub tx_flags: u32,
    pub timestamp: u32,
    pub extra_data_index: u32,
    pub data: Vec<u8>,
}

impl Message {
    pub fn can_id(&self) -> Option<u32> {
        self.data.get(..4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// 04.04 PASSTHRU_MSG: payload is stored inline (4128 bytes).
#[repr(C)]
#[derive(Clone)]
pub struct Msg04 {
    pub protocol_id: c_ulong,
    pub rx_status: c_ulong,
    pub tx_flags: c_ulong,
    pub timestamp: c_ulong,
    pub data_size: c_ulong,
    pub extra_data_index: c_ulong,
    pub data: [u8; 4128],
}

impl Msg04 {
    pub fn to_message(&self) -> Message {
        let n = (self.data_size as usize).min(self.data.len());
        Message {
            protocol: self.protocol_id as u32,
            rx_status: self.rx_status as u32,
            tx_flags: self.tx_flags as u32,
            timestamp: self.timestamp as u32,
            extra_data_index: self.extra_data_index as u32,
            data: self.data[..n].to_vec(),
        }
    }
    pub fn fill(&mut self, m: &Message) {
        let n = m.data.len().min(self.data.len());
        self.protocol_id = m.protocol as c_ulong;
        self.rx_status = m.rx_status as c_ulong;
        self.tx_flags = m.tx_flags as c_ulong;
        self.timestamp = m.timestamp as c_ulong;
        self.data_size = n as c_ulong;
        self.extra_data_index = m.extra_data_index as c_ulong;
        self.data[..n].copy_from_slice(&m.data[..n]);
    }
}

/// 05.00 PASSTHRU_MSG: pointer-based buffer owned by the caller, plus a
/// message handle. Field order follows my reading of the 05.00 header —
/// **verify against the licensed spec**.
#[repr(C)]
pub struct Msg05 {
    pub msg_handle: c_ulong,
    pub protocol_id: c_ulong,
    pub rx_status: c_ulong,
    pub tx_flags: c_ulong,
    pub timestamp: c_ulong,
    pub data_length: c_ulong,
    pub extra_data_index: c_ulong,
    pub data_buffer_size: c_ulong,
    pub data_buffer: *mut u8,
}

impl Msg05 {
    /// # Safety
    /// `data_buffer` must be valid for `data_length` bytes (caller contract).
    pub unsafe fn to_message(&self) -> Message {
        let data = if self.data_buffer.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(self.data_buffer, self.data_length as usize).to_vec()
        };
        Message {
            protocol: self.protocol_id as u32,
            rx_status: self.rx_status as u32,
            tx_flags: self.tx_flags as u32,
            timestamp: self.timestamp as u32,
            extra_data_index: self.extra_data_index as u32,
            data,
        }
    }
    /// Returns false (and writes nothing) if the caller's buffer is too small.
    ///
    /// # Safety
    /// `data_buffer` must be valid for `data_buffer_size` bytes.
    pub unsafe fn fill(&mut self, m: &Message) -> bool {
        if self.data_buffer.is_null() || (self.data_buffer_size as usize) < m.data.len() {
            return false;
        }
        std::ptr::copy_nonoverlapping(m.data.as_ptr(), self.data_buffer, m.data.len());
        self.protocol_id = m.protocol as c_ulong;
        self.rx_status = m.rx_status as c_ulong;
        self.tx_flags = m.tx_flags as c_ulong;
        self.timestamp = m.timestamp as c_ulong;
        self.data_length = m.data.len() as c_ulong;
        self.extra_data_index = m.extra_data_index as c_ulong;
        true
    }
}

#[repr(C)]
pub struct SConfig {
    pub parameter: c_ulong,
    pub value: c_ulong,
}
#[repr(C)]
pub struct SConfigList {
    pub num_of_params: c_ulong,
    pub config_ptr: *mut SConfig,
}

/// 05.00 device enumeration record (SDEVICE).
#[repr(C)]
pub struct SDevice {
    pub device_name: [c_char; 80],
    pub device_available: c_ulong,
    pub device_dll_fw_status: c_ulong,
    pub device_connect_media: c_ulong,
    pub device_connect_speed: c_ulong,
    pub device_signal_quality: c_ulong,
    pub device_signal_strength: c_ulong,
}

/// 05.00 SCHANNELSET used by PassThruSelect.
#[repr(C)]
pub struct SChannelSet {
    pub channel_count: c_ulong,
    pub channel_list_ptr: *mut c_ulong,
}

/// 05.00 RESOURCE_STRUCT (declared; resource queries are not implemented yet).
#[repr(C)]
pub struct ResourceStruct {
    pub connector: c_ulong,
    pub num_of_resources: c_ulong,
    pub resource_list_ptr: *mut c_ulong,
}
