//! J2534 numeric constants (values per the public 04.04 headers; the 05.00
//! additions marked below should be re-checked against your copy of the
//! SAE J2534-1 2019 spec before shipping).
#![allow(dead_code)]

// ---- status codes
pub const STATUS_NOERROR: u32 = 0x00;
pub const ERR_NOT_SUPPORTED: u32 = 0x01;
pub const ERR_INVALID_CHANNEL_ID: u32 = 0x02;
pub const ERR_INVALID_PROTOCOL_ID: u32 = 0x03;
pub const ERR_NULLPARAMETER: u32 = 0x04;
pub const ERR_INVALID_IOCTL_VALUE: u32 = 0x05;
pub const ERR_INVALID_FLAGS: u32 = 0x06;
pub const ERR_FAILED: u32 = 0x07;
pub const ERR_DEVICE_NOT_CONNECTED: u32 = 0x08;
pub const ERR_TIMEOUT: u32 = 0x09;
pub const ERR_INVALID_MSG: u32 = 0x0A;
pub const ERR_INVALID_TIME_INTERVAL: u32 = 0x0B;
pub const ERR_EXCEEDED_LIMIT: u32 = 0x0C;
pub const ERR_INVALID_MSG_ID: u32 = 0x0D;
pub const ERR_DEVICE_IN_USE: u32 = 0x0E;
pub const ERR_INVALID_IOCTL_ID: u32 = 0x0F;
pub const ERR_BUFFER_EMPTY: u32 = 0x10;
pub const ERR_BUFFER_FULL: u32 = 0x11;
pub const ERR_BUFFER_OVERFLOW: u32 = 0x12;
pub const ERR_PIN_INVALID: u32 = 0x13;
pub const ERR_CHANNEL_IN_USE: u32 = 0x14;
pub const ERR_MSG_PROTOCOL_ID: u32 = 0x15;
pub const ERR_INVALID_FILTER_ID: u32 = 0x16;
pub const ERR_NO_FLOW_CONTROL: u32 = 0x17;
pub const ERR_NOT_UNIQUE: u32 = 0x18;
pub const ERR_INVALID_BAUDRATE: u32 = 0x19;
pub const ERR_INVALID_DEVICE_ID: u32 = 0x1A;

// ---- protocol IDs
pub const J1850VPW: u32 = 1;
pub const J1850PWM: u32 = 2;
pub const ISO9141: u32 = 3;
pub const ISO14230: u32 = 4;
pub const CAN: u32 = 5;
pub const ISO15765: u32 = 6;

// ---- ioctl IDs
pub const GET_CONFIG: u32 = 0x01;
pub const SET_CONFIG: u32 = 0x02;
pub const READ_VBATT: u32 = 0x03;
pub const FIVE_BAUD_INIT: u32 = 0x04;
pub const FAST_INIT: u32 = 0x05;
pub const CLEAR_TX_BUFFER: u32 = 0x07;
pub const CLEAR_RX_BUFFER: u32 = 0x08;
pub const CLEAR_PERIODIC_MSGS: u32 = 0x09;
pub const CLEAR_MSG_FILTERS: u32 = 0x0A;
pub const CLEAR_FUNCT_MSG_LOOKUP_TABLE: u32 = 0x0B;
pub const ADD_TO_FUNCT_MSG_LOOKUP_TABLE: u32 = 0x0C;
pub const DELETE_FROM_FUNCT_MSG_LOOKUP_TABLE: u32 = 0x0D;
pub const READ_PROG_VOLTAGE: u32 = 0x0E;

