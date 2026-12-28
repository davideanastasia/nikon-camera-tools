// SPDX-License-Identifier: MIT OR Apache-2.0

use nikon_ptp_core::{
    OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_GET_FIRMWARE_VERSION, OP_GET_MODEL, OP_READ_MEM_BLOCK,
    OP_READ_MEM_DIRECT, PtpContainer, PtpError, ResponseCode, Transport,
};
#[cfg(feature = "unsafe-writes")]
use nikon_ptp_core::{OP_WRITE_MEM_BLOCK, OP_WRITE_MEM_DIRECT};

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Ptp(#[from] PtpError),
    #[error("camera rejected the request: {0}")]
    Rejected(ResponseCode),
}

pub struct ServiceSession<T: Transport> {
    transport: T,
}

impl<T: Transport> ServiceSession<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn identify(&mut self) -> Result<(String, String), ServiceError> {
        self.enter_service()?;
        // Identification opcodes take a zero page, a capacity and a zero
        // (verified live; wrong parameter counts are rejected).
        let firmware = self.exchange(OP_GET_FIRMWARE_VERSION, &[0, 0x80, 0], &[])?;
        let model = self.exchange(OP_GET_MODEL, &[0, 0x80, 0], &[])?;
        self.exit_service()?;
        Ok((decode_text(&firmware.data), decode_text(&model.data)))
    }

    pub fn enter_service(&mut self) -> Result<(), ServiceError> {
        let response = self.transport.send(OP_ENTER_SERVICE, &[0, 0, 0], &[])?;
        match response.response_code() {
            ResponseCode::Ok | ResponseCode::Vendor(0x201E) => Ok(()),
            code => Err(ServiceError::Rejected(code)),
        }
    }

    pub fn exit_service(&mut self) -> Result<(), ServiceError> {
        let response = self.transport.send(OP_EXIT_SERVICE, &[0, 0, 0], &[])?;
        match response.response_code() {
            ResponseCode::Ok | ResponseCode::Vendor(0x201E) => Ok(()),
            code => Err(ServiceError::Rejected(code)),
        }
    }

    pub fn read_mem_direct(&mut self, address: u32, length: u32) -> Result<Vec<u8>, ServiceError> {
        let response = self.exchange(OP_READ_MEM_DIRECT, &[address, length, 0], &[])?;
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
        let code = response.response_code();
        if !code.is_ok() {
            return Err(ServiceError::Rejected(code));
        }
        Ok(response)
    }
}

fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .trim_end()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nikon_ptp_core::{KIND_RESPONSE, RESPONSE_OK, RESPONSE_OPERATION_NOT_SUPPORTED};
    use std::cell::RefCell;

    #[derive(Debug, PartialEq)]
    struct Request {
        opcode: u16,
        parameters: Vec<u32>,
        data: Vec<u8>,
    }

    struct FakeTransport {
        responses: RefCell<Vec<PtpContainer>>,
        requests: RefCell<Vec<Request>>,
    }

    impl FakeTransport {
        fn new(responses: Vec<PtpContainer>) -> Self {
            Self {
                responses: RefCell::new(responses),
                requests: RefCell::new(Vec::new()),
            }
        }
    }

    impl Transport for FakeTransport {
        fn send(
            &mut self,
            opcode: u16,
            parameters: &[u32],
            data: &[u8],
        ) -> Result<PtpContainer, PtpError> {
            self.requests.borrow_mut().push(Request {
                opcode,
                parameters: parameters.to_vec(),
                data: data.to_vec(),
            });
            Ok(self.responses.borrow_mut().remove(0))
        }
    }

    fn ok(data: &[u8]) -> PtpContainer {
        PtpContainer::new(KIND_RESPONSE, RESPONSE_OK, 1, [0; 5]).with_data(data.to_vec())
    }

    #[test]
    fn identify_decodes_text_responses_and_records_requests() {
        let transport = FakeTransport::new(vec![ok(b""), ok(b"1.00\0"), ok(b"BODY\0"), ok(b"")]);
        let mut session = ServiceSession::new(transport);
        let (firmware, model) = session.identify().unwrap();
        assert_eq!(firmware, "1.00");
        assert_eq!(model, "BODY");
        let requests = session.transport.requests.borrow();
        assert_eq!(
            *requests,
            [
                Request {
                    opcode: OP_ENTER_SERVICE,
                    parameters: vec![0, 0, 0],
                    data: vec![],
                },
                Request {
                    opcode: OP_GET_FIRMWARE_VERSION,
                    parameters: vec![0, 0x80, 0],
                    data: vec![],
                },
                Request {
                    opcode: OP_GET_MODEL,
                    parameters: vec![0, 0x80, 0],
                    data: vec![],
                },
                Request {
                    opcode: OP_EXIT_SERVICE,
                    parameters: vec![0, 0, 0],
                    data: vec![],
                },
            ]
        );
    }

    #[test]
    fn read_mem_direct_passes_address_and_length() {
        let transport = FakeTransport::new(vec![ok(&[0xDE, 0xAD])]);
        let mut session = ServiceSession::new(transport);
        let data = session.read_mem_direct(0x1000, 2).unwrap();
        assert_eq!(data, [0xDE, 0xAD]);
        assert_eq!(
            session.transport.requests.borrow()[0].parameters,
            [0x1000, 2, 0]
        );
    }

    #[test]
    fn non_ok_response_maps_to_typed_rejection() {
        let rejected =
            PtpContainer::new(KIND_RESPONSE, RESPONSE_OPERATION_NOT_SUPPORTED, 1, [0; 5]);
        let transport = FakeTransport::new(vec![rejected]);
        let mut session = ServiceSession::new(transport);
        let error = session.enter_service().unwrap_err();
        assert!(matches!(
            error,
            ServiceError::Rejected(ResponseCode::OperationNotSupported)
        ));
    }

    #[test]
    fn vendor_response_code_is_preserved() {
        let rejected = PtpContainer::new(KIND_RESPONSE, 0xA201, 1, [0; 5]);
        let transport = FakeTransport::new(vec![rejected]);
        let mut session = ServiceSession::new(transport);
        let error = session.enter_service().unwrap_err();
        assert!(matches!(
            error,
            ServiceError::Rejected(ResponseCode::Vendor(0xA201))
        ));
    }
}
