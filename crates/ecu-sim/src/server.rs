//! Loopback TCP server the GUI runs so J2534 shim DLLs loaded by an
//! external diagnostic tool can reach the live simulation.
use crate::bus::Bus;
use shared::ipc::{Request, Response};
use shared::{Dir, LogKind, SimShared};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

pub fn serve(addr: &str, shared: Arc<SimShared>, bus: Arc<Mutex<Bus>>) -> std::io::Result<JoinHandle<()>> {
    let listener = TcpListener::bind(addr)?;
    shared.log(LogKind::Info, Dir::None, format!("IPC server listening on {addr}"));
    Ok(thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let (s, b) = (shared.clone(), bus.clone());
            thread::spawn(move || client(conn, s, b));
        }
    }))
}

fn client(conn: TcpStream, shared: Arc<SimShared>, bus: Arc<Mutex<Bus>>) {
    let _ = conn.set_nodelay(true);
    let Ok(mut w) = conn.try_clone() else { return };
    for line in BufReader::new(conn).lines().map_while(Result::ok) {
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(Request::Exchange { frames, .. }) => {
                let mut b = bus.lock().unwrap();
                Response::Frames { frames: frames.iter().flat_map(|f| b.process_frame(f)).collect() }
            }
            Ok(Request::VBatt) => Response::VBatt { mv: shared.cfg.lock().unwrap().vbatt_mv },
            Ok(Request::Log { api, text }) => {
                let kind = if api == "05.00" { LogKind::Api05 } else { LogKind::Api04 };
                shared.log(kind, Dir::None, text);
                Response::Ok
            }
            Ok(Request::Channels { api, count }) => {
                shared.set_channels(&api, count);
                Response::Ok
            }
            Err(e) => Response::Err { msg: e.to_string() },
        };
        let mut s = serde_json::to_string(&resp).unwrap_or_default();
        s.push('\n');
        if w.write_all(s.as_bytes()).is_err() {
            break;
        }
    }
}
