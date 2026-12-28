//! Read-only hardware probe: opens a PTP session on the first connected
//! body and prints raw responses for device-info / identification opcodes.
//! Sends no write operations. `ENTER_SERVICE` is attempted because the
//! identification opcodes may only be available in service mode.

use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_GET_DEVICE_INFO_MTP, OP_GET_FIRMWARE_VERSION, OP_GET_MODEL, Transport,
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
    for (label, opcode) in [
        ("GET_DEVICE_INFO_MTP", OP_GET_DEVICE_INFO_MTP),
        ("GET_FIRMWARE_VERSION", OP_GET_FIRMWARE_VERSION),
        ("GET_MODEL", OP_GET_MODEL),
        ("ENTER_SERVICE", OP_ENTER_SERVICE),
        (
            "GET_FIRMWARE_VERSION_AFTER_SERVICE",
            OP_GET_FIRMWARE_VERSION,
        ),
        ("GET_MODEL_AFTER_SERVICE", OP_GET_MODEL),
    ] {
        match session.send(opcode, &[], &[]) {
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
