//! Where simulated bus traffic actually goes.
use serde_json::Value;
use shared::ipc::{Request, Response};
use shared::CanFrame;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiVersion {
    V0404,
    V0500,
}
impl ApiVersion {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApiVersion::V0404 => "04.04",
            ApiVersion::V0500 => "05.00",
        }
    }
}

/// Synchronous virtual CAN bus: frames in, every frame the ECUs answered out.
pub trait BusBackend: Send {
    fn exchange(&mut self, api: ApiVersion, frames: &[CanFrame]) -> Result<Vec<CanFrame>, String>;
    fn vbatt_mv(&mut self) -> u32;
    fn log(&mut self, _api: ApiVersion, _text: &str) {}
    fn channels(&mut self, _api: ApiVersion, _count: u32) {}
    fn name(&self) -> &'static str;
}

/// Talks to the GUI app over loopback TCP (line-delimited JSON).
pub struct RemoteBackend {
    w: TcpStream,
    r: BufReader<TcpStream>,
}

impl RemoteBackend {
    pub fn connect(addr: &str) -> std::io::Result<Self> {
        let sa = addr
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| std::io::Error::other("bad address"))?;
        let s = TcpStream::connect_timeout(&sa, Duration::from_millis(300))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.set_nodelay(true)?;
        let r = BufReader::new(s.try_clone()?);
        Ok(Self { w: s, r })
    }
    fn call(&mut self, req: &Request) -> Result<Response, String> {
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        self.w.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        let mut buf = String::new();
        let n = self.r.read_line(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("simulator closed connection".into());
        }
        let v: Value = serde_json::from_str(&buf).map_err(|e| e.to_string())?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
}

impl BusBackend for RemoteBackend {
    fn exchange(&mut self, api: ApiVersion, frames: &[CanFrame]) -> Result<Vec<CanFrame>, String> {
        match self.call(&Request::Exchange { api: api.as_str().into(), frames: frames.to_vec() })? {
            Response::Frames { frames } => Ok(frames),
            Response::Err { msg } => Err(msg),
            _ => Err("unexpected reply".into()),
        }
    }
    fn vbatt_mv(&mut self) -> u32 {
        match self.call(&Request::VBatt) {
            Ok(Response::VBatt { mv }) => mv,
            _ => 0,
        }
    }
    fn log(&mut self, api: ApiVersion, text: &str) {
        let _ = self.call(&Request::Log { api: api.as_str().into(), text: text.into() });
    }
    fn channels(&mut self, api: ApiVersion, count: u32) {
        let _ = self.call(&Request::Channels { api: api.as_str().into(), count });
    }
    fn name(&self) -> &'static str {
        "remote (GUI simulator)"
    }
}
