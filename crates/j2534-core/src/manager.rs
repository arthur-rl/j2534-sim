//! Device / channel / filter / periodic-message model, independent of API
//! version. The shims translate C structs into calls on [`Manager`].
use crate::backend::{ApiVersion, BusBackend};
use crate::consts::*;
use crate::isotp::{self, CfResult, Pci, Reassembler, Segmenter};
use crate::message::Message;
use shared::CanFrame;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, u32>;

struct Device {
    #[allow(dead_code)]
    name: String,
}

struct Filter {
    ftype: u32,
    mask: Message,
    pattern: Message,
    flow: Option<Message>,
}

struct Periodic {
    msg: Message,
    interval: Duration,
    next: Instant,
}

struct Channel {
    device: u32,
    protocol: u32,
    flags: u32,
    /// Some(physical channel id) for 05.00 logical channels
    physical: Option<u32>,
    filters: HashMap<u32, Filter>,
    periodic: HashMap<u32, Periodic>,
    rx: VecDeque<Message>,
    cfg: HashMap<u32, u32>,
    tp_rx: HashMap<u32, Reassembler>,
}

fn be32(d: &[u8]) -> u32 {
    u32::from_be_bytes([d[0], d[1], d[2], d[3]])
}

impl Channel {
    fn cfgv(&self, p: u32) -> u32 {
        *self.cfg.get(&p).unwrap_or(&0)
    }
    fn matches(mask: &[u8], pattern: &[u8], data: &[u8]) -> bool {
        let n = mask.len().min(pattern.len());
        data.len() >= n && (0..n).all(|i| data[i] & mask[i] == pattern[i] & mask[i])
    }
    /// J2534: with no PASS/FC filter nothing is received; BLOCK wins.
    fn passes(&self, d: &[u8]) -> bool {
        let hit = |t: u32| self.filters.values().any(|f| f.ftype == t && Self::matches(&f.mask.data, &f.pattern.data, d));
        !hit(BLOCK_FILTER) && hit(PASS_FILTER)
    }
    /// For an incoming ISO-TP frame id, find the CAN id we must use for flow control.
    fn fc_tx_for_rx(&self, rx_id: u32) -> Option<u32> {
        self.filters.values().filter(|f| f.ftype == FLOW_CONTROL_FILTER).find_map(|f| {
            let (m, p) = (be32(&f.mask.data), be32(&f.pattern.data));
            if rx_id & m == p & m { f.flow.as_ref().map(|x| be32(&x.data)) } else { None }
        })
    }
    /// For an outgoing ISO-TP request id, find the id we expect the ECU to answer on.
    fn fc_rx_for_tx(&self, tx_id: u32) -> Option<u32> {
        self.filters
            .values()
            .filter(|f| f.ftype == FLOW_CONTROL_FILTER)
            .find(|f| f.flow.as_ref().map(|m| be32(&m.data)) == Some(tx_id))
            .map(|f| be32(&f.pattern.data))
    }
    fn is_ext(&self, tx_flags: u32) -> bool {
        (self.flags | tx_flags) & CAN_29BIT_ID != 0
    }
}

pub struct Manager {
    api: ApiVersion,
    factory: fn() -> Box<dyn BusBackend>,
    backend: Option<Box<dyn BusBackend>>,
    devices: HashMap<u32, Device>,
    channels: HashMap<u32, Channel>,
    next_id: u32,
    last_error: String,
    start: Instant,
    scan_cursor: usize,
    scanned: bool,
}

