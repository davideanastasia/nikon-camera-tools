use std::io::Cursor;

use binrw::{BinRead, BinWrite};

pub const VENDOR_ID_NIKON: u16 = 0x04B0;
pub const CONTAINER_HEADER_SIZE: usize = 32;

pub const OP_GET_DEVICE_INFO_MTP: u16 = 0x1001;
pub const OP_OPEN_SESSION: u16 = 0x0002;
pub const OP_CLOSE_SESSION: u16 = 0x0003;
pub const OP_ENTER_SERVICE: u16 = 0xFC01;
pub const OP_GET_FIRMWARE_VERSION: u16 = 0xFE01;
pub const OP_GET_MODEL: u16 = 0xFE02;
pub const OP_READ_MEM_BLOCK: u16 = 0xFE31;
pub const OP_WRITE_MEM_BLOCK: u16 = 0xFD31;
pub const OP_READ_MEM_DIRECT: u16 = 0xFE34;
pub const OP_WRITE_MEM_DIRECT: u16 = 0xFD34;

pub const RESPONSE_OK: u16 = 0x2001;

#[derive(Debug, Clone, Copy, PartialEq, Eq, BinRead, BinWrite)]
#[brw(little)]
pub struct PtpHeader {
    pub length: u32,
    pub kind: u16,
    pub opcode: u16,
    pub transaction_id: u32,
    pub parameters: [u32; 5],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtpContainer {
    pub header: PtpHeader,
    pub data: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum PtpError {
    #[error("container shorter than the {CONTAINER_HEADER_SIZE}-byte header")]
    ShortContainer,
    #[error("invalid container length {0}")]
    InvalidLength(usize),
    #[error(transparent)]
    Codec(#[from] binrw::Error),
    #[error("transport: {0}")]
    Transport(String),
}

impl PtpContainer {
    pub fn new(kind: u16, opcode: u16, transaction_id: u32, parameters: [u32; 5]) -> Self {
        let mut parameters = parameters;
        let used = parameters
            .iter()
            .rposition(|value| *value != 0)
            .map_or(0, |index| index + 1);
        parameters[used..].fill(0);
        Self {
            header: PtpHeader {
                length: CONTAINER_HEADER_SIZE as u32,
                kind,
                opcode,
                transaction_id,
                parameters,
            },
            data: Vec::new(),
        }
    }

    pub fn with_data(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.data = data.into();
        self.update_length();
        self
    }

    fn update_length(&mut self) {
        self.header.length = (CONTAINER_HEADER_SIZE + self.data.len()) as u32;
    }

    pub fn encode(&self) -> Result<Vec<u8>, PtpError> {
        let mut cursor = Cursor::new(Vec::with_capacity(self.header.length as usize));
        self.header.write_le(&mut cursor)?;
        let mut bytes = cursor.into_inner();
        bytes.extend_from_slice(&self.data);
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, PtpError> {
        if bytes.len() < CONTAINER_HEADER_SIZE {
            return Err(PtpError::ShortContainer);
        }
        let mut cursor = Cursor::new(bytes);
        let header = PtpHeader::read_le(&mut cursor)?;
        let declared = header.length as usize;
        if declared < CONTAINER_HEADER_SIZE || declared > bytes.len() {
            return Err(PtpError::InvalidLength(declared));
        }
        Ok(Self {
            header,
            data: bytes[CONTAINER_HEADER_SIZE..declared].to_vec(),
        })
    }
}

pub trait Transport {
    fn send(
        &mut self,
        opcode: u16,
        parameters: &[u32],
        data: &[u8],
    ) -> Result<PtpContainer, PtpError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_command() {
        let container =
            PtpContainer::new(0x0001, OP_ENTER_SERVICE, 7, [0x2A, 0, 0, 0, 0]).with_data([1, 2, 3]);
        let bytes = container.encode().unwrap();
        assert_eq!(bytes.len(), CONTAINER_HEADER_SIZE + 3);
        let decoded = PtpContainer::decode(&bytes).unwrap();
        assert_eq!(decoded, container);
    }

    #[test]
    fn decode_known_bytes() {
        let bytes = [
            0x24, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0xFC, 0x01, 0x00, 0x00, 0x00, 0x2A, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF,
        ];
        let container = PtpContainer::decode(&bytes).unwrap();
        assert_eq!(container.header.opcode, OP_ENTER_SERVICE);
        assert_eq!(container.header.transaction_id, 1);
        assert_eq!(container.header.parameters[0], 0x2A);
        assert_eq!(container.data, [0xDE, 0xAD, 0xBE, 0xEF]);
    }

    #[test]
    fn reject_short_container() {
        assert!(matches!(
            PtpContainer::decode(&[0u8; 8]),
            Err(PtpError::ShortContainer)
        ));
    }
}
