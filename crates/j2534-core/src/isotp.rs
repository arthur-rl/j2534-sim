//! ISO 15765-2 (ISO-TP) frame codec shared by the tester side (J2534 channel)
//! and the ECU side (virtual ECU). Classic CAN, normal addressing, ≤4095 bytes.

pub enum Pci<'a> {
    Single(&'a [u8]),
    First { total: usize, data: &'a [u8] },
    Consecutive { sn: u8, data: &'a [u8] },
    FlowControl { status: u8, bs: u8, stmin: u8 },
}

pub fn parse(d: &[u8]) -> Option<Pci<'_>> {
    let b0 = *d.first()?;
    match b0 >> 4 {
        0 => {
            let n = (b0 & 0x0F) as usize;
            if n == 0 || n > 7 || d.len() < 1 + n {
                return None;
            }
            Some(Pci::Single(&d[1..1 + n]))
        }
        1 => {
            if d.len() < 3 {
                return None;
            }
            let total = ((b0 & 0x0F) as usize) << 8 | d[1] as usize;
            if total < 8 {
                return None;
            }
            Some(Pci::First { total, data: &d[2..d.len().min(8)] })
        }
        2 => Some(Pci::Consecutive { sn: b0 & 0x0F, data: &d[1..d.len().min(8)] }),
        3 if d.len() >= 3 => Some(Pci::FlowControl { status: b0 & 0x0F, bs: d[1], stmin: d[2] }),
        _ => None,
    }
}

pub fn pad_frame(v: &mut Vec<u8>, pad: Option<u8>) {
    if let Some(p) = pad {
        while v.len() < 8 {
            v.push(p);
        }
    }
}

pub fn encode_fc(status: u8, bs: u8, stmin: u8, pad: Option<u8>) -> Vec<u8> {
    let mut v = vec![0x30 | (status & 0x0F), bs, stmin];
    pad_frame(&mut v, pad);
    v
}

/// Splits a payload into SF or FF + CFs.
pub struct Segmenter {
    payload: Vec<u8>,
    pos: usize,
    sn: u8,
}

impl Segmenter {
    pub fn new(p: &[u8]) -> Option<Self> {
        (!p.is_empty() && p.len() <= 4095).then(|| Self { payload: p.to_vec(), pos: 0, sn: 1 })
    }
    pub fn first(&mut self, pad: Option<u8>) -> Vec<u8> {
        let len = self.payload.len();
        let mut v;
        if len <= 7 {
            v = vec![len as u8];
            v.extend_from_slice(&self.payload);
            self.pos = len;
        } else {
            v = vec![0x10 | (len >> 8) as u8, (len & 0xFF) as u8];
            v.extend_from_slice(&self.payload[..6]);
            self.pos = 6;
        }
        pad_frame(&mut v, pad);
        v
    }
    pub fn next_cf(&mut self, pad: Option<u8>) -> Option<Vec<u8>> {
        if self.done() {
            return None;
        }
        let end = (self.pos + 7).min(self.payload.len());
        let mut v = vec![0x20 | self.sn];
        v.extend_from_slice(&self.payload[self.pos..end]);
        self.pos = end;
        self.sn = (self.sn + 1) & 0x0F;
        pad_frame(&mut v, pad);
        Some(v)
    }
    pub fn done(&self) -> bool {
        self.pos >= self.payload.len()
    }
}

pub enum CfResult {
    Continue,
    /// A block ended; the receiver must send another flow-control frame.
    NeedFc,
    Done(Vec<u8>),
    /// Sequence-number error: abort reception.
    Error,
}

/// Reassembles FF + CFs.
pub struct Reassembler {
    buf: Vec<u8>,
    total: usize,
    next_sn: u8,
    since_fc: u8,
}

impl Reassembler {
    pub fn new(total: usize, first: &[u8]) -> Self {
        Self { buf: first.to_vec(), total, next_sn: 1, since_fc: 0 }
    }
    pub fn on_cf(&mut self, sn: u8, data: &[u8], bs: u8) -> CfResult {
        if sn != self.next_sn {
            return CfResult::Error;
        }
        self.next_sn = (self.next_sn + 1) & 0x0F;
        let remaining = self.total.saturating_sub(self.buf.len());
        self.buf.extend_from_slice(&data[..data.len().min(remaining)]);
        if self.buf.len() >= self.total {
            return CfResult::Done(std::mem::take(&mut self.buf));
        }
        self.since_fc += 1;
        if bs != 0 && self.since_fc >= bs {
            self.since_fc = 0;
            CfResult::NeedFc
        } else {
            CfResult::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_multiframe() {
        let payload: Vec<u8> = (0..100u8).collect();
        let mut s = Segmenter::new(&payload).unwrap();
        let ff = s.first(None);
        let Some(Pci::First { total, data }) = parse(&ff) else { panic!() };
        let mut r = Reassembler::new(total, data);
        let mut out = None;
        while let Some(cf) = s.next_cf(Some(0)) {
            let Some(Pci::Consecutive { sn, data }) = parse(&cf) else { panic!() };
            if let CfResult::Done(p) = r.on_cf(sn, data, 0) {
                out = Some(p);
            }
        }
        assert_eq!(out.unwrap(), payload);
    }
    #[test]
    fn single_frame() {
        let mut s = Segmenter::new(&[0x22, 0xF1, 0x90]).unwrap();
        assert_eq!(s.first(Some(0)), vec![3, 0x22, 0xF1, 0x90, 0, 0, 0, 0]);
    }
}
