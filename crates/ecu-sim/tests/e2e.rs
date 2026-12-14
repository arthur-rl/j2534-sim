//! End-to-end: J2534 Manager -> ISO-TP -> virtual ECU -> UDS.
use ecu_sim::EmbeddedBackend;
use j2534_core::consts::*;
use j2534_core::{ApiVersion, BusBackend, Manager, Message};
use shared::SimConfig;

fn factory() -> Box<dyn BusBackend> {
    Box::new(EmbeddedBackend::new(SimConfig::default()))
}

fn m(proto: u32, data: Vec<u8>, flags: u32) -> Message {
    Message { protocol: proto, data, tx_flags: flags, ..Default::default() }
}
fn id(v: u32) -> Vec<u8> {
    v.to_be_bytes().to_vec()
}

fn setup(api: ApiVersion) -> (Manager, u32) {
    let mut mgr = Manager::new(api, factory);
    let dev = mgr.open(None).unwrap();
    let ch = mgr.connect(dev, ISO15765, 0, 500_000).unwrap();
    let mask = m(ISO15765, id(0xFFFF_FFFF), 0);
    let pat = m(ISO15765, id(0x7E8), 0);
    let flow = m(ISO15765, id(0x7E0), 0);
    mgr.start_filter(ch, FLOW_CONTROL_FILTER, &mask, &pat, Some(&flow)).unwrap();
    (mgr, ch)
}

fn req(mgr: &mut Manager, ch: u32, uds: &[u8]) -> Vec<u8> {
    let mut d = id(0x7E0);
    d.extend_from_slice(uds);
    mgr.write(ch, &[m(ISO15765, d, ISO15765_FRAME_PAD)]).unwrap();
    let msgs = mgr.poll_read(ch, 16).unwrap();
    // first = TX indication, last = the actual response
    assert!(msgs[0].rx_status & TX_INDICATION != 0);
    let resp = msgs.iter().rev().find(|x| x.data.len() > 4 && x.rx_status & START_OF_MESSAGE == 0).expect("response");
    assert_eq!(&resp.data[..4], &id(0x7E8)[..]);
    resp.data[4..].to_vec()
}

#[test]
fn read_vin_multiframe_both_apis() {
    for api in [ApiVersion::V0404, ApiVersion::V0500] {
        let (mut mgr, ch) = setup(api);
        let r = req(&mut mgr, ch, &[0x22, 0xF1, 0x90]);
        assert_eq!(&r[..3], &[0x62, 0xF1, 0x90]);
        assert_eq!(&r[3..], b"SIMJ2534TEST00001");
    }
}

#[test]
fn dtc_read_and_clear() {
    let (mut mgr, ch) = setup(ApiVersion::V0404);
    let r = req(&mut mgr, ch, &[0x19, 0x02, 0x08]);
    assert_eq!(&r[..3], &[0x59, 0x02, 0xFF]);
    assert_eq!(r.len(), 3 + 2 * 4); // P0301 + U0100 confirmed
    assert_eq!(req(&mut mgr, ch, &[0x14, 0xFF, 0xFF, 0xFF]), vec![0x54]);
    assert_eq!(req(&mut mgr, ch, &[0x19, 0x02, 0x08]), vec![0x59, 0x02, 0xFF]);
}

#[test]
fn multiframe_request_write_did_and_session() {
    let (mut mgr, ch) = setup(ApiVersion::V0500);
    assert_eq!(req(&mut mgr, ch, &[0x2E, 0x02, 0x00, 0x30]), vec![0x7F, 0x2E, 0x7F]);
    assert_eq!(&req(&mut mgr, ch, &[0x10, 0x03])[..2], &[0x50, 0x03]);
    assert_eq!(req(&mut mgr, ch, &[0x2E, 0x02, 0x00, 0x30]), vec![0x6E, 0x02, 0x00]);
    assert_eq!(req(&mut mgr, ch, &[0x22, 0x02, 0x00]), vec![0x62, 0x02, 0x00, 0x30]);
    // 20-byte write request exercises tester-side segmentation + ECU reassembly (-> NRC 0x31 unknown DID)
    let mut big = vec![0x2E, 0x99, 0x99];
    big.extend(std::iter::repeat(0u8).take(20));
    assert_eq!(req(&mut mgr, ch, &big), vec![0x7F, 0x2E, 0x31]);
}

#[test]
fn raw_can_needs_filter() {
    let mut mgr = Manager::new(ApiVersion::V0404, factory);
    let dev = mgr.open(None).unwrap();
    let ch = mgr.connect(dev, CAN, 0, 500_000).unwrap();
    let mut d = id(0x7E0);
    d.extend_from_slice(&[0x02, 0x3E, 0x00]);
    mgr.write(ch, &[m(CAN, d.clone(), 0)]).unwrap();
    assert!(mgr.poll_read(ch, 4).unwrap().is_empty()); // no filter -> nothing received
    let pass = m(CAN, id(0), 0);
    mgr.start_filter(ch, PASS_FILTER, &pass.clone(), &pass, None).unwrap();
    mgr.write(ch, &[m(CAN, d, 0)]).unwrap();
    let rx = mgr.poll_read(ch, 4).unwrap();
    assert_eq!(&rx[0].data[..8], &[0, 0, 7, 0xE8, 0x02, 0x7E, 0x00, 0xAA]);
}

#[test]
fn error_codes() {
    let mut mgr = Manager::new(ApiVersion::V0404, factory);
    let dev = mgr.open(None).unwrap();
    assert_eq!(mgr.connect(dev, ISO9141, 0, 10400), Err(ERR_INVALID_PROTOCOL_ID));
    let ch = mgr.connect(dev, ISO15765, 0, 500_000).unwrap();
    let mut d = id(0x7E0);
    d.push(0x3E);
    assert_eq!(mgr.write(ch, &[m(ISO15765, d, 0)]), Err(ERR_NO_FLOW_CONTROL));
    assert_eq!(mgr.stop_filter(ch, 999), Err(ERR_INVALID_FILTER_ID));
    assert_eq!(mgr.vbatt(dev), Ok(12_600));
}

#[test]
fn logical_channel_05() {
    let mut mgr = Manager::new(ApiVersion::V0500, factory);
    let dev = mgr.open(Some("J2534 Simulator")).unwrap();
    let phys = mgr.connect(dev, CAN, 0, 500_000).unwrap();
    let mut desc = id(0x7E0);
    desc.extend(id(0x7E8));
    let lch = mgr.logical_connect(phys, ISO15765, 0, &desc).unwrap();
    assert_eq!(mgr.scan_devices(), 1);
    assert_eq!(mgr.next_device(), Ok("J2534 Simulator"));
    assert_eq!(mgr.next_device(), Err(ERR_BUFFER_EMPTY));
    let mut d = id(0x7E0);
    d.extend_from_slice(&[0x22, 0xF1, 0x87]);
    mgr.write(lch, &[m(ISO15765, d, 0)]).unwrap();
    let msgs = mgr.poll_read(lch, 8).unwrap();
    assert!(msgs.iter().any(|x| x.data.ends_with(b"PCM-1234-AB")));
    mgr.disconnect(phys).unwrap(); // logical child goes with it
    assert_eq!(mgr.poll_read(lch, 1), Err(ERR_INVALID_CHANNEL_ID));
}
