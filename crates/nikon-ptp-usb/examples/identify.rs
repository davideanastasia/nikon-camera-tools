// SPDX-License-Identifier: MIT OR Apache-2.0

//! Read-only hardware probe: opens a PTP session on the first connected
//! body, enters and exits service mode, and prints raw identification
//! responses. Sends no memory reads or writes.

use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_GET_DEVICE_INFO_MTP, OP_GET_FIRMWARE_VERSION,
    OP_GET_MODEL, Transport,
};
use nikon_ptp_usb::{PtpSession, list_devices};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let devices = list_devices()?;
    println!("devices: {devices:?}");
    let Some(device) = devices.first().copied() else {
        println!("no device found");
        return Ok(());
    };

    let mut session = PtpSession::open(device)?;
    for (label, opcode, params) in [
        ("GET_DEVICE_INFO_MTP", OP_GET_DEVICE_INFO_MTP, &[][..]),
        ("ENTER_SERVICE", OP_ENTER_SERVICE, &[0u32, 0, 0][..]),
        (
            "GET_FIRMWARE_VERSION",
            OP_GET_FIRMWARE_VERSION,
            &[0u32, 0x80, 0][..],
        ),
        ("GET_MODEL", OP_GET_MODEL, &[0u32, 0x80, 0][..]),
        ("EXIT_SERVICE", OP_EXIT_SERVICE, &[0u32, 0, 0][..]),
    ] {
        match session.send(opcode, params, &[]) {
            Ok(response) => {
                println!(
                    "{label}: response={} data_len={} data_hex={} data_text={:?}",
                    response.response_code(),
                    response.data.len(),
                    hex(&response.data),
                    String::from_utf8_lossy(&response.data),
                );
            }
            Err(error) => println!("{label}: ERROR {error}"),
        }
    }
    session.close()?;
    Ok(())
}