// ---- config parameter IDs
pub const DATA_RATE: u32 = 0x01;
pub const LOOPBACK: u32 = 0x03;
pub const NODE_ADDRESS: u32 = 0x04;
pub const NETWORK_LINE: u32 = 0x05;
pub const BIT_SAMPLE_POINT: u32 = 0x15;
pub const SYNC_JUMP_WIDTH: u32 = 0x16;
pub const ISO15765_BS: u32 = 0x1E;
pub const ISO15765_STMIN: u32 = 0x1F;
pub const BS_TX: u32 = 0x22;
pub const STMIN_TX: u32 = 0x23;
pub const ISO15765_WFT_MAX: u32 = 0x25;
pub const CAN_MIXED_FORMAT: u32 = 0x8000;
pub const J1962_PINS: u32 = 0x8001;
pub const KNOWN_PARAMS: &[u32] = &[
    DATA_RATE, LOOPBACK, NODE_ADDRESS, NETWORK_LINE, BIT_SAMPLE_POINT, SYNC_JUMP_WIDTH,
    ISO15765_BS, ISO15765_STMIN, BS_TX, STMIN_TX, ISO15765_WFT_MAX, CAN_MIXED_FORMAT, J1962_PINS,
];

// ---- filter types
pub const PASS_FILTER: u32 = 1;
pub const BLOCK_FILTER: u32 = 2;
pub const FLOW_CONTROL_FILTER: u32 = 3;

// ---- connect / tx flags and rx status bits
pub const CAN_29BIT_ID: u32 = 0x0000_0100;
pub const ISO15765_FRAME_PAD: u32 = 0x0000_0040;
pub const TX_MSG_TYPE: u32 = 0x01;
pub const START_OF_MESSAGE: u32 = 0x02;
pub const TX_INDICATION: u32 = 0x08;

// ---- 05.00 additions (verify against spec)
pub const READABLE_TYPE: u32 = 1;

pub const MAX_FILTERS: usize = 10;
pub const MAX_PERIODIC: usize = 10;

pub fn status_text(code: u32) -> &'static str {
    match code {
        STATUS_NOERROR => "STATUS_NOERROR",
        ERR_NOT_SUPPORTED => "ERR_NOT_SUPPORTED",
        ERR_INVALID_CHANNEL_ID => "ERR_INVALID_CHANNEL_ID",
        ERR_INVALID_PROTOCOL_ID => "ERR_INVALID_PROTOCOL_ID",
        ERR_NULLPARAMETER => "ERR_NULLPARAMETER",
        ERR_INVALID_IOCTL_VALUE => "ERR_INVALID_IOCTL_VALUE",
        ERR_INVALID_FLAGS => "ERR_INVALID_FLAGS",
        ERR_FAILED => "ERR_FAILED",
        ERR_DEVICE_NOT_CONNECTED => "ERR_DEVICE_NOT_CONNECTED",
        ERR_TIMEOUT => "ERR_TIMEOUT",
        ERR_INVALID_MSG => "ERR_INVALID_MSG",
        ERR_INVALID_TIME_INTERVAL => "ERR_INVALID_TIME_INTERVAL",
        ERR_EXCEEDED_LIMIT => "ERR_EXCEEDED_LIMIT",
        ERR_INVALID_MSG_ID => "ERR_INVALID_MSG_ID",
        ERR_DEVICE_IN_USE => "ERR_DEVICE_IN_USE",
        ERR_INVALID_IOCTL_ID => "ERR_INVALID_IOCTL_ID",
        ERR_BUFFER_EMPTY => "ERR_BUFFER_EMPTY",
        ERR_BUFFER_FULL => "ERR_BUFFER_FULL",
        ERR_BUFFER_OVERFLOW => "ERR_BUFFER_OVERFLOW",
        ERR_PIN_INVALID => "ERR_PIN_INVALID",
        ERR_CHANNEL_IN_USE => "ERR_CHANNEL_IN_USE",
        ERR_MSG_PROTOCOL_ID => "ERR_MSG_PROTOCOL_ID",
        ERR_INVALID_FILTER_ID => "ERR_INVALID_FILTER_ID",
        ERR_NO_FLOW_CONTROL => "ERR_NO_FLOW_CONTROL",
        ERR_NOT_UNIQUE => "ERR_NOT_UNIQUE",
        ERR_INVALID_BAUDRATE => "ERR_INVALID_BAUDRATE",
        ERR_INVALID_DEVICE_ID => "ERR_INVALID_DEVICE_ID",
        _ => "ERR_UNKNOWN",
    }
}
