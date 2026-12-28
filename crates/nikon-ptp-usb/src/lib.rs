// SPDX-License-Identifier: MIT OR Apache-2.0

use rusb::{Context, Device, DeviceHandle, UsbContext};

use nikon_ptp_core::{
    ContainerStream, OP_CLOSE_SESSION, OP_GET_DEVICE_INFO_MTP, OP_OPEN_SESSION, PtpContainer,
    PtpError, ResponseAssembler, Transport, VENDOR_ID_NIKON,
};

const INTERFACE: u8 = 0;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const READ_CHUNK: usize = 64 * 1024;
const MAX_TRANSACTION_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub vendor_id: u16,
    pub product_id: u16,
    pub bus: u8,
    pub address: u8,
}

pub fn list_devices() -> Result<Vec<DeviceDescriptor>, PtpError> {
    let context = Context::new().map_err(transport_error)?;
    let mut devices = Vec::new();
    for device in context.devices().map_err(transport_error)?.iter() {
        let descriptor = device.device_descriptor().map_err(transport_error)?;
        if descriptor.vendor_id() == VENDOR_ID_NIKON {
            devices.push(DeviceDescriptor {
                vendor_id: descriptor.vendor_id(),
                product_id: descriptor.product_id(),
                bus: device.bus_number(),
                address: device.address(),
            });
        }
    }
    Ok(devices)
}

pub struct PtpSession {
    handle: DeviceHandle<Context>,
    transaction_id: u32,
    bulk_in: u8,
    bulk_out: u8,
}

/// Discover bulk IN/OUT endpoint addresses from the device descriptors.
/// Endpoint addresses vary per model, so they must never be hardcoded.
fn find_bulk_endpoints(device: &Device<Context>) -> Result<(u8, u8), PtpError> {
    let descriptor = device.device_descriptor().map_err(transport_error)?;
    let mut bulk_in = None;
    let mut bulk_out = None;
    for index in 0..descriptor.num_configurations() {
        let config = device.config_descriptor(index).map_err(transport_error)?;
        for interface in config.interfaces() {
            for alt in interface.descriptors() {
                for endpoint in alt.endpoint_descriptors() {
                    if endpoint.transfer_type() != rusb::TransferType::Bulk {
                        continue;
                    }
                    let address = endpoint.address();
                    if address & 0x80 != 0 {
                        bulk_in.get_or_insert(address);
                    } else {
                        bulk_out.get_or_insert(address);
                    }
                }
            }
        }
        if bulk_in.is_some() && bulk_out.is_some() {
            break;
        }
    }
    match (bulk_in, bulk_out) {
        (Some(bulk_in), Some(bulk_out)) => Ok((bulk_in, bulk_out)),
        _ => Err(PtpError::Transport(
            "no bulk IN/OUT endpoints found in device descriptors".to_owned(),
        )),
    }
}

impl PtpSession {
    pub fn open(descriptor: DeviceDescriptor) -> Result<Self, PtpError> {
        let context = Context::new().map_err(transport_error)?;
        let device: Device<Context> = context
            .devices()
            .map_err(transport_error)?
            .iter()
            .find(|candidate| {
                candidate.bus_number() == descriptor.bus
                    && candidate.address() == descriptor.address
            })
            .ok_or_else(|| PtpError::Transport("device no longer present".to_owned()))?;
        let (bulk_in, bulk_out) = find_bulk_endpoints(&device)?;
        let handle = device.open().map_err(transport_error)?;
        // Required on some hosts (notably macOS) before transfers work.
        handle
            .set_active_configuration(1)
            .map_err(transport_error)?;
        if let Ok(active) = handle.kernel_driver_active(INTERFACE)
            && active
        {
            handle
                .detach_kernel_driver(INTERFACE)
                .map_err(transport_error)?;
        }
        handle.claim_interface(INTERFACE).map_err(transport_error)?;
        let mut session = Self {
            handle,
            transaction_id: 0,
            bulk_in,
            bulk_out,
        };
        // This firmware family only accepts OpenSession after a
        // GetDeviceInfo exchange; sending OpenSession first is rejected
        // (0x2005) and leaves no session open. The session-open response
        // code is intentionally not fatal here: some bodies tolerate
        // session-less operation and must keep working.
        let _ = session.send(OP_GET_DEVICE_INFO_MTP, &[], &[]);
        let _ = session.send(OP_OPEN_SESSION, &[1], &[]);
        Ok(session)
    }

    pub fn close(&mut self) -> Result<(), PtpError> {
        self.send(OP_CLOSE_SESSION, &[], &[])?;
        self.handle
            .release_interface(INTERFACE)
            .map_err(transport_error)
    }

    fn next_transaction_id(&mut self) -> u32 {
        self.transaction_id = self.transaction_id.wrapping_add(1);
        self.transaction_id
    }
}

impl Transport for PtpSession {
    fn send(
        &mut self,
        opcode: u16,
        parameters: &[u32],
        data: &[u8],
    ) -> Result<PtpContainer, PtpError> {
        match self.transact(opcode, parameters, data) {
            Ok(response) => Ok(response),
            Err(error) => {
                // Cameras stall the bulk pipe on unexpected requests;
                // clear the halt and retry the transaction once.
                let _ = self.handle.clear_halt(self.bulk_in);
                let _ = self.handle.clear_halt(self.bulk_out);
                self.transact(opcode, parameters, data).map_err(|_| error)
            }
        }
    }
}

impl PtpSession {
    fn transact(
        &mut self,
        opcode: u16,
        parameters: &[u32],
        data: &[u8],
    ) -> Result<PtpContainer, PtpError> {
        let transaction_id = self.next_transaction_id();
        let request = PtpContainer::command(opcode, transaction_id, parameters)?;
        self.write_all(&request.encode()?)?;
        if !data.is_empty() {
            // Host-to-camera data phases travel in their own container
            // (kind 2, bare 12-byte header), not appended to the command.
            let mut data_container =
                PtpContainer::with_params(nikon_ptp_core::KIND_DATA, 0, transaction_id, &[])?;
            data_container = data_container.with_data(data);
            self.write_all(&data_container.encode()?)?;
        }

        let mut stream = ContainerStream::new();
        let mut assembler = ResponseAssembler::new(transaction_id);
        let mut received: usize = 0;
        loop {
            while let Some(container) = stream.next_container()? {
                if let Some(response) = assembler.feed(container)? {
                    return Ok(response);
                }
            }
            if received > MAX_TRANSACTION_BYTES {
                return Err(PtpError::Transport(format!(
                    "transaction exceeded {MAX_TRANSACTION_BYTES} bytes without a response"
                )));
            }
            let mut buffer = vec![0u8; READ_CHUNK];
            let read = self
                .handle
                .read_bulk(self.bulk_in, &mut buffer, TIMEOUT)
                .map_err(transport_error)?;
            if read == 0 {
                return Err(PtpError::UnexpectedEof);
            }
            received += read;
            stream.push(&buffer[..read]);
        }
    }
}

impl PtpSession {
    fn write_all(&self, mut data: &[u8]) -> Result<(), PtpError> {
        while !data.is_empty() {
            let written = self
                .handle
                .write_bulk(self.bulk_out, data, TIMEOUT)
                .map_err(transport_error)?;
            if written == 0 {
                return Err(PtpError::UnexpectedEof);
            }
            data = &data[written..];
        }
        Ok(())
    }
}

impl Drop for PtpSession {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(INTERFACE);
    }
}

fn transport_error(error: rusb::Error) -> PtpError {
    PtpError::Transport(error.to_string())
}
