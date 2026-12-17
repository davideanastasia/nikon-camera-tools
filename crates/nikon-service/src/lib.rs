use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_GET_FIRMWARE_VERSION, OP_GET_MODEL, OP_READ_MEM_BLOCK, OP_READ_MEM_DIRECT,
    PtpContainer, PtpError, RESPONSE_OK, Transport,
};
#[cfg(feature = "unsafe-writes")]
use nikon_ptp_core::{OP_WRITE_MEM_BLOCK, OP_WRITE_MEM_DIRECT};

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Ptp(#[from] PtpError),
    #[error("unexpected response opcode 0x{0:04X}")]
    UnexpectedResponse(u16),
    #[error("camera returned response code 0x{0:04X}")]
    Rejected(u16),
}

pub struct ServiceSession<T: Transport> {
    transport: T,
}

impl<T: Transport> ServiceSession<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn identify(&mut self) -> Result<(String, String), ServiceError> {
        let firmware = self.exchange(OP_GET_FIRMWARE_VERSION, &[], &[])?;
        let model = self.exchange(OP_GET_MODEL, &[], &[])?;
        Ok((decode_text(&firmware.data), decode_text(&model.data)))
    }

    pub fn enter_service(&mut self) -> Result<(), ServiceError> {
        self.exchange(OP_ENTER_SERVICE, &[], &[])?;
        Ok(())
    }

    pub fn read_mem_direct(&mut self, address: u32, length: u32) -> Result<Vec<u8>, ServiceError> {
        let response = self.exchange(OP_READ_MEM_DIRECT, &[address, length], &[])?;
        Ok(response.data)
    }

    pub fn read_mem_block(
        &mut self,
        base: u32,
        offset: u32,
        length: u32,
    ) -> Result<Vec<u8>, ServiceError> {
        let response = self.exchange(OP_READ_MEM_BLOCK, &[base, offset, length], &[])?;
        Ok(response.data)
    }

    #[cfg(feature = "unsafe-writes")]
    pub fn write_mem_direct(&mut self, address: u32, data: &[u8]) -> Result<(), ServiceError> {
        self.exchange(OP_WRITE_MEM_DIRECT, &[address], data)?;
        Ok(())
    }

    #[cfg(feature = "unsafe-writes")]
    pub fn write_mem_block(
        &mut self,
        base: u32,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ServiceError> {
        self.exchange(OP_WRITE_MEM_BLOCK, &[base, offset], data)?;
        Ok(())
    }

    fn exchange(
        &mut self,
        opcode: u16,
        parameters: &[u32],
        data: &[u8],
    ) -> Result<PtpContainer, ServiceError> {
        let response = self.transport.send(opcode, parameters, data)?;
        if response.header.opcode != RESPONSE_OK {
            return Err(ServiceError::Rejected(response.header.opcode));
        }
        Ok(response)
    }
}

fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeTransport {
        responses: RefCell<Vec<PtpContainer>>,
    }

    impl Transport for FakeTransport {
        fn send(
            &mut self,
            _opcode: u16,
            _parameters: &[u32],
            _data: &[u8],
        ) -> Result<PtpContainer, PtpError> {
            Ok(self.responses.borrow_mut().remove(0))
        }
    }

    #[test]
    fn identify_decodes_text_responses() {
        let responses = vec![
            PtpContainer::new(0x0003, RESPONSE_OK, 1, [0, 0, 0, 0, 0]).with_data(b"1.00\0"),
            PtpContainer::new(0x0003, RESPONSE_OK, 2, [0, 0, 0, 0, 0]).with_data(b"BODY\0"),
        ];
        let transport = FakeTransport {
            responses: RefCell::new(responses),
        };
        let mut session = ServiceSession::new(transport);
        let (firmware, model) = session.identify().unwrap();
        assert_eq!(firmware, "1.00");
        assert_eq!(model, "BODY");
    }
}