impl Manager {
    pub fn new(api: ApiVersion, factory: fn() -> Box<dyn BusBackend>) -> Self {
        Self {
            api,
            factory,
            backend: None,
            devices: HashMap::new(),
            channels: HashMap::new(),
            next_id: 1,
            last_error: String::new(),
            start: Instant::now(),
            scan_cursor: 0,
            scanned: false,
        }
    }
    pub fn api(&self) -> ApiVersion {
        self.api
    }
    pub fn last_error(&self) -> &str {
        &self.last_error
    }
    fn err<T>(&mut self, code: u32, msg: &str) -> Res<T> {
        self.last_error = format!("{}: {}", status_text(code), msg);
        Err(code)
    }
    fn id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }
    fn ts(&self) -> u32 {
        self.start.elapsed().as_micros() as u32
    }
    pub fn trace(&mut self, text: &str) {
        let api = self.api;
        if let Some(b) = self.backend.as_mut() {
            b.log(api, text);
        }
    }
    fn report_channels(&mut self) {
        let (api, n) = (self.api, self.channels.len() as u32);
        if let Some(b) = self.backend.as_mut() {
            b.channels(api, n);
        }
    }
    pub fn backend_name(&self) -> &'static str {
        self.backend.as_ref().map(|b| b.name()).unwrap_or("none")
    }

    // ------------------------------------------------ device level -----

    /// 05.00: enumerate available devices; returns the count.
    pub fn scan_devices(&mut self) -> u32 {
        self.scanned = true;
        self.scan_cursor = 0;
        1
    }
    /// 05.00: next enumerated device name.
    pub fn next_device(&mut self) -> Res<&'static str> {
        if !self.scanned {
            self.scan_devices();
        }
        if self.scan_cursor >= 1 {
            return self.err(ERR_BUFFER_EMPTY, "no more devices");
        }
        self.scan_cursor += 1;
        Ok(DEVICE_NAME)
    }

    pub fn open(&mut self, name: Option<&str>) -> Res<u32> {
        if let Some(n) = name {
            if !n.is_empty() && n != DEVICE_NAME {
                return self.err(ERR_INVALID_DEVICE_ID, &format!("unknown device '{n}'"));
            }
        }
        if self.devices.is_empty() {
            self.backend = Some((self.factory)());
        }
        if self.devices.len() >= 1 {
            return self.err(ERR_DEVICE_IN_USE, "simulator device already open");
        }
        let id = self.id();
        self.devices.insert(id, Device { name: DEVICE_NAME.into() });
        let be = self.backend_name();
        self.trace(&format!("PassThruOpen -> device {id} (backend: {be})"));
        Ok(id)
    }

    pub fn close(&mut self, dev: u32) -> Res<()> {
        if !self.devices.contains_key(&dev) {
            return self.err(ERR_INVALID_DEVICE_ID, "close");
        }
        self.channels.retain(|_, c| c.device != dev);
        self.report_channels();
        self.trace(&format!("PassThruClose device {dev}"));
        self.devices.remove(&dev);
        if self.devices.is_empty() {
            self.backend = None;
        }
        Ok(())
    }

    pub fn read_version(&mut self, dev: u32) -> Res<(String, String, String)> {
        if !self.devices.contains_key(&dev) {
            return self.err(ERR_INVALID_DEVICE_ID, "ReadVersion");
        }
        Ok((
            "SimPassThru FW 1.0.0".into(),
            format!("j2534-sim {} ({})", env!("CARGO_PKG_VERSION"), self.api.as_str()),
            self.api.as_str().into(),
        ))
    }

    pub fn vbatt(&mut self, dev: u32) -> Res<u32> {
        if !self.devices.contains_key(&dev) {
            return self.err(ERR_INVALID_DEVICE_ID, "READ_VBATT");
        }
        Ok(self.backend.as_mut().map(|b| b.vbatt_mv()).unwrap_or(12_000))
    }

    /// Programming voltage is accepted and ignored; nothing is ever driven.
    pub fn set_programming_voltage(&mut self, dev: u32, pin: u32, mv: u32) -> Res<()> {
        if !self.devices.contains_key(&dev) {
            return self.err(ERR_INVALID_DEVICE_ID, "SetProgrammingVoltage");
        }
        if !(0..=15).contains(&pin) {
            return self.err(ERR_PIN_INVALID, "pin");
        }
        let ok = mv == 0xFFFF_FFFE || mv == 0xFFFF_FFFF || (5_000..=20_000).contains(&mv);
        if !ok {
            return self.err(ERR_INVALID_IOCTL_VALUE, "voltage");
        }
        self.trace(&format!("PassThruSetProgrammingVoltage pin={pin} mv={mv:#X} (simulated no-op)"));
        Ok(())
    }

    // ------------------------------------------------ channels --------

    pub fn connect(&mut self, dev: u32, protocol: u32, flags: u32, baud: u32) -> Res<u32> {
        if !self.devices.contains_key(&dev) {
            return self.err(ERR_INVALID_DEVICE_ID, "connect");
        }
        if protocol != CAN && protocol != ISO15765 {
            return self.err(ERR_INVALID_PROTOCOL_ID, "only CAN and ISO15765 are simulated");
        }
        if baud == 0 || baud > 1_000_000 {
            return self.err(ERR_INVALID_BAUDRATE, "baud rate");
        }
        let id = self.new_channel(dev, protocol, flags, baud, None);
        self.trace(&format!("PassThruConnect proto={protocol} flags={flags:#X} baud={baud} -> ch {id}"));
        self.report_channels();
        Ok(id)
    }

    fn new_channel(&mut self, dev: u32, protocol: u32, flags: u32, baud: u32, physical: Option<u32>) -> u32 {
        let id = self.id();
        let mut cfg = HashMap::new();
        cfg.insert(DATA_RATE, baud);
        cfg.insert(LOOPBACK, 0);
        cfg.insert(ISO15765_BS, 0);
        cfg.insert(ISO15765_STMIN, 0);
        cfg.insert(BS_TX, 0xFFFF);
        cfg.insert(STMIN_TX, 0xFFFF);
        cfg.insert(ISO15765_WFT_MAX, 0);
        cfg.insert(BIT_SAMPLE_POINT, 80);
        cfg.insert(SYNC_JUMP_WIDTH, 15);
        self.channels.insert(
            id,
            Channel { device: dev, protocol, flags, physical, filters: HashMap::new(), periodic: HashMap::new(), rx: VecDeque::new(), cfg, tp_rx: HashMap::new() },
        );
        id
    }

    pub fn disconnect(&mut self, ch: u32) -> Res<()> {
        if self.channels.remove(&ch).is_none() {
            return self.err(ERR_INVALID_CHANNEL_ID, "disconnect");
        }
        // dropping a physical channel drops its logical children too
        self.channels.retain(|_, c| c.physical != Some(ch));
        self.trace(&format!("PassThruDisconnect ch {ch}"));
        self.report_channels();
        Ok(())
    }

    /// 05.00: create an ISO15765 logical channel on top of a physical CAN channel.
    /// `descriptor` (simulator interpretation): two big-endian u32 — tester TX
    /// CAN id, ECU response CAN id — from which the flow-control filter is built.
    pub fn logical_connect(&mut self, phys: u32, protocol: u32, flags: u32, descriptor: &[u8]) -> Res<u32> {
        let Some(p) = self.channels.get(&phys) else {
            return self.err(ERR_INVALID_CHANNEL_ID, "logical connect: physical channel");
        };
        if p.protocol != CAN || p.physical.is_some() {
            return self.err(ERR_INVALID_CHANNEL_ID, "logical channels need a physical CAN channel");
        }
        if protocol != ISO15765 {
            return self.err(ERR_INVALID_PROTOCOL_ID, "logical channel protocol");
        }
        if descriptor.len() < 8 {
            return self.err(ERR_NULLPARAMETER, "channel descriptor");
        }
        let (dev, baud) = (p.device, p.cfgv(DATA_RATE));
        let (tx, rx) = (be32(&descriptor[0..4]), be32(&descriptor[4..8]));
        let id = self.new_channel(dev, ISO15765, flags | p.flags, baud, Some(phys));
        let ext = flags & CAN_29BIT_ID != 0;
        let mk = |v: u32| Message { protocol: ISO15765, data: v.to_be_bytes().to_vec(), tx_flags: if ext { CAN_29BIT_ID } else { 0 }, ..Default::default() };
        let fid = self.id();
        self.channels.get_mut(&id).unwrap().filters.insert(
            fid,
            Filter { ftype: FLOW_CONTROL_FILTER, mask: mk(0xFFFF_FFFF), pattern: mk(rx), flow: Some(mk(tx)) },
        );
        self.trace(&format!("PassThruLogicalConnect phys={phys} tx={tx:#X} rx={rx:#X} -> ch {id}"));
        self.report_channels();
        Ok(id)
    }

    // ------------------------------------------------ filters ---------

    pub fn start_filter(&mut self, ch: u32, ftype: u32, mask: &Message, pattern: &Message, flow: Option<&Message>) -> Res<u32> {
        let Some(c) = self.channels.get(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "filter") };
        let proto = c.protocol;
        if c.filters.len() >= MAX_FILTERS {
            return self.err(ERR_EXCEEDED_LIMIT, "too many filters");
        }
        if ![mask.protocol, pattern.protocol].iter().all(|p| *p == proto) || flow.map_or(false, |f| f.protocol != proto) {
            return self.err(ERR_MSG_PROTOCOL_ID, "filter message protocol");
        }
        match ftype {
            PASS_FILTER | BLOCK_FILTER if flow.is_some() => return self.err(ERR_FAILED, "flow control msg on pass/block"),
            FLOW_CONTROL_FILTER if proto != ISO15765 || flow.is_none() => return self.err(ERR_MSG_PROTOCOL_ID, "flow control filter needs ISO15765 + flow msg"),
            PASS_FILTER | BLOCK_FILTER | FLOW_CONTROL_FILTER => {}
            _ => return self.err(ERR_INVALID_IOCTL_VALUE, "filter type"),
        }
        let min = if ftype == FLOW_CONTROL_FILTER { 4 } else { 1 };
        if mask.data.len() < min || pattern.data.len() < min || mask.data.len() != pattern.data.len() || flow.map_or(false, |f| f.data.len() < 4) {
            return self.err(ERR_INVALID_MSG, "filter message length");
        }
        let id = self.id();
        self.channels.get_mut(&ch).unwrap().filters.insert(id, Filter { ftype, mask: mask.clone(), pattern: pattern.clone(), flow: flow.cloned() });
        self.trace(&format!("PassThruStartMsgFilter ch={ch} type={ftype} -> {id}"));
        Ok(id)
    }

    pub fn stop_filter(&mut self, ch: u32, fid: u32) -> Res<()> {
        let Some(c) = self.channels.get_mut(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "stop filter") };
        if c.filters.remove(&fid).is_none() {
            return self.err(ERR_INVALID_FILTER_ID, "stop filter");
        }
        Ok(())
    }

    // ------------------------------------------------ periodic --------

    pub fn start_periodic(&mut self, ch: u32, msg: &Message, interval_ms: u32) -> Res<u32> {
        let Some(c) = self.channels.get(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "periodic") };
        if !(5..=65_535).contains(&interval_ms) {
            return self.err(ERR_INVALID_TIME_INTERVAL, "interval");
        }
        if c.periodic.len() >= MAX_PERIODIC {
            return self.err(ERR_EXCEEDED_LIMIT, "too many periodic messages");
        }
        if msg.protocol != c.protocol {
            return self.err(ERR_MSG_PROTOCOL_ID, "periodic protocol");
        }
        let id = self.id();
        self.channels.get_mut(&ch).unwrap().periodic.insert(
            id,
            Periodic { msg: msg.clone(), interval: Duration::from_millis(interval_ms as u64), next: Instant::now() },
        );
        self.tick_periodic(); // first message goes out immediately
        Ok(id)
    }

    pub fn stop_periodic(&mut self, ch: u32, mid: u32) -> Res<()> {
        let Some(c) = self.channels.get_mut(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "stop periodic") };
        if c.periodic.remove(&mid).is_none() {
            return self.err(ERR_INVALID_MSG_ID, "stop periodic");
        }
        Ok(())
    }

    /// Periodic messages are driven lazily on every API call (no worker thread).
    fn tick_periodic(&mut self) {
        let now = Instant::now();
        let due: Vec<(u32, Message)> = self
            .channels
            .iter_mut()
            .flat_map(|(id, c)| {
                c.periodic.values_mut().filter(|p| p.next <= now).map(move |p| {
                    p.next = now + p.interval;
                    (*id, p.msg.clone())
                })
            })
            .collect();
        for (ch, m) in due {
            let _ = self.write_one(ch, &m);
        }
    }

    // ------------------------------------------------ config / ioctl --

    pub fn get_config(&mut self, ch: u32, param: u32) -> Res<u32> {
        let Some(c) = self.channels.get(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "GET_CONFIG") };
        match c.cfg.get(&param) {
            Some(v) => Ok(*v),
            None if KNOWN_PARAMS.contains(&param) => Ok(0),
            None => self.err(ERR_INVALID_IOCTL_VALUE, "unknown config parameter"),
        }
    }
    pub fn set_config(&mut self, ch: u32, param: u32, value: u32) -> Res<()> {
        if !KNOWN_PARAMS.contains(&param) {
            return self.err(ERR_INVALID_IOCTL_VALUE, "unknown config parameter");
        }
        let Some(c) = self.channels.get_mut(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "SET_CONFIG") };
        c.cfg.insert(param, value);
        Ok(())
    }
    pub fn clear(&mut self, ch: u32, what: u32) -> Res<()> {
        let Some(c) = self.channels.get_mut(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "clear") };
        match what {
            CLEAR_TX_BUFFER => {}
            CLEAR_RX_BUFFER => c.rx.clear(),
            CLEAR_PERIODIC_MSGS => c.periodic.clear(),
            CLEAR_MSG_FILTERS => c.filters.clear(),
            _ => {}
        }
        Ok(())
    }

    // ------------------------------------------------ write ----------

    pub fn write(&mut self, ch: u32, msgs: &[Message]) -> Res<usize> {
        self.tick_periodic();
        if !self.channels.contains_key(&ch) {
            return self.err(ERR_INVALID_CHANNEL_ID, "write");
        }
        let mut n = 0;
        for m in msgs {
            self.write_one(ch, m)?;
            n += 1;
        }
        Ok(n)
    }

    fn write_one(&mut self, ch: u32, m: &Message) -> Res<()> {
        let Some(mut c) = self.channels.remove(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "write") };
        let t = self.ts();
        let api = self.api;
        let r = match self.backend.as_deref_mut() {
            Some(be) => {
                if m.protocol != c.protocol {
                    Err((ERR_MSG_PROTOCOL_ID, "message protocol differs from channel".to_string()))
                } else if c.protocol == CAN {
                    tx_can(&mut c, be, api, m, t)
                } else {
                    tx_iso(&mut c, be, api, m, t)
                }
            }
            None => Err((ERR_DEVICE_NOT_CONNECTED, "no backend".into())),
        };
        self.channels.insert(ch, c);
        r.or_else(|(code, msg)| self.err(code, &msg))
    }

    // ------------------------------------------------ read ------------

    /// Non-blocking: up to `max` queued messages.
    pub fn poll_read(&mut self, ch: u32, max: usize) -> Res<Vec<Message>> {
        self.tick_periodic();
        let Some(c) = self.channels.get_mut(&ch) else { return self.err(ERR_INVALID_CHANNEL_ID, "read") };
        let n = max.min(c.rx.len());
        Ok(c.rx.drain(..n).collect())
    }

    /// 05.00 PassThruSelect: which of `chs` have data waiting.
    pub fn readable(&mut self, chs: &[u32]) -> Res<Vec<u32>> {
        self.tick_periodic();
        let mut out = vec![];
        for id in chs {
            match self.channels.get(id) {
                Some(c) if !c.rx.is_empty() => out.push(*id),
                Some(_) => {}
                None => return self.err(ERR_INVALID_CHANNEL_ID, "select"),
            }
        }
        Ok(out)
    }
}

