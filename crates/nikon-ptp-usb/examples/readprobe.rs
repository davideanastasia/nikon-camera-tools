// SPDX-License-Identifier: MIT OR Apache-2.0

//! Read-only service probe: enters service mode, performs one memory read
//! (`FE34` absolute or `FE31` base-relative), exits service mode.
//! Usage: readprobe --op fe34|fe31 --addr 0xADDR --len N

use nikon_ptp_core::{
    OP_EEPROM_QUEUE, OP_EEPROM_RESULT, OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_READ_MEM_BLOCK,
    OP_READ_MEM_DIRECT, Transport,
};
use nikon_ptp_usb::{PtpSession, list_devices};

/// Set-dump operation used by FR-generation bodies (research-derived).
const OP_DUMP_SET: u16 = 0xFEB1;

fn parse_u32(text: &str) -> u32 {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).expect("bad hex number")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Wrap `bytes` in the 12-byte H8S packet header when `packet_header` is
/// set: total length (BE u32), `0x0200` (BE u16), then 6 zero bytes.
fn frame(bytes: &[u8], packet_header: bool) -> Vec<u8> {
    if !packet_header {
        return bytes.to_vec();
    }
    let mut framed = (bytes.len() as u32 + 12).to_be_bytes().to_vec();
    framed.extend_from_slice(&0x0200u16.to_be_bytes());
    framed.extend_from_slice(&[0u8; 6]);
    framed.extend_from_slice(bytes);
    framed
}

/// Queue `packet` on the `FDB2` command channel and print the response.
fn queue(session: &mut PtpSession, label: &str, packet: &[u8]) {
    match session.send(OP_EEPROM_QUEUE, &[0, packet.len() as u32, 0], packet) {
        Ok(response) => println!("{label}: {}", response.response_code()),
        Err(error) => println!("{label}: ERROR {error}"),
    }
}

/// Read `len` bytes from the `FEB2` result buffer and print them. The error
/// line uses `error_label`, kept shorter than the success label to match
/// the probe's established output.
fn result(session: &mut PtpSession, label: &str, error_label: &str, len: u32) {
    match session.send(OP_EEPROM_RESULT, &[0, len, 0], &[]) {
        Ok(response) => println!(
            "{label}: {} data={}",
            response.response_code(),
            hex(&response.data)
        ),
        Err(error) => println!("{error_label}: ERROR {error}"),
    }
}

/// Exit service mode and close the session.
fn exit(session: &mut PtpSession) -> Result<(), Box<dyn std::error::Error>> {
    let response = session.send(OP_EXIT_SERVICE, &[0, 0, 0], &[])?;
    println!("EXIT_SERVICE: {}", response.response_code());
    let _ = session.close();
    Ok(())
}

/// Generic memory-read family probe (subcode 0xF046 = shutter total
/// record on newer bodies; documented in NijiN wire facts).
fn probe_shutter94(session: &mut PtpSession) {
    match session.send(0x94FF, &[0xF046, 8, 4, 0, 0], &[]) {
        Ok(response) => {
            println!(
                "SHUTTER94: response={} data_len={} data_hex={}",
                response.response_code(),
                response.data.len(),
                hex(&response.data)
            );
            if response.data.len() >= 12 {
                let value = u32::from_le_bytes(response.data[8..12].try_into().unwrap());
                println!("u32le@8 = {value}");
            }
        }
        Err(error) => println!("SHUTTER94 ERROR {error}"),
    }
}

/// Suspend the sub-controller, queue one EEPROM read, read the result
/// buffer, then resume the sub-controller so the body keeps its power
/// button responsive.
fn probe_eeprom(session: &mut PtpSession, addr: u32, len: u32, packet_header: bool) {
    // Suspend prelude: queue [0x53, 0x53], read the 1-byte result.
    queue(session, "FDB2 suspend queue", &[0x53, 0x53]);
    result(session, "FEB2 suspend result", "FEB2 suspend", 1);
    // EEPROM-read command bytes [0x41, 0x55, addr_hi, addr_lo, len] as the
    // FDB2 data phase, optionally wrapped in the H8S packet header
    // (older-generation dialect with --packet-header).
    let command = [0x41, 0x55, (addr >> 8) as u8, addr as u8, len as u8];
    queue(session, "FDB2 queue", &frame(&command, packet_header));
    match session.send(OP_EEPROM_RESULT, &[0, len, 0], &[]) {
        Ok(response) => {
            println!(
                "EEPROMREAD addr=0x{addr:04X} len={len}: response={} data_len={}",
                response.response_code(),
                response.data.len()
            );
            println!("data_hex={}", hex(&response.data));
        }
        Err(error) => println!("EEPROMREAD ERROR {error}"),
    }
    // Resume: queue [0x51, 0x51] (same framing), read the 1-byte result.
    queue(
        session,
        "FDB2 resume queue",
        &frame(&[0x51, 0x51], packet_header),
    );
    result(session, "FEB2 resume result", "FEB2 resume", 1);
}

fn probe_read(session: &mut PtpSession, op: &str, addr: u32, len: u32) {
    let opcode = match op {
        "fe31" => OP_READ_MEM_BLOCK,
        "feb1" => OP_DUMP_SET,
        "feb2" => OP_EEPROM_RESULT,
        _ => OP_READ_MEM_DIRECT,
    };
    match session.send(opcode, &[addr, len, 0], &[]) {
        Ok(response) => {
            println!(
                "READ {op} addr=0x{addr:08X} len={len}: response={} data_len={}",
                response.response_code(),
                response.data.len()
            );
            println!("data_hex={}", hex(&response.data));
        }
        Err(error) => println!("READ ERROR {error}"),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let get = |flag: &str| -> Option<String> {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].clone())
    };
    let op = get("--op").unwrap_or_else(|| "fe34".to_owned());
    let addr = parse_u32(&get("--addr").expect("--addr required"));
    let len: u32 = get("--len")
        .and_then(|text| text.parse().ok())
        .unwrap_or(16);

    let devices = list_devices()?;
    let device = devices.first().copied().expect("no device found");
    let mut session = PtpSession::open(device)?;
    let enter = session.send(OP_ENTER_SERVICE, &[0, 0, 0], &[])?;
    println!("ENTER_SERVICE: {}", enter.response_code());

    let packet_header = get("--packet-header").is_some();
    match op.as_str() {
        "shutter94" => probe_shutter94(&mut session),
        "eepromread" => probe_eeprom(&mut session, addr, len, packet_header),
        _ => probe_read(&mut session, &op, addr, len),
    }
    exit(&mut session)
}
