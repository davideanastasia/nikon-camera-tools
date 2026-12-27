use rusb::{Context, Device, DeviceHandle, UsbContext};

use nikon_ptp_core::{
    ContainerStream, OP_CLOSE_SESSION, OP_OPEN_SESSION, PtpContainer, PtpError, ResponseAssembler,
    Transport, VENDOR_ID_NIKON,
};

const BULK_OUT: u8 = 0x01;
const BULK_IN: u8 = 0x81;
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
        let handle = device.open().map_err(transport_error)?;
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
        };
        session.send(OP_OPEN_SESSION, &[1], &[])?;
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
        let transaction_id = self.next_transaction_id();
        let request = PtpContainer::command(opcode, transaction_id, parameters)?.with_data(data);
        let encoded = request.encode()?;
        self.write_all(&encoded)?;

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
                .read_bulk(BULK_IN, &mut buffer, TIMEOUT)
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
                .write_bulk(BULK_OUT, data, TIMEOUT)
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