pub const DEVICE_NAME: &str = "J2534 Simulator";

/// J2534 ReadMsgs semantics: wait up to `timeout_ms` for `max` messages.
/// Returns what was read plus the status the C API must return
/// (ERR_BUFFER_EMPTY / ERR_TIMEOUT / STATUS_NOERROR). The lock is released
/// between polls so other threads can use the device meanwhile.
pub fn read_blocking(m: &Mutex<Manager>, ch: u32, max: usize, timeout_ms: u32) -> (Vec<Message>, u32) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    let mut got: Vec<Message> = Vec::new();
    loop {
        {
            let mut g = m.lock().unwrap();
            match g.poll_read(ch, max - got.len()) {
                Ok(v) => got.extend(v),
                Err(code) => return (got, code),
            }
        }
        if got.len() >= max {
            return (got, STATUS_NOERROR);
        }
        if timeout_ms == 0 || Instant::now() >= deadline {
            return if got.is_empty() {
                (got, if timeout_ms == 0 { ERR_BUFFER_EMPTY } else { ERR_TIMEOUT })
            } else {
                (got, ERR_TIMEOUT)
            };
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

// ---------------------------------------------------------- bus side ----

type TxErr = (u32, String);

fn tx_can(c: &mut Channel, be: &mut dyn BusBackend, api: ApiVersion, m: &Message, t: u32) -> Result<(), TxErr> {
    if m.data.len() < 4 || m.data.len() > 12 {
        return Err((ERR_INVALID_MSG, "CAN message needs 4-byte id + ≤8 data bytes".into()));
    }
    let id = be32(&m.data);
    let ext = c.is_ext(m.tx_flags);
    if !ext && id > 0x7FF {
        return Err((ERR_INVALID_MSG, "id > 0x7FF without CAN_29BIT_ID".into()));
    }
    if c.cfgv(LOOPBACK) != 0 {
        c.rx.push_back(Message { protocol: CAN, rx_status: TX_MSG_TYPE | if ext { CAN_29BIT_ID } else { 0 }, timestamp: t, data: m.data.clone(), ..Default::default() });
    }
    let rx = be
        .exchange(api, &[CanFrame { id, ext, data: m.data[4..].to_vec() }])
        .map_err(|e| (ERR_DEVICE_NOT_CONNECTED, e))?;
    pump(c, be, api, rx, t);
    Ok(())
}

fn tx_iso(c: &mut Channel, be: &mut dyn BusBackend, api: ApiVersion, m: &Message, t: u32) -> Result<(), TxErr> {
    if m.data.len() < 5 {
        return Err((ERR_INVALID_MSG, "ISO15765 message needs 4-byte id + payload".into()));
    }
    let id = be32(&m.data);
    let ext = c.is_ext(m.tx_flags);
    let Some(rx_id) = c.fc_rx_for_tx(id) else {
        return Err((ERR_NO_FLOW_CONTROL, format!("no FLOW_CONTROL filter for tx id {id:#X}")));
    };
    let pad = (m.tx_flags & ISO15765_FRAME_PAD != 0).then_some(0u8);
    let mk = |d: Vec<u8>| CanFrame { id, ext, data: d };
    let mut seg = Segmenter::new(&m.data[4..]).ok_or((ERR_INVALID_MSG, "payload length 1..4095".to_string()))?;
    let io = |e: String| (ERR_DEVICE_NOT_CONNECTED, e);
    let mut pending = be.exchange(api, &[mk(seg.first(pad))]).map_err(io)?;
    let mut inbound: Vec<CanFrame> = Vec::new();
    while !seg.done() {
        let pos = pending
            .iter()
            .position(|f| f.id == rx_id && matches!(isotp::parse(&f.data), Some(Pci::FlowControl { .. })))
            .ok_or((ERR_TIMEOUT, "no flow-control frame from ECU".to_string()))?;
        let fc = pending.remove(pos);
        let Some(Pci::FlowControl { status, bs, .. }) = isotp::parse(&fc.data) else { unreachable!() };
        if status != 0 {
            return Err((ERR_FAILED, format!("ECU flow control status {status} (wait/overflow)")));
        }
        let mut burst = vec![];
        for _ in 0..(if bs == 0 { usize::MAX } else { bs as usize }) {
            match seg.next_cf(pad) {
                Some(d) => burst.push(mk(d)),
                None => break,
            }
        }
        inbound.append(&mut pending);
        pending = be.exchange(api, &burst).map_err(io)?;
    }
    c.rx.push_back(Message {
        protocol: ISO15765,
        rx_status: TX_MSG_TYPE | TX_INDICATION | if ext { CAN_29BIT_ID } else { 0 },
        timestamp: t,
        data: id.to_be_bytes().to_vec(),
        ..Default::default()
    });
    inbound.append(&mut pending);
    pump(c, be, api, inbound, t);
    Ok(())
}

/// Route frames coming off the bus into the channel's receive queue,
/// applying filters and (for ISO15765) reassembly + flow control.
fn pump(c: &mut Channel, be: &mut dyn BusBackend, api: ApiVersion, frames: Vec<CanFrame>, t: u32) {
    let mut q: VecDeque<CanFrame> = frames.into();
    let mut guard = 0;
    while let Some(f) = q.pop_front() {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let st = if f.ext { CAN_29BIT_ID } else { 0 };
        let mut idb = f.id.to_be_bytes().to_vec();
        if c.protocol == CAN {
            idb.extend_from_slice(&f.data);
            if c.passes(&idb) {
                c.rx.push_back(Message { protocol: CAN, rx_status: st, timestamp: t, data: idb, ..Default::default() });
            }
            continue;
        }
        let Some(fc_tx) = c.fc_tx_for_rx(f.id) else { continue };
        let (bs, stmin) = (c.cfgv(ISO15765_BS) as u8, c.cfgv(ISO15765_STMIN) as u8);
        let fc_frame = |status| CanFrame { id: fc_tx, ext: f.ext, data: isotp::encode_fc(status, bs, stmin, Some(0)) };
        let msg = |c: &mut Channel, rx_status: u32, payload: &[u8]| {
            let mut d = idb.clone();
            d.extend_from_slice(payload);
            c.rx.push_back(Message { protocol: ISO15765, rx_status, timestamp: t, data: d, ..Default::default() });
        };
        match isotp::parse(&f.data) {
            Some(Pci::Single(p)) => msg(c, st, p),
            Some(Pci::First { total, data }) => {
                c.tp_rx.insert(f.id, Reassembler::new(total, data));
                msg(c, st | START_OF_MESSAGE, &[]);
                q.extend(be.exchange(api, &[fc_frame(0)]).unwrap_or_default());
            }
            Some(Pci::Consecutive { sn, data }) => {
                let res = c.tp_rx.get_mut(&f.id).map(|r| r.on_cf(sn, data, bs));
                match res {
                    Some(CfResult::NeedFc) => q.extend(be.exchange(api, &[fc_frame(0)]).unwrap_or_default()),
                    Some(CfResult::Done(p)) => {
                        c.tp_rx.remove(&f.id);
                        msg(c, st, &p);
                    }
                    Some(CfResult::Error) => {
                        c.tp_rx.remove(&f.id);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
