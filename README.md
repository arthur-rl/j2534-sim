<div align="center">

# j2534-sim

**A J2534 Pass-Thru device and vehicle ECU simulator, written in Rust.**
**Initial application written by Claude (I may make minor changes and improvements), I cannot take any credit for this at all**>


Load it from a real diagnostic tool, read live data and fault codes from simulated ECUs,
and edit everything on the fly from a GPU-accelerated [GPUI](https://www.gpui.rs) interface.

![Rust](https://img.shields.io/badge/rust-2021-orange?logo=rust)
![J2534](https://img.shields.io/badge/J2534-04.04%20%7C%2005.00-blue)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)
![License](https://img.shields.io/badge/license-MIT-green)
![Status](https://img.shields.io/badge/status-early%20scaffold-yellow)

</div>

---

## What is this?

Diagnostic software talks to vehicles through a **J2534 Pass-Thru** driver (a DLL). `j2534-sim`
is a driver that talks to **no hardware at all**. Instead it connects the tool to a virtual CAN
bus populated with simulated ECUs that answer real UDS requests.

Useful for:

- developing and testing diagnostic tools without a car on the bench
- CI and regression testing of J2534 clients
- learning ISO-TP / UDS by watching decoded traffic
- reproducing "what does my tool do when the ECU returns NRC 0x33?" scenarios on demand

> **Project status:** early scaffold. The simulation engine, both J2534 shims, and their tests
> build and pass. The GPUI front-end is written against `gpui 0.2`
> so expect small API fixes on the first build. See [Status](#status).

## Features

- **Two J2534 API versions** from one shared core: `04.04` (inline message buffers) and `05.00`
  (pointer buffers, device scan, logical channels, `PassThruSelect`)
- **CAN** (11/29-bit) and **ISO 15765** channels with PASS / BLOCK / FLOW_CONTROL filters
- **Full ISO-TP**: segmentation, reassembly, flow control, padding, TX indications
- **UDS ECUs**: `0x10 0x11 0x14 0x19 0x22 0x27 0x2E 0x3E 0x85`, proper negative response codes,
  S3 session timeout, functional addressing
- **Live editing**: change DIDs, inject / clear DTCs, set battery voltage; the *next* request sees it
- **Animated values**: sine / ramp / random simulation per DID
- **Traffic log** tagged by API version, with CAN, ISO-TP and decoded UDS lines
- **One-click driver registration** (Windows registry, 64-bit and WOW6432Node views)
- **Works headless**: if the GUI isn't running, the shim falls back to an embedded ECU
- **Safe by design**: no real vehicle communication; programming voltage and programming session are simulated no-ops

## Architecture

```
crates/
├── shared/        models (ECU profile, DID, DTC, timing), traffic log, IPC messages
├── j2534-core/    constants, 04.04/05.00 message layouts, ISO-TP codec,
│                  Manager (devices, channels, filters, periodic), backend trait
├── ecu-sim/       UDS services, ISO-TP ECU side, virtual bus, TCP bridge, embedded backend
├── j2534-0404/    cdylib: API 04.04 C ABI  (thin wrapper)
├── j2534-0500/    cdylib: API 05.00 C ABI  (thin wrapper)
└── app/           GPUI application + driver registration
```

```
 Diagnostic tool
       │  loads
       ▼
 j2534_0404.dll / j2534_0500.dll ──▶ Manager (channels, filters, ISO-TP tester side)
                                          │  CAN frames
                  ┌───────────────────────┴──────────────────────┐
                  ▼                                              ▼
      TCP 127.0.0.1:2534 → GUI app                   Embedded headless engine
      (live-editable ECUs, traffic log)              (used when no GUI is running)
```

The shims only marshal C structs; all behaviour lives in `j2534-core` and `ecu-sim`, so the
engine is reusable outside the UI.

## Getting started

### Requirements

- Rust 1.85+ for the GPUI app (the engine and shims build on older stable toolchains)
- Windows is the primary target, since most J2534 tools are Windows-only. Linux works for the UI and engine.

### Build

```bash
# Engine, core and both shims (default workspace members)
cargo build --release

# Run the tests (ISO-TP, UDS, TCP bridge, C-ABI round trips for both APIs)
cargo test

# GPUI application
cargo build --release -p app
```

### 32-bit builds

Most OEM tools are 32-bit processes and can only load a 32-bit DLL. Build the shims for both targets:

```bash
rustup target add i686-pc-windows-msvc x86_64-pc-windows-msvc

cargo build --release -p j2534-0404 -p j2534-0500 --target i686-pc-windows-msvc
cargo build --release -p j2534-0404 -p j2534-0500 --target x86_64-pc-windows-msvc
cargo build --release -p app --target x86_64-pc-windows-msvc
```

Arrange the release folder like this, which is where the registration code looks:

```
j2534-sim.exe
x64/j2534_0404.dll    x64/j2534_0500.dll
x86/j2534_0404.dll    x86/j2534_0500.dll
```

> The i686 export-name handling (`build.rs` emits a `.def` file or `--kill-at`) is untested.
> Check the result with `dumpbin /exports j2534_0404.dll`.

## Usage

1. **Start `j2534-sim`.** It listens on `127.0.0.1:2534`.
2. **Register the driver** under *Settings → Register* for API 04.04, 05.00, or both.
   On Windows, run the app as Administrator once.
3. **Open your diagnostic tool** and choose **J2534 Simulator**.
4. Watch calls appear in **Traffic / Log**, tagged `04.04` or `05.00`.
5. **Edit Live Data or Fault Codes** at any time. The next diagnostic request sees the change.

### Windows registry layout

```
HKLM\SOFTWARE\PassThruSupport.04.04\J2534 Simulator
HKLM\SOFTWARE\PassThruSupport.05.00\J2534 Simulator
    Name, Vendor, FunctionLibrary, ConfigApplication, CAN=1, ISO15765=1
```

Written to both the 64-bit view and `WOW6432Node`. A 32-bit tool only sees the latter, so the
`x86/` DLL must exist at registration time. On Linux, a JSON manifest is written to
`~/.config/j2534-sim/` since there is no standard discovery mechanism.

### Environment variables

| Variable | Purpose | Default |
|---|---|---|
| `J2534_SIM_ADDR` | Address the shim uses to reach the GUI | `127.0.0.1:2534` |

## Default ECU profile

A generic powertrain ECU that works out of the box with both API versions.

| | |
|---|---|
| Addressing | request `0x7E0`, response `0x7E8`, functional `0x7DF` |
| Identification | VIN (`F190`), serial (`F18C`), part number (`F187`), SW/HW versions, calibration ID |
| Live DIDs | `F40C` RPM, `F40D` speed, `F405` coolant, `F40F` intake temp, `F411` throttle, `F442` voltage |
| DTCs | `P0301` (confirmed, with freeze frame), `P0420` (pending), `U0100` (confirmed) |
| Writable DID | `0200` (requires extended session) |
| Secured DID | `0300` (security access; key = seed XOR `0xA5A55A5A`) |

## API 04.04 vs 05.00

| | 04.04 | 05.00 |
|---|---|---|
| Message struct | inline `Data[4128]` | pointer `DataBuffer` + size + `MsgHandle` |
| Send | `PassThruWriteMsgs` | `PassThruQueueMsgs` (`WriteMsgs` also exported) |
| Discovery | registry only | `PassThruScanForDevices` / `PassThruGetNextDevice` |
| Logical channels | none | `PassThruLogicalConnect` / `Disconnect` |
| Waiting | none | `PassThruSelect` |
| Reported version | `04.04` | `05.00` |

> **Verify the 05.00 details.** The SAE J2534-1 2019 specification is paywalled. The 05.00 struct
> field order, `SDEVICE` status values, and the `PassThruLogicalConnect` descriptor layout were
> written from memory of the public headers. Check them against your licensed copy or a known-good
> 05.00 client. The logical-channel descriptor is currently read as two big-endian `u32`
> values (tester TX ID, ECU response ID).

## Status

**Working and tested (19 tests):** CAN and ISO 15765 channels, filters, ISO-TP in both directions,
periodic messages, GET/SET_CONFIG, READ_VBATT, the UDS service set above, 05.00 discovery and logical
channels, and live edits flowing through the TCP bridge.

**Not yet implemented:**

- DoIP (ISO 13400), KWP2000 / K-line, J1850, ISO 9141 (`connect` returns `ERR_INVALID_PROTOCOL_ID`;
  `FAST_INIT` / `FIVE_BAUD_INIT` return `ERR_NOT_SUPPORTED`)
- 05.00 `RESOURCE_STRUCT` queries (struct declared only)
- Real timing: STmin pacing and P2 delays are advertised but not enforced
- Linux SocketCAN backend
- GUI gaps: no free-text inputs yet (values use −/+ steppers, DTCs come from presets), no freeze-frame
  editor, no custom DID creation, no layout persistence (ECU config *is* saved as JSON)
- The `app` crate has not been compiled yet

## Extending

| To add… | Do this |
|---|---|
| A DID | Add a `DidDef` to an ECU profile in `shared::default_powertrain`, or edit `config.json` |
| An ECU | Add an `EcuProfile` with a different `req_id` / `resp_id`; the bus picks it up |
| A UDS service | Write a `svc_xx` function in `ecu-sim/src/uds.rs` and add a match arm in `handle` |
| A protocol (DoIP, K-line) | Build a front-end that calls `uds::handle`; for the J2534 side, extend `Manager::connect` and add tx/rx paths beside `tx_iso` / `pump` |

## Safety

This project never drives real hardware. The programming session (`0x10 02`) is a state flag only,
and `PassThruSetProgrammingVoltage` validates its arguments, logs them, and does nothing else.
The default build has no vehicle communication of any kind.

## Contributing

Issues and PRs are welcome. Before opening a PR, please run:

```bash
cargo fmt && cargo test
```

Corrections to the 05.00 details from anyone with access to the official specification are
especially appreciated.

## Background

This project was built to solve a practical problem while developing diagnostic software:
I needed a way to simulate fault codes and live data without a vehicle on the bench.
Real cars aren't always available, and they can't be told to throw a specific DTC or a
specific sensor value on demand. j2534-sim fills that gap. It presents itself to a
diagnostic tool as a standard J2534 Pass-Thru device, then answers requests from simulated
ECUs whose live data and fault codes can be edited on the fly.

## Credits

Created by arthur-rl, who defined the requirements and tested the application.
The code was written by Claude (Anthropic's AI assistant) from that specification:
the Rust workspace, both J2534 shims, the ISO-TP and UDS simulation engine, and the
GPUI interface.

AI-assisted code deserves the same scrutiny as any other. The 05.00 details in
particular should be checked against the official SAE J2534-1 specification (see
[API 04.04 vs 05.00](#api-0404-vs-0500)).

## License

MIT

## Disclaimer

J2534 is defined by SAE International. This project is an independent simulator and is not affiliated
with or endorsed by SAE, any vehicle manufacturer, or any diagnostic tool vendor.
