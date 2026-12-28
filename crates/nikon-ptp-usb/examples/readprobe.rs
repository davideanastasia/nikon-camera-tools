//! Read-only service probe: enters service mode, performs one memory read
//! (`FE34` absolute or `FE31` base-relative), exits service mode.
//! Usage: readprobe --op fe34|fe31 --addr 0xADDR --len N

use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_READ_MEM_BLOCK, OP_READ_MEM_DIRECT, Transport,
};

/// Set-dump operation used by FR-generation bodies (research-derived).
const OP_DUMP_SET: u16 = 0xFEB1;
/// EEPROM-read operation paired with the FDB2 command channel on some bodies.
const OP_EEPROM_READ: u16 = 0xFEB2;
use nikon_ptp_usb::{PtpSession, list_devices};

fn parse_u32(text: &str) -> u32 {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).expect("bad hex number")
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

    if op == "shutter94" {
        // Generic memory-read family probe (subcode 0xF046 = shutter total
        // record on newer bodies; documented in NijiN wire facts).
        match session.send(0x94FF, &[0xF046, 8, 4, 0, 0], &[]) {
            Ok(response) => {
                println!(
                    "SHUTTER94: response={} data_len={} data_hex={}",
                    response.response_code(),
                    response.data.len(),
                    response
                        .data
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                if response.data.len() >= 12 {
                    let value = u32::from_le_bytes(response.data[8..12].try_into().unwrap());
                    println!("u32le@8 = {value}");
                }
            }
            Err(error) => println!("SHUTTER94 ERROR {error}"),
        }
        let exit = session.send(OP_EXIT_SERVICE, &[0, 0, 0], &[])?;
        println!("EXIT_SERVICE: {}", exit.response_code());
        let _ = session.close();
        return Ok(());
    }

    if op == "eepromread" {
        let packet_header = get("--packet-header").is_some();
        // Optional suspend prelude: queue [0x53, 0x53], read 1-byte result.
        match session.send(0xFDB2, &[0, 2, 0], &[0x53, 0x53]) {
            Ok(resp) => println!("FDB2 suspend queue: {}", resp.response_code()),
            Err(error) => println!("FDB2 suspend queue: ERROR {error}"),
        }
        match session.send(OP_EEPROM_READ, &[0, 1, 0], &[]) {
            Ok(resp) => println!(
                "FEB2 suspend result: {} data={}",
                resp.response_code(),
                resp.data
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            Err(error) => println!("FEB2 suspend: ERROR {error}"),
        }
        // Queue an EEPROM-read command: command bytes [0x41, 0x55, addr_hi,
        // addr_lo, len] as the FDB2 data phase, optionally wrapped in the
        // 12-byte H8S packet header (older-generation dialect with
        // --packet-header), then read the result buffer via FEB2.
        let mut packet = vec![
            0x41,
            0x55,
            ((addr >> 8) & 0xFF) as u8,
            (addr & 0xFF) as u8,
            len as u8,
        ];
        if packet_header {
            let total = packet.len() as u32 + 12;
            let mut framed = Vec::with_capacity(total as usize);
            framed.extend_from_slice(&total.to_be_bytes());
            framed.extend_from_slice(&0x0200u16.to_be_bytes());
            framed.extend_from_slice(&[0u8; 6]);
            framed.append(&mut packet);
            packet = framed;
        }
        match session.send(0xFDB2, &[0, packet.len() as u32, 0], &packet) {
            Ok(resp) => println!("FDB2 queue: {}", resp.response_code()),
            Err(error) => println!("FDB2 queue: ERROR {error}"),
        }
        match session.send(OP_EEPROM_READ, &[0, len, 0], &[]) {
            Ok(response) => {
                println!(
                    "EEPROMREAD addr=0x{addr:04X} len={len}: response={} data_len={}",
                    response.response_code(),
                    response.data.len()
                );
                println!(
                    "data_hex={}",
                    response
                        .data
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
            }
            Err(error) => println!("EEPROMREAD ERROR {error}"),
        }
        // Resume the sub-controller: queue [0x51, 0x51] (same framing), read
        // the 1-byte result, so the body keeps its power button responsive.
        let mut resume = vec![0x51, 0x51];
        if packet_header {
            let total = resume.len() as u32 + 12;
            let mut framed = Vec::with_capacity(total as usize);
            framed.extend_from_slice(&total.to_be_bytes());
            framed.extend_from_slice(&0x0200u16.to_be_bytes());
            framed.extend_from_slice(&[0u8; 6]);
            framed.append(&mut resume);
            resume = framed;
        }
        match session.send(0xFDB2, &[0, resume.len() as u32, 0], &resume) {
            Ok(resp) => println!("FDB2 resume queue: {}", resp.response_code()),
            Err(error) => println!("FDB2 resume queue: ERROR {error}"),
        }
        match session.send(OP_EEPROM_READ, &[0, 1, 0], &[]) {
            Ok(resp) => println!(
                "FEB2 resume result: {} data={}",
                resp.response_code(),
                resp.data
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            Err(error) => println!("FEB2 resume: ERROR {error}"),
        }
        let exit = session.send(OP_EXIT_SERVICE, &[0, 0, 0], &[])?;
        println!("EXIT_SERVICE: {}", exit.response_code());
        let _ = session.close();
        return Ok(());
    }

    let opcode = match op.as_str() {
        "fe31" => OP_READ_MEM_BLOCK,
        "feb1" => OP_DUMP_SET,
        "feb2" => OP_EEPROM_READ,
        _ => OP_READ_MEM_DIRECT,
    };
    match session.send(opcode, &[addr, len, 0], &[]) {
        Ok(response) => {
            println!(
                "READ {op} addr=0x{addr:08X} len={len}: response={} data_len={}",
                response.response_code(),
                response.data.len()
            );
            println!(
                "data_hex={}",
                response
                    .data
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            );
        }
        Err(error) => println!("READ ERROR {error}"),
    }

    let exit = session.send(OP_EXIT_SERVICE, &[0, 0, 0], &[])?;
    println!("EXIT_SERVICE: {}", exit.response_code());
    let _ = session.close();
    Ok(())
}
