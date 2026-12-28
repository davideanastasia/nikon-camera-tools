//! Read-only service probe: enters service mode, performs one memory read
//! (`FE34` absolute or `FE31` base-relative), exits service mode.
//! Usage: readprobe --op fe34|fe31 --addr 0xADDR --len N

use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_READ_MEM_BLOCK, OP_READ_MEM_DIRECT, Transport,
};

/// Set-dump operation used by FR-generation bodies (research-derived).
const OP_DUMP_SET: u16 = 0xFEB1;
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

    let opcode = match op.as_str() {
        "fe31" => OP_READ_MEM_BLOCK,
        "feb1" => OP_DUMP_SET,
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
