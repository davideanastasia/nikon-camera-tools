// SPDX-License-Identifier: MIT OR Apache-2.0

use binrw::{BinRead, BinWrite};

pub const VENDOR_ID_NIKON: u16 = 0x04B0;
pub const CONTAINER_HEADER_SIZE: usize = 32;
pub const MAX_PARAMETERS: usize = 5;

pub const KIND_COMMAND: u16 = 0x0001;
pub const KIND_DATA: u16 = 0x0002;
pub const KIND_RESPONSE: u16 = 0x0003;
pub const KIND_EVENT: u16 = 0x0004;

pub const OP_GET_DEVICE_INFO: u16 = 0x1001;
pub const OP_GET_DEVICE_INFO_MTP: u16 = 0x1001;
pub const OP_OPEN_SESSION: u16 = 0x1002;
pub const OP_CLOSE_SESSION: u16 = 0x1003;
pub const OP_GET_DEVICE_PROP_DESC: u16 = 0x1014;
pub const OP_GET_DEVICE_PROP_VALUE: u16 = 0x1015;
pub const OP_SET_DEVICE_PROP_VALUE: u16 = 0x1016;
pub const OP_INITIATE_CAPTURE: u16 = 0x1010;
pub const OP_ENTER_SERVICE: u16 = 0xFC01;
pub const OP_EXIT_SERVICE: u16 = 0xFC02;
pub const OP_GET_FIRMWARE_VERSION: u16 = 0xFE01;
pub const OP_GET_MODEL: u16 = 0xFE02;
pub const OP_READ_MEM_BLOCK: u16 = 0xFE31;
pub const OP_WRITE_MEM_BLOCK: u16 = 0xFD31;
pub const OP_READ_MEM_DIRECT: u16 = 0xFE34;
pub const OP_WRITE_MEM_DIRECT: u16 = 0xFD34;
pub const OP_EEPROM_QUEUE: u16 = 0xFDB2;
pub const OP_EEPROM_RESULT: u16 = 0xFEB2;

pub const RESPONSE_OK: u16 = 0x2001;
pub const RESPONSE_GENERAL_ERROR: u16 = 0x2002;
pub const RESPONSE_SESSION_NOT_OPEN: u16 = 0x2003;
pub const RESPONSE_INVALID_TRANSACTION_ID: u16 = 0x2004;
pub const RESPONSE_OPERATION_NOT_SUPPORTED: u16 = 0x2005;
pub const RESPONSE_PARAMETER_NOT_SUPPORTED: u16 = 0x2006;
pub const RESPONSE_INVALID_PARAMETER: u16 = 0x2007;
pub const RESPONSE_ACCESS_DENIED: u16 = 0x2008;
pub const RESPONSE_OBJECT_NOT_SUPPORTED: u16 = 0x2009;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResponseCode {
    Ok,
    GeneralError,
    SessionNotOpen,
    InvalidTransactionId,
    OperationNotSupported,
    ParameterNotSupported,
    InvalidParameter,
    AccessDenied,
    ObjectNotSupported,
    Vendor(u16),
}

impl ResponseCode {
    pub fn from_u16(code: u16) -> Self {
        match code {
            RESPONSE_OK => Self::Ok,
            RESPONSE_GENERAL_ERROR => Self::GeneralError,
            RESPONSE_SESSION_NOT_OPEN => Self::SessionNotOpen,
            RESPONSE_INVALID_TRANSACTION_ID => Self::InvalidTransactionId,
            RESPONSE_OPERATION_NOT_SUPPORTED => Self::OperationNotSupported,
            RESPONSE_PARAMETER_NOT_SUPPORTED => Self::ParameterNotSupported,
            RESPONSE_INVALID_PARAMETER => Self::InvalidParameter,
            RESPONSE_ACCESS_DENIED => Self::AccessDenied,
            RESPONSE_OBJECT_NOT_SUPPORTED => Self::ObjectNotSupported,
            other => Self::Vendor(other),
        }
    }

