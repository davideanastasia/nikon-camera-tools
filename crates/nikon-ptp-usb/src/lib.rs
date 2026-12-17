use rusb::{Context, Device, DeviceHandle, UsbContext};

use nikon_ptp_core::{
    CONTAINER_HEADER_SIZE, OP_CLOSE_SESSION, OP_OPEN_SESSION, PtpContainer, PtpError, Transport,
    VENDOR_ID_NIKON,
};

const BULK_OUT: u8 = 0x01;
const BULK_IN: u8 = 0x81;
const INTERFACE: u8 = 0;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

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
        let mut header_parameters = [0u32; 5];
        header_parameters[..parameters.len().min(5)]
            .copy_from_slice(&parameters[..parameters.len().min(5)]);
        let request = PtpContainer::new(
            0x0001,
            opcode,
            self.next_transaction_id(),
            header_parameters,
        )
        .with_data(data);
        self.handle
            .write_bulk(BULK_OUT, &request.encode()?, TIMEOUT)
            .map_err(transport_error)?;

        let mut buffer = vec![0u8; 64 * 1024];
        let read = self
            .handle
            .read_bulk(BULK_IN, &mut buffer, TIMEOUT)
            .map_err(transport_error)?;
        if read < CONTAINER_HEADER_SIZE {
            return Err(PtpError::ShortContainer);
        }
        PtpContainer::decode(&buffer[..read])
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
