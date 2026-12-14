//! Shim -> TCP -> running "GUI host" -> shared config edits are visible live.
use ecu_sim::{server, Bus};
use j2534_core::consts::*;
use j2534_core::{ApiVersion, BusBackend, Manager, Message};
use shared::{SimConfig, SimShared};
use std::sync::{Arc, Mutex};

fn remote() -> Box<dyn BusBackend> {
    Box::new(j2534_core::RemoteBackend::connect("127.0.0.1:25341").expect("connect"))
}

#[test]
fn live_edit_visible_over_ipc() {
    let shared = SimShared::new(SimConfig::default());
    let bus = Arc::new(Mutex::new(Bus::new(shared.clone())));
    server::serve("127.0.0.1:25341", shared.clone(), bus).unwrap();

    let mut m = Manager::new(ApiVersion::V0500, remote);
    let dev = m.open(None).unwrap();
    assert_eq!(m.backend_name(), "remote (GUI simulator)");
    let ch = m.connect(dev, ISO15765, 0, 500_000).unwrap();
    assert_eq!(shared.channel_count("05.00"), 1);
    let id = |v: u32| v.to_be_bytes().to_vec();
    let msg = |d: Vec<u8>| Message { protocol: ISO15765, data: d, ..Default::default() };
    m.start_filter(ch, FLOW_CONTROL_FILTER, &msg(id(!0)), &msg(id(0x7E8)), Some(&msg(id(0x7E0)))).unwrap();

    let read_temp = |m: &mut Manager| {
        let mut d = id(0x7E0);
        d.extend([0x22, 0xF4, 0x05]);
        m.write(ch, &[msg(d)]).unwrap();
        let v = m.poll_read(ch, 8).unwrap();
        *v.last().unwrap().data.last().unwrap()
    };
    assert_eq!(read_temp(&mut m), 130); // 90 °C + 40
    // UI edits coolant temp to 100 °C -> next request sees it immediately
    shared.cfg.lock().unwrap().ecus[0].dids.iter_mut().find(|d| d.did == 0xF405).unwrap().set_physical(100.0);
    assert_eq!(read_temp(&mut m), 140);
    assert!(shared.log_snapshot().iter().any(|e| e.text.contains("PassThruOpen")));
    m.close(dev).unwrap();
    assert_eq!(shared.channel_count("05.00"), 0);
}