    pub fn to_u16(self) -> u16 {
        match self {
            Self::Ok => RESPONSE_OK,
            Self::GeneralError => RESPONSE_GENERAL_ERROR,
            Self::SessionNotOpen => RESPONSE_SESSION_NOT_OPEN,
            Self::InvalidTransactionId => RESPONSE_INVALID_TRANSACTION_ID,
            Self::OperationNotSupported => RESPONSE_OPERATION_NOT_SUPPORTED,
            Self::ParameterNotSupported => RESPONSE_PARAMETER_NOT_SUPPORTED,
            Self::InvalidParameter => RESPONSE_INVALID_PARAMETER,
            Self::AccessDenied => RESPONSE_ACCESS_DENIED,
            Self::ObjectNotSupported => RESPONSE_OBJECT_NOT_SUPPORTED,
            Self::Vendor(code) => code,
        }
    }

    pub fn is_ok(self) -> bool {
        self == Self::Ok
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::GeneralError => "GeneralError",
            Self::SessionNotOpen => "SessionNotOpen",
            Self::InvalidTransactionId => "InvalidTransactionID",
            Self::OperationNotSupported => "OperationNotSupported",
            Self::ParameterNotSupported => "ParameterNotSupported",
            Self::InvalidParameter => "InvalidParameter",
            Self::AccessDenied => "AccessDenied",
            Self::ObjectNotSupported => "ObjectNotSupported",
            Self::Vendor(_) => "VendorSpecific",
        }
    }
}

