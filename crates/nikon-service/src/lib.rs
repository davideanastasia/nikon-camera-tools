// SPDX-License-Identifier: MIT OR Apache-2.0

use nikon_ptp_core::{
    OP_EEPROM_QUEUE, OP_EEPROM_RESULT, OP_ENTER_SERVICE, OP_EXIT_SERVICE, OP_GET_FIRMWARE_VERSION,
    OP_GET_MODEL, OP_READ_MEM_BLOCK, OP_READ_MEM_DIRECT, PtpContainer, PtpError, ResponseCode,
    Transport,
};
#[cfg(feature = "unsafe-writes")]
use nikon_ptp_core::{OP_WRITE_MEM_BLOCK, OP_WRITE_MEM_DIRECT};

const CHUNK_SIZE: u32 = 0x800;

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Ptp(#[from] PtpError),
    #[error("camera rejected the request: {0}")]
    Rejected(ResponseCode),
    #[error("truncated response: expected {expected} bytes, got {got}")]
    Truncated { expected: usize, got: usize },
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
        self.service_op(OP_ENTER_SERVICE)
    }

    pub fn exit_service(&mut self) -> Result<(), ServiceError> {
        self.service_op(OP_EXIT_SERVICE)
    }

    /// Runs the service-mode entry or exit opcode; both are acknowledged by
    /// `OK` or the vendor code `0x201E`.
    fn service_op(&mut self, opcode: u16) -> Result<(), ServiceError> {
        let response = self.transport.send(opcode, &[0, 0, 0], &[])?;
        match response.response_code() {
            ResponseCode::Ok | ResponseCode::Vendor(0x201E) => Ok(()),
            code => Err(ServiceError::Rejected(code)),
        }
    }

    pub fn read_mem_direct(&mut self, address: u32, length: u32) -> Result<Vec<u8>, ServiceError> {
        let response = self.exchange(OP_READ_MEM_DIRECT, &[address, length, 0], &[])?;
        Ok(response.data)
    }

    /// Read sub-controller EEPROM via the queue/result opcode pair.
    ///
    /// Sequence: suspend packet (`0x53 0x53`) + 1-byte result check, then
    /// per chunk a read command `[0x41, 0x55, addr_hi, addr_lo, len]`
    /// queued via `FDB2` (data phase) and the result read via `FEB2`.
    /// Addresses are 16-bit; chunks are at most 255 bytes.
    ///
    /// `packet_header` controls the H8S framing dialect: `true` wraps the
    /// command bytes in the 12-byte packet header (total length BE u32,
    /// `0x0200` BE u16, then 6 bytes of zeroes) as required by the older
    /// (pre-Expeed-2) generation; `false` queues the bare command bytes.
    ///
    /// **The sub-controller MUST be resumed afterwards** — it handles the
    /// power button/dials/LCD, so a camera left suspended ignores the power
    /// button until battery removal. `resume_sub_controller` is therefore
    /// sent on both success and error paths.
    pub fn read_eeprom(
        &mut self,
        address: u32,
        length: u32,
        packet_header: bool,
    ) -> Result<Vec<u8>, ServiceError> {
        let result = self.read_eeprom_suspended(address, length, packet_header);
        // Always resume, even when the reads failed: a wedged sub-controller
        // is worse than a failed read.
        if let Err(resume_error) = self.resume_sub_controller(packet_header) {
            return match result {
                Ok(_) => Err(resume_error),
                Err(read_error) => Err(read_error),
            };
        }
        result
    }

    fn read_eeprom_suspended(
        &mut self,
        address: u32,
        length: u32,
        packet_header: bool,
    ) -> Result<Vec<u8>, ServiceError> {
        self.exchange(OP_EEPROM_QUEUE, &[0, 2, 0], &[0x53, 0x53])?;
        self.exchange(OP_EEPROM_RESULT, &[0, 1, 0], &[])?;
        let mut data = Vec::with_capacity(length as usize);
        let mut done = 0u32;
        while done < length {
            let chunk = (length - done).min(0xFF);
            let addr = address + done;
            // Read command: [0x41, 0x55, addr_hi, addr_lo, len].
            let command = [0x41, 0x55, (addr >> 8) as u8, addr as u8, chunk as u8];
            let packet = frame_eeprom(&command, packet_header);
            self.exchange(OP_EEPROM_QUEUE, &[0, packet.len() as u32, 0], &packet)?;
            let response = self.exchange(OP_EEPROM_RESULT, &[0, chunk, 0], &[])?;
            data.extend_from_slice(&response.data);
            done += chunk;
        }
        Ok(data)
    }

    /// Wake the sub-controller after a suspend: queue resume packet
    /// `0x51 0x51` via `FDB2` (optionally wrapped in the H8S packet header),
    /// then read the 1-byte result via `FEB2`.
    pub fn resume_sub_controller(&mut self, packet_header: bool) -> Result<(), ServiceError> {
        let packet = frame_eeprom(&[0x51, 0x51], packet_header);
        self.exchange(OP_EEPROM_QUEUE, &[0, packet.len() as u32, 0], &packet)?;
        self.exchange(OP_EEPROM_RESULT, &[0, 1, 0], &[])?;
        Ok(())
    }

    /// Read a big-endian u32 shutter counter from EEPROM at `address`.
    pub fn read_shutter_count(
        &mut self,
        address: u32,
        packet_header: bool,
    ) -> Result<u32, ServiceError> {
        let data = self.read_eeprom(address, 4, packet_header)?;
        if data.len() < 4 {
            return Err(ServiceError::Truncated {
                expected: 4,
                got: data.len(),
            });
        }
        Ok(u32::from_be_bytes(data[..4].try_into().unwrap()))
    }

    /// Read a big-endian u8 counter from EEPROM at `address`.
    pub fn read_eeprom_u8(
        &mut self,
        address: u32,
        packet_header: bool,
    ) -> Result<u8, ServiceError> {
        let data = self.read_eeprom(address, 1, packet_header)?;
        if data.is_empty() {
            return Err(ServiceError::Truncated {
                expected: 1,
                got: 0,
            });
        }
        Ok(data[0])
    }

    /// Read an inclusive EEPROM address range.
    pub fn read_eeprom_range(
        &mut self,
        start: u32,
        end: u32,
        packet_header: bool,
    ) -> Result<Vec<u8>, ServiceError> {
        self.read_eeprom(start, end - start + 1, packet_header)
    }

    /// Read via the block operation: `offset` is relative to the model's
    /// base pointer (callers compute `address - base`). Transfers are
    /// chunked at 0x800 bytes, matching the firmware handler's buffer.
    pub fn read_mem_block(&mut self, offset: u32, length: u32) -> Result<Vec<u8>, ServiceError> {
        let mut data = Vec::with_capacity(length as usize);
        let mut done = 0u32;
        while done < length {
            let chunk = (length - done).min(CHUNK_SIZE);
            let response = self.exchange(OP_READ_MEM_BLOCK, &[offset + done, chunk, 0], &[])?;
            data.extend_from_slice(&response.data);
            done += chunk;
        }
        Ok(data)
    }

    #[cfg(feature = "unsafe-writes")]
    pub fn write_mem_direct(&mut self, address: u32, data: &[u8]) -> Result<(), ServiceError> {
        self.exchange(OP_WRITE_MEM_DIRECT, &[address, data.len() as u32, 0], data)?;
        Ok(())
    }

    #[cfg(feature = "unsafe-writes")]
    pub fn write_mem_block(&mut self, offset: u32, data: &[u8]) -> Result<(), ServiceError> {
        for (done, chunk) in data.chunks(CHUNK_SIZE as usize).enumerate() {
            self.exchange(
                OP_WRITE_MEM_BLOCK,
                &[offset + (done as u32) * CHUNK_SIZE, chunk.len() as u32, 0],
                chunk,
            )?;
        }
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

/// Wraps `bytes` in the 12-byte H8S packet header when `packet_header` is
/// set: total length (header + payload, BE u32), `0x0200` (BE u16), then
/// 6 zero bytes. Required by the older (pre-Expeed-2) generation.
fn frame_eeprom(bytes: &[u8], packet_header: bool) -> Vec<u8> {
    if !packet_header {
        return bytes.to_vec();
    }
    let mut framed = (bytes.len() as u32 + 12).to_be_bytes().to_vec();
    framed.extend_from_slice(&0x0200u16.to_be_bytes());
    framed.extend_from_slice(&[0u8; 6]);
    framed.extend_from_slice(bytes);
    framed
}

#[cfg(test)]
mod tests {
    use super::*;
    use nikon_ptp_core::{KIND_RESPONSE, RESPONSE_OK, RESPONSE_OPERATION_NOT_SUPPORTED};

    #[derive(Debug, PartialEq)]
    struct Request {
        opcode: u16,
        parameters: Vec<u32>,
        data: Vec<u8>,
    }

    /// Replays `responses` in order and records every request.
    struct FakeTransport {
        responses: Vec<PtpContainer>,
        requests: Vec<Request>,
    }

    impl Transport for FakeTransport {
        fn send(
            &mut self,
            opcode: u16,
            parameters: &[u32],
            data: &[u8],
        ) -> Result<PtpContainer, PtpError> {
            self.requests.push(Request {
                opcode,
                parameters: parameters.to_vec(),
                data: data.to_vec(),
            });
            Ok(self.responses.remove(0))
        }
    }

    fn session_with(responses: Vec<PtpContainer>) -> ServiceSession<FakeTransport> {
        ServiceSession::new(FakeTransport {
            responses,
            requests: Vec::new(),
        })
    }

    fn ok(data: &[u8]) -> PtpContainer {
        PtpContainer::new(KIND_RESPONSE, RESPONSE_OK, 1, [0; 5]).with_data(data.to_vec())
    }

    /// A request carrying no data phase.
    fn req(opcode: u16, parameters: &[u32]) -> Request {
        Request {
            opcode,
            parameters: parameters.to_vec(),
            data: Vec::new(),
        }
    }

    /// Responses for one suspended EEPROM read returning `data`, including
    /// the suspend and resume handshakes (queue ack, then `0x61` result).
    fn eeprom_responses(data: &[u8]) -> Vec<PtpContainer> {
        vec![
            ok(&[]),
            ok(&[0x61]),
            ok(&[]),
            ok(data),
            ok(&[]),
            ok(&[0x61]),
        ]
    }

    /// Asserts the resume handshake: a `0x51 0x51` queue packet at
    /// `queue_index` followed by a 1-byte result read at `result_index`.
    fn assert_resumed(requests: &[Request], queue_index: usize, result_index: usize) {
        assert_eq!(requests[queue_index].opcode, OP_EEPROM_QUEUE);
        assert_eq!(requests[queue_index].data, [0x51, 0x51]);
        assert_eq!(requests[result_index].opcode, OP_EEPROM_RESULT);
        assert_eq!(requests[result_index].parameters, [0, 1, 0]);
    }

    #[test]
    fn identify_decodes_text_responses_and_records_requests() {
        let mut session = session_with(vec![ok(b""), ok(b"1.00\0"), ok(b"BODY\0"), ok(b"")]);
        let (firmware, model) = session.identify().unwrap();
        assert_eq!(firmware, "1.00");
        assert_eq!(model, "BODY");
        assert_eq!(
            session.transport.requests,
            [
                req(OP_ENTER_SERVICE, &[0, 0, 0]),
                req(OP_GET_FIRMWARE_VERSION, &[0, 0x80, 0]),
                req(OP_GET_MODEL, &[0, 0x80, 0]),
                req(OP_EXIT_SERVICE, &[0, 0, 0]),
            ]
        );
    }

    #[test]
    fn read_mem_direct_passes_address_and_length() {
        let mut session = session_with(vec![ok(&[0xDE, 0xAD])]);
        let data = session.read_mem_direct(0x1000, 2).unwrap();
        assert_eq!(data, [0xDE, 0xAD]);
        assert_eq!(
            session.transport.requests,
            [req(OP_READ_MEM_DIRECT, &[0x1000, 2, 0])]
        );
    }

    #[test]
    fn read_mem_block_chunks_at_0x800() {
        let first = vec![0xAAu8; 0x800];
        let second = vec![0xBBu8; 0x100];
        let mut session = session_with(vec![ok(&first), ok(&second)]);
        let data = session.read_mem_block(0x40, 0x900).unwrap();
        assert_eq!(data.len(), 0x900);
        assert_eq!(data[0x800], 0xBB);
        assert_eq!(
            session.transport.requests,
            [
                req(OP_READ_MEM_BLOCK, &[0x40, 0x800, 0]),
                req(OP_READ_MEM_BLOCK, &[0x840, 0x100, 0]),
            ]
        );
    }

    #[test]
    fn shutter_count_reads_eeprom_u32be_after_suspend() {
        let mut session = session_with(eeprom_responses(&[0x00, 0x01, 0x02, 0x03]));
        let count = session.read_shutter_count(0x48, false).unwrap();
        assert_eq!(count, 0x0001_0203);
        let requests = &session.transport.requests;
        assert_eq!(requests[0].opcode, OP_EEPROM_QUEUE);
        assert_eq!(requests[0].parameters, [0, 2, 0]);
        assert_eq!(requests[0].data, [0x53, 0x53]);
        assert_eq!(requests[1].opcode, OP_EEPROM_RESULT);
        assert_eq!(requests[2].opcode, OP_EEPROM_QUEUE);
        assert_eq!(requests[2].parameters, [0, 5, 0]);
        assert_eq!(requests[2].data, [0x41, 0x55, 0x00, 0x48, 0x04]);
        assert_eq!(requests[3].opcode, OP_EEPROM_RESULT);
        assert_eq!(requests[3].parameters, [0, 4, 0]);
        assert_eq!(requests[4].parameters, [0, 2, 0]);
        assert_resumed(requests, 4, 5);
    }

    #[test]
    fn packet_header_dialect_wraps_command() {
        let mut session = session_with(eeprom_responses(&[0x00, 0x01, 0x02, 0x03]));
        let count = session.read_shutter_count(0x48, true).unwrap();
        assert_eq!(count, 0x0001_0203);
        let requests = &session.transport.requests;
        assert_eq!(requests[2].parameters, [0, 17, 0]);
        assert_eq!(
            requests[2].data,
            [
                0, 0, 0, 17, 0x02, 0x00, 0, 0, 0, 0, 0, 0, 0x41, 0x55, 0x00, 0x48, 0x04
            ]
        );
        assert_eq!(requests[4].parameters, [0, 14, 0]);
        assert_eq!(
            requests[4].data,
            [0, 0, 0, 14, 0x02, 0x00, 0, 0, 0, 0, 0, 0, 0x51, 0x51]
        );
    }

    #[test]
    fn status_fields_read_in_one_session() {
        let mut responses = Vec::new();
        for data in [
            vec![0x05u8],
            vec![0x11, 0x22, 0x33, 0x44],
            vec![0xaa, 0xbb, 0xcc],
        ] {
            responses.extend(eeprom_responses(&data));
        }
        let mut session = session_with(responses);
        let error_count = session.read_eeprom_u8(0x49, false).unwrap();
        let stamp = session.read_eeprom_range(0x55, 0x58, false).unwrap();
        let timestamp = session.read_eeprom_range(0x60, 0x62, false).unwrap();
        assert_eq!(error_count, 5);
        assert_eq!(stamp, [0x11, 0x22, 0x33, 0x44]);
        assert_eq!(timestamp, [0xaa, 0xbb, 0xcc]);
        let requests = &session.transport.requests;
        assert_eq!(requests.len(), 18);
        for (queue_index, result_index) in [(4, 5), (10, 11), (16, 17)] {
            assert_resumed(requests, queue_index, result_index);
        }
    }

    #[test]
    fn non_ok_response_maps_to_typed_rejection() {
        let rejected =
            PtpContainer::new(KIND_RESPONSE, RESPONSE_OPERATION_NOT_SUPPORTED, 1, [0; 5]);
        let mut session = session_with(vec![rejected]);
        let error = session.enter_service().unwrap_err();
        assert!(matches!(
            error,
            ServiceError::Rejected(ResponseCode::OperationNotSupported)
        ));
    }

    #[test]
    fn vendor_response_code_is_preserved() {
        let rejected = PtpContainer::new(KIND_RESPONSE, 0xA201, 1, [0; 5]);
        let mut session = session_with(vec![rejected]);
        let error = session.enter_service().unwrap_err();
        assert!(matches!(
            error,
            ServiceError::Rejected(ResponseCode::Vendor(0xA201))
        ));
    }
}
