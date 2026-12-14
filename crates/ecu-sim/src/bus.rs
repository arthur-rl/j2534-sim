//! Synchronous virtual CAN bus hosting every enabled ECU of the shared config.
use crate::uds::{self, Runtime};
use j2534_core::isotp::{self, CfResult, Pci, Reassembler, Segmenter};
use shared::{CanFrame, Dir, LogKind, SimShared};
use std::sync::Arc;
use std::time::Instant;

/// ISO 15765-4 functional request ids (OBD).
const FUNCTIONAL_11BIT: u32 = 0x7DF;
const FUNCTIONAL_29BIT: u32 = 0x18DB_33F1;
/// ECU frames are padded to 8 bytes with this value.
const ECU_PAD: Option<u8> = Some(0xAA);

#[derive(Default)]
struct EcuTp {
    rx: Option<Reassembler>,
    tx: Option<Segmenter>,
}

#[derive(Clone, Debug)]
pub struct EcuStatus {
    pub session: u8,
    pub unlocked: bool,
    pub dtc_setting_on: bool,
}

pub struct Bus {
    shared: Arc<SimShared>,
    rts: Vec<Runtime>,
    tps: Vec<EcuTp>,
    t0: Instant,
}

impl Bus {
    pub fn new(shared: Arc<SimShared>) -> Self {
        Self { shared, rts: vec![], tps: vec![], t0: Instant::now() }
    }

    pub fn status(&self) -> Vec<EcuStatus> {
        self.rts.iter().map(|r| EcuStatus { session: r.session, unlocked: r.unlocked, dtc_setting_on: r.dtc_setting_on }).collect()
    }

    /// Put one frame on the bus; returns every frame the ECUs emitted in response.
    pub fn process_frame(&mut self, f: &CanFrame) -> Vec<CanFrame> {
        let mut cfg = self.shared.cfg.lock().unwrap();
        cfg.tick(self.t0.elapsed().as_secs_f64());
        while self.rts.len() < cfg.ecus.len() {
            self.rts.push(Runtime::new());
            self.tps.push(EcuTp::default());
        }
        self.shared.log(LogKind::Can, Dir::Tx, fmt_frame(f));
        let mut out = Vec::new();
        let now = Instant::now();
        for (i, p) in cfg.ecus.iter_mut().enumerate() {
            if !p.enabled || f.ext != p.ext_ids {
                continue;
            }
            let functional = f.id == if f.ext { FUNCTIONAL_29BIT } else { FUNCTIONAL_11BIT };
            if f.id != p.req_id && !functional {
                continue;
            }
            let (rt, tp) = (&mut self.rts[i], &mut self.tps[i]);
            let (resp_id, resp_ext, sh) = (p.resp_id, p.ext_ids, &self.shared);
            let emit = |frames: Vec<Vec<u8>>, out: &mut Vec<CanFrame>| {
                for d in frames {
                    let fr = CanFrame { id: resp_id, ext: resp_ext, data: d };
                    sh.log(LogKind::Can, Dir::Rx, fmt_frame(&fr));
                    out.push(fr);
                }
            };
            // Complete UDS request -> run service -> segment response.
            let mut request: Option<Vec<u8>> = None;
            match isotp::parse(&f.data) {
                Some(Pci::Single(d)) => request = Some(d.to_vec()),
                Some(Pci::First { total, data }) if !functional => {
                    tp.rx = Some(Reassembler::new(total, data));
                    emit(vec![isotp::encode_fc(0, p.timing.block_size, p.timing.stmin, ECU_PAD)], &mut out);
                }
                Some(Pci::Consecutive { sn, data }) => {
                    let res = tp.rx.as_mut().map(|r| r.on_cf(sn, data, p.timing.block_size));
                    match res {
                        Some(CfResult::NeedFc) => emit(vec![isotp::encode_fc(0, p.timing.block_size, p.timing.stmin, ECU_PAD)], &mut out),
                        Some(CfResult::Done(m)) => {
                            tp.rx = None;
                            request = Some(m);
                        }
                        Some(CfResult::Error) => tp.rx = None,
                        _ => {}
                    }
                }
                Some(Pci::FlowControl { status: 0, bs, .. }) => {
                    if let Some(seg) = tp.tx.as_mut() {
                        let mut frames = vec![];
                        for _ in 0..(if bs == 0 { usize::MAX } else { bs as usize }) {
                            match seg.next_cf(ECU_PAD) {
                                Some(d) => frames.push(d),
                                None => break,
                            }
                        }
                        if seg.done() {
                            tp.tx = None;
                        }
                        emit(frames, &mut out);
                    }
                }
                Some(Pci::FlowControl { .. }) => tp.tx = None, // wait/overflow: abort
                _ => {}
            }
            if let Some(req) = request {
                self.shared.log(LogKind::Uds, Dir::Tx, format!("{}: {}", p.name, uds::describe(&req)));
                let resp = uds::handle(p, rt, &req, now);
                // ISO 14229: no negative reply to functional requests for "not supported"-type NRCs.
                let resp = resp.filter(|r| {
                    !(functional && r.len() == 3 && r[0] == 0x7F && matches!(r[2], 0x11 | 0x12 | 0x31 | 0x7E | 0x7F))
                });
                if let Some(r) = resp {
                    self.shared.log(LogKind::Uds, Dir::Rx, format!("{}: {}", p.name, uds::describe(&r)));
                    if let Some(mut seg) = Segmenter::new(&r) {
                        let first = seg.first(ECU_PAD);
                        tp.tx = (!seg.done()).then_some(seg);
                        if tp.tx.is_some() {
                            self.shared.log(LogKind::IsoTp, Dir::Rx, format!("{}: multi-frame response, {} bytes", p.name, r.len()));
                        }
                        emit(vec![first], &mut out);
                    }
                }
            }
        }
        out
    }
}

pub fn fmt_frame(f: &CanFrame) -> String {
    let d = f.data.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
    if f.ext { format!("{:08X} [{}] {d}", f.id, f.data.len()) } else { format!("{:03X} [{}] {d}", f.id, f.data.len()) }
}