impl std::fmt::Display for ResponseCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} (0x{:04X})", self.name(), self.to_u16())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BinRead, BinWrite)]
#[brw(little)]
pub struct PtpHeader {
    pub length: u32,
    pub kind: u16,
    pub opcode: u16,
    pub transaction_id: u32,
    pub parameters: [u32; MAX_PARAMETERS],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtpContainer {
    pub header: PtpHeader,
    /// Number of leading parameter slots actually present on the wire.
    /// Cameras reject command containers whose declared length carries
    /// extra padded parameter slots beyond the operation's parameters,
    /// so encoding must emit exactly this many.
    pub param_count: u8,
    pub data: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum PtpError {
    #[error("container shorter than the {CONTAINER_HEADER_SIZE}-byte header")]
    ShortContainer,
    #[error("invalid container length {0}")]
    InvalidLength(usize),
    #[error("invalid device info dataset: {0}")]
    InvalidDeviceInfo(String),
    #[error("too many parameters: {0} (maximum {MAX_PARAMETERS})")]
    TooManyParameters(usize),
    #[error("transaction {got} does not match expected transaction {expected}")]
    UnexpectedTransaction { expected: u32, got: u32 },
    #[error("stream ended before the transaction completed")]
    UnexpectedEof,
    #[error(transparent)]
    Codec(#[from] binrw::Error),
    #[error("transport: {0}")]
    Transport(String),
}

impl PtpContainer {
    /// Build a container from a fixed five-slot parameter array, preserved verbatim
    /// (zero parameters are meaningful and must not be trimmed).
    pub fn new(
        kind: u16,
        opcode: u16,
        transaction_id: u32,
        parameters: [u32; MAX_PARAMETERS],
    ) -> Self {
        Self {
            header: PtpHeader {
                length: CONTAINER_HEADER_SIZE as u32,
                kind,
                opcode,
                transaction_id,
                parameters,
            },
            param_count: MAX_PARAMETERS as u8,
            data: Vec::new(),
        }
    }

    /// Build a container from a slice of parameters. The slice length is
    /// recorded as `param_count` and used as the on-wire parameter count;
    /// remaining header slots are zero-filled in memory only.
    pub fn with_params(
        kind: u16,
        opcode: u16,
        transaction_id: u32,
        parameters: &[u32],
    ) -> Result<Self, PtpError> {
        if parameters.len() > MAX_PARAMETERS {
            return Err(PtpError::TooManyParameters(parameters.len()));
        }
        let mut slots = [0u32; MAX_PARAMETERS];
        slots[..parameters.len()].copy_from_slice(parameters);
        let mut container = Self::new(kind, opcode, transaction_id, slots);
        container.param_count = parameters.len() as u8;
        container.update_length();
        Ok(container)
    }

    pub fn command(opcode: u16, transaction_id: u32, parameters: &[u32]) -> Result<Self, PtpError> {
        Self::with_params(KIND_COMMAND, opcode, transaction_id, parameters)
    }

    pub fn with_data(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.data = data.into();
        self.update_length();
        self
    }

    fn update_length(&mut self) {
        self.header.length = (12 + self.param_count as usize * 4 + self.data.len()) as u32;
    }

    pub fn encode(&self) -> Result<Vec<u8>, PtpError> {
        let declared = (12 + self.param_count as usize * 4 + self.data.len()) as u32;
        let mut bytes = Vec::with_capacity(declared as usize);
        bytes.extend_from_slice(&declared.to_le_bytes());
        bytes.extend_from_slice(&self.header.kind.to_le_bytes());
        bytes.extend_from_slice(&self.header.opcode.to_le_bytes());
        bytes.extend_from_slice(&self.header.transaction_id.to_le_bytes());
        for slot in self
            .header
            .parameters
            .iter()
            .take(self.param_count as usize)
        {
            bytes.extend_from_slice(&slot.to_le_bytes());
        }
        bytes.extend_from_slice(&self.data);
        Ok(bytes)
    }

    /// Decode one complete container. The slice may contain trailing bytes from
    /// following containers; they are ignored (use `ContainerStream` to split them).
    pub fn decode(bytes: &[u8]) -> Result<Self, PtpError> {
        match Self::decode_partial(bytes)? {
            Some((container, _consumed)) => Ok(container),
            None => Err(PtpError::InvalidLength(bytes.len())),
        }
    }

    /// Decode if a complete container is present.
    ///
    /// Returns `Ok(None)` when `bytes` holds only a prefix of the declared
    /// container, and `(container, consumed_bytes)` when complete.
    ///
    /// Wire note: real cameras send short 12-byte response containers
    /// (length/kind/opcode/transaction-id, then any response parameters),
    /// and data-phase containers use a bare 12-byte header. Containers
    /// declaring at least 32 bytes (as emitted via `new()` with five
    /// parameter slots) use the full five-parameter header; shorter ones
    /// use a 12-byte header with `(length - 12) / 4` parameters
    /// (capped at five) and the remainder as data.
    pub fn decode_partial(bytes: &[u8]) -> Result<Option<(Self, usize)>, PtpError> {
        const BASE_HEADER_SIZE: usize = 12;
        if bytes.len() < BASE_HEADER_SIZE {
            return Ok(None);
        }
        let read_u32 =
            |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let read_u16 =
            |offset: usize| u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap());
        let declared = read_u32(0) as usize;
        if declared < BASE_HEADER_SIZE {
            return Err(PtpError::InvalidLength(declared));
        }
        if bytes.len() < declared {
            return Ok(None);
        }
        let kind = read_u16(4);
        // Data-phase containers use a bare 12-byte header on the wire;
        // responses carry their parameters inline after the 12-byte header.
        // Padded (>= 32 byte) containers carry five parameter slots.
        let param_count = if kind == KIND_DATA {
            0
        } else if declared >= CONTAINER_HEADER_SIZE {
            MAX_PARAMETERS
        } else {
            ((declared - BASE_HEADER_SIZE) / 4).min(MAX_PARAMETERS)
        };
        let mut parameters = [0u32; MAX_PARAMETERS];
        for (index, slot) in parameters.iter_mut().enumerate().take(param_count) {
            *slot = read_u32(BASE_HEADER_SIZE + index * 4);
        }
        let data_start = BASE_HEADER_SIZE + param_count * 4;
        let header = PtpHeader {
            length: declared as u32,
            kind,
            opcode: read_u16(6),
            transaction_id: read_u32(8),
            parameters,
        };
        Ok(Some((
            Self {
                header,
                param_count: param_count as u8,
                data: bytes[data_start..declared].to_vec(),
            },
            declared,
        )))
    }

    pub fn response_code(&self) -> ResponseCode {
        ResponseCode::from_u16(self.header.opcode)
    }
}

/// Incremental splitter for a byte stream of containers (e.g. bulk-IN reads).
#[derive(Debug, Default)]
pub struct ContainerStream {
    buffer: Vec<u8>,
}

impl ContainerStream {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    pub fn next_container(&mut self) -> Result<Option<PtpContainer>, PtpError> {
        match PtpContainer::decode_partial(&self.buffer)? {
            Some((container, consumed)) => {
                self.buffer.drain(..consumed);
                Ok(Some(container))
            }
            None => Ok(None),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn buffered_len(&self) -> usize {
        self.buffer.len()
    }
}

/// Assembles one transaction: optional data-phase containers followed by the
/// matching response. Event containers are skipped.
#[derive(Debug)]
pub struct ResponseAssembler {
    transaction_id: u32,
    data: Vec<u8>,
    complete: bool,
}

impl ResponseAssembler {
    pub fn new(transaction_id: u32) -> Self {
        Self {
            transaction_id,
            data: Vec::new(),
            complete: false,
        }
    }

    /// Feed one container. Returns the completed response (with any data-phase
    /// payload prepended to its own data) once the response container arrives.
    pub fn feed(&mut self, container: PtpContainer) -> Result<Option<PtpContainer>, PtpError> {
        if self.complete {
            return Err(PtpError::UnexpectedTransaction {
                expected: self.transaction_id,
                got: container.header.transaction_id,
            });
        }
        match container.header.kind {
            KIND_EVENT => Ok(None),
            KIND_DATA => {
                self.check_transaction(container.header.transaction_id)?;
                self.data.extend_from_slice(&container.data);
                Ok(None)
            }
            KIND_RESPONSE => {
                self.check_transaction(container.header.transaction_id)?;
                self.complete = true;
                let mut response = container;
                let mut merged = std::mem::take(&mut self.data);
                merged.extend_from_slice(&response.data);
                response.data = merged;
                response.update_length();
                Ok(Some(response))
            }
            other => Err(PtpError::Transport(format!(
                "unexpected container kind 0x{other:04X} during transaction {}",
                self.transaction_id
            ))),
        }
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    fn check_transaction(&self, got: u32) -> Result<(), PtpError> {
        if got == self.transaction_id {
            Ok(())
        } else {
            Err(PtpError::UnexpectedTransaction {
                expected: self.transaction_id,
                got,
            })
        }
    }
}

/// Parsed PTP `GetDeviceInfo` dataset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub standard_version: u16,
    pub extension_id: u32,
    pub vendor_extension_version: u16,
    pub vendor_extension_description: String,
    pub functional_mode: u16,
    pub operations: Vec<u16>,
    pub events: Vec<u16>,
    pub device_properties: Vec<u16>,
    pub capture_formats: Vec<u16>,
    pub image_formats: Vec<u16>,
    pub manufacturer: String,
    pub model: String,
    pub device_version: String,
    pub serial_number: String,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], PtpError> {
        let end = self
            .offset
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| PtpError::InvalidDeviceInfo("truncated dataset".to_owned()))?;
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, PtpError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, PtpError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn ptp_string(&mut self) -> Result<String, PtpError> {
        let first = self.take(1)?[0];
        let char_count = if first == 0xFF {
            self.u32()? as usize
        } else {
            first as usize
        };
        if char_count == 0 {
            return Ok(String::new());
        }
        let raw = self.take(char_count * 2)?;
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes(*chunk))
            .collect();
        let text = String::from_utf16_lossy(&units);
        Ok(text.trim_end_matches('\0').to_owned())
    }

    fn u16_array(&mut self) -> Result<Vec<u16>, PtpError> {
        let count = self.u16()? as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        // Nikon datasets prefix each array with an uncounted zero entry;
        // standard datasets do not. Accept both: a leading zero is skipped
        // and `count` further values are read.
        let first = self.u16()?;
        let mut values = Vec::with_capacity(count);
        if first != 0 {
            values.push(first);
        }
        while values.len() < count {
            values.push(self.u16()?);
        }
        Ok(values)
    }
}

impl DeviceInfo {
    pub fn parse(data: &[u8]) -> Result<Self, PtpError> {
        let mut cursor = Cursor {
            bytes: data,
            offset: 0,
        };
        let standard_version = cursor.u16()?;
        let extension_id = cursor.u32()?;
        let vendor_extension_version = cursor.u16()?;
        let vendor_extension_description = cursor.ptp_string()?;
        let functional_mode = cursor.u16()?;
        let operations = cursor.u16_array()?;
        let events = cursor.u16_array()?;
        let device_properties = cursor.u16_array()?;
        let capture_formats = cursor.u16_array()?;
        let image_formats = cursor.u16_array()?;
        let manufacturer = cursor.ptp_string()?;
        let model = cursor.ptp_string()?;
        let device_version = cursor.ptp_string()?;
        let serial_number = cursor.ptp_string()?;
        Ok(Self {
            standard_version,
            extension_id,
            vendor_extension_version,
            vendor_extension_description,
            functional_mode,
            operations,
            events,
            device_properties,
            capture_formats,
            image_formats,
            manufacturer,
            model,
            device_version,
            serial_number,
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

    fn response(opcode: u16, txid: u32, data: &[u8]) -> PtpContainer {
        PtpContainer::new(KIND_RESPONSE, opcode, txid, [0; 5]).with_data(data.to_vec())
    }

    #[test]
    fn round_trip_command() {
        let container = PtpContainer::new(KIND_COMMAND, OP_ENTER_SERVICE, 7, [0x2A, 0, 0, 0, 0])
            .with_data([1, 2, 3]);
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
    fn parameters_preserve_inner_zeros() {
        let container = PtpContainer::command(OP_READ_MEM_BLOCK, 3, &[0x1000, 0, 5]).unwrap();
        assert_eq!(container.header.parameters, [0x1000, 0, 5, 0, 0]);
        assert_eq!(container.param_count, 3);
        // Compact encoding: 12-byte base header + 3 parameters, no padding.
        assert_eq!(container.encode().unwrap().len(), 24);
    }

    #[test]
    fn too_many_parameters_rejected() {
        let result = PtpContainer::command(OP_READ_MEM_BLOCK, 3, &[1, 2, 3, 4, 5, 6]);
        assert!(matches!(result, Err(PtpError::TooManyParameters(6))));
    }

    #[test]
    fn reject_short_container() {
        assert!(PtpContainer::decode_partial(&[0u8; 8]).unwrap().is_none());
        assert!(matches!(
            PtpContainer::decode(&[0u8; 8]),
            Err(PtpError::InvalidLength(_))
        ));
    }

    #[test]
    fn decode_short_response_container() {
        // 12-byte response as sent by real firmware: length/kind/opcode/txid.
        let bytes = [
            0x0C, 0x00, 0x00, 0x00, 0x03, 0x00, 0x05, 0x20, 0x01, 0x00, 0x00, 0x00,
        ];
        let container = PtpContainer::decode(&bytes).unwrap();
        assert_eq!(container.header.kind, KIND_RESPONSE);
        assert_eq!(
            container.response_code(),
            ResponseCode::OperationNotSupported
        );
        assert_eq!(container.header.transaction_id, 1);
        assert!(container.data.is_empty());
        assert!(PtpContainer::decode_partial(&bytes[..8]).unwrap().is_none());
    }

    #[test]
    fn decode_short_data_container() {
        // Data-phase containers use a bare 12-byte header on the wire.
        let payload: &[u8] = b"\x64\x00\x06\x00hello";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&((12 + payload.len()) as u32).to_le_bytes());
        bytes.extend_from_slice(&KIND_DATA.to_le_bytes());
        bytes.extend_from_slice(&OP_GET_DEVICE_INFO.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(payload);
        let container = PtpContainer::decode(&bytes).unwrap();
        assert_eq!(container.header.kind, KIND_DATA);
        assert_eq!(container.data, payload);
    }

    #[test]
    fn decode_partial_reports_incomplete() {
        let container = response(RESPONSE_OK, 1, b"hello world");
        let bytes = container.encode().unwrap();
        assert!(
            PtpContainer::decode_partial(&bytes[..20])
                .unwrap()
                .is_none()
        );
        assert!(
            PtpContainer::decode_partial(&bytes[..bytes.len() - 1])
                .unwrap()
                .is_none()
        );
        let (decoded, consumed) = PtpContainer::decode_partial(&bytes).unwrap().unwrap();
        assert_eq!(decoded, container);
        assert_eq!(consumed, bytes.len());
    }

    #[test]
    fn response_code_mapping_round_trips() {
        for code in [
            RESPONSE_OK,
            RESPONSE_GENERAL_ERROR,
            RESPONSE_SESSION_NOT_OPEN,
            RESPONSE_INVALID_TRANSACTION_ID,
            RESPONSE_OPERATION_NOT_SUPPORTED,
            RESPONSE_PARAMETER_NOT_SUPPORTED,
            RESPONSE_INVALID_PARAMETER,
            RESPONSE_ACCESS_DENIED,
            RESPONSE_OBJECT_NOT_SUPPORTED,
        ] {
            assert_eq!(ResponseCode::from_u16(code).to_u16(), code);
        }
        assert_eq!(ResponseCode::from_u16(0xA201), ResponseCode::Vendor(0xA201));
        assert!(ResponseCode::Ok.is_ok());
        assert!(!ResponseCode::GeneralError.is_ok());
    }

    #[test]
    fn stream_splits_concatenated_containers() {
        let first = response(RESPONSE_OK, 1, b"ab");
        let second = response(RESPONSE_OK, 2, b"cde");
        let mut joined = first.encode().unwrap();
        joined.extend_from_slice(&second.encode().unwrap());

        let mut stream = ContainerStream::new();
        stream.push(&joined[..10]);
        assert!(stream.next_container().unwrap().is_none());
        stream.push(&joined[10..]);
        assert_eq!(stream.next_container().unwrap(), Some(first));
        assert_eq!(stream.next_container().unwrap(), Some(second));
        assert!(stream.is_empty());
    }

    #[test]
    fn assembler_merges_data_phase_and_skips_events() {
        let mut assembler = ResponseAssembler::new(9);
        let data = PtpContainer::new(KIND_DATA, OP_READ_MEM_DIRECT, 9, [0; 5]).with_data(b"ab");
        assert!(assembler.feed(data).unwrap().is_none());
        let event = PtpContainer::new(KIND_EVENT, 0x4001, 9, [0; 5]);
        assert!(assembler.feed(event).unwrap().is_none());
        let done = assembler
            .feed(response(RESPONSE_OK, 9, b"cd"))
            .unwrap()
            .unwrap();
        assert_eq!(done.data, b"abcd");
        assert!(assembler.is_complete());
    }

    fn ptp_string(text: &str) -> Vec<u8> {
        let mut bytes = vec![(text.chars().count() + 1) as u8];
        for unit in text.encode_utf16().chain(std::iter::once(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn parse_device_info_dataset() {
        let mut data = Vec::new();
        data.extend_from_slice(&100u16.to_le_bytes());
        data.extend_from_slice(&6u32.to_le_bytes());
        data.extend_from_slice(&100u16.to_le_bytes());
        data.extend_from_slice(&ptp_string("microsoft.com: 1.0"));
        data.extend_from_slice(&0u16.to_le_bytes());
        for (index, values) in [
            &[0x1001u16, 0x1002][..],
            &[0x4001][..],
            &[][..],
            &[0x3001][..],
            &[0x3801][..],
        ]
        .iter()
        .enumerate()
        {
            data.extend_from_slice(&(values.len() as u16).to_le_bytes());
            if index == 0 {
                // Nikon-style leading zero entry (not counted).
                data.extend_from_slice(&0u16.to_le_bytes());
            }
            for value in *values {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        data.extend_from_slice(&ptp_string("Nikon Corporation"));
        data.extend_from_slice(&ptp_string("TESTCAM"));
        data.extend_from_slice(&ptp_string("V2.00"));
        data.extend_from_slice(&ptp_string("1234567"));

        let info = DeviceInfo::parse(&data).unwrap();
        assert_eq!(info.standard_version, 100);
        assert_eq!(info.vendor_extension_description, "microsoft.com: 1.0");
        assert_eq!(info.operations, [0x1001, 0x1002]);
        assert_eq!(info.manufacturer, "Nikon Corporation");
        assert_eq!(info.model, "TESTCAM");
        assert_eq!(info.device_version, "V2.00");
        assert_eq!(info.serial_number, "1234567");
        assert!(DeviceInfo::parse(&data[..10]).is_err());
    }

    #[test]
    fn assembler_rejects_transaction_mismatch() {
        let mut assembler = ResponseAssembler::new(9);
        let wrong = response(RESPONSE_OK, 10, b"");
        assert!(matches!(
            assembler.feed(wrong),
            Err(PtpError::UnexpectedTransaction {
                expected: 9,
                got: 10
            })
        ));
    }
}
