// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::PathBuf;

use clap::Subcommand;
use strum::IntoEnumIterator;

use nikon_models::{ModelProfile, ProfileMatch, ProfileRegistry};
use nikon_ptp_core::{DeviceInfo, OP_GET_DEVICE_INFO_MTP, PtpError, Transport};
use nikon_service::{ServiceError, ServiceSession};

#[derive(Debug, Clone, PartialEq, Eq, Subcommand, strum::EnumIter)]
pub enum Command {
    /// Fast device report: enumeration + DeviceInfo + profile match only.
    /// No service mode, no slow reads.
    Info,
    /// Slow diagnostic read: enters service mode and reads the EEPROM
    /// status fields the profile defines (shutter count, error events,
    /// stamps) for one connected body. Defaults to the first body.
    Status {
        #[arg(long)]
        bus: Option<u8>,
        #[arg(long)]
        device: Option<u8>,
    },
    /// Dump all profile memory regions to `out` (default: `backups/<model>_<serial>/<timestamp>/`).
    DumpAll {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Message(String),
    Percent(u8),
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Ptp(#[from] PtpError),
    #[error(transparent)]
    Service(#[from] ServiceError),
    #[error("feature not implemented yet: {0}")]
    NotImplemented(String),
    #[error("no profile matches the connected body")]
    NoProfile,
    #[error("no connected body matches the requested bus/device")]
    DeviceNotFound,
    #[error("the body's profile defines no EEPROM status fields")]
    NoStatusFields,
    #[error("io error: {0}")]
    Io(String),
}

pub struct App {
    registry: ProfileRegistry,
}

impl Default for App {
    fn default() -> Self {
        Self::new(ProfileRegistry::default())
    }
}

impl App {
    pub fn new(registry: ProfileRegistry) -> Self {
        Self { registry }
    }

    pub fn commands() -> Vec<Command> {
        Command::iter().collect()
    }

    pub fn profiles(&self) -> &[ModelProfile] {
        self.registry.profiles()
    }

    pub fn select_profile(
        &self,
        pid: u16,
        model: Option<&str>,
        firmware: Option<&str>,
    ) -> Result<ProfileMatch<'_>, AppError> {
        self.registry
            .find_by_pid_and_identity(pid, model, firmware)
            .ok_or(AppError::NoProfile)
    }

    fn probe_device_info(device: nikon_ptp_usb::DeviceDescriptor) -> Option<DeviceInfo> {
        let mut session = nikon_ptp_usb::PtpSession::open(device).ok()?;
        let response = session.send(OP_GET_DEVICE_INFO_MTP, &[], &[]).ok()?;
        let info = DeviceInfo::parse(&response.data).ok()?;
        let _ = session.close();
        Some(info)
    }

    pub fn info(&self) -> Result<Vec<String>, AppError> {
        let mut lines = Vec::new();
        for device in nikon_ptp_usb::list_devices()? {
            lines.push(format!(
                "bus {} device {} pid 0x{:04X}",
                device.bus, device.address, device.product_id
            ));
            let identity = Self::probe_device_info(device);
            let probe_failed = identity.is_none();
            let (model, firmware) = match &identity {
                Some(info) => {
                    lines.push(format!(
                        "  device model={:?} version={:?} serial={:?}",
                        info.model, info.device_version, info.serial_number
                    ));
                    (
                        Some(info.model.as_str()),
                        Some(info.device_version.as_str()),
                    )
                }
                None => {
                    lines.push(
                        "  warning: device info unavailable; matched by USB PID only".to_owned(),
                    );
                    (None, None)
                }
            };
            match self.select_profile(device.product_id, model, firmware) {
                Ok(matched) => {
                    lines.push(format!(
                        "  profile {} firmware {} match {:?} writes_allowed={}",
                        matched.profile.model,
                        matched.profile.firmware,
                        matched.confidence,
                        matched.allows_writes()
                    ));
                    for warning in &matched.warnings {
                        if probe_failed
                            && (warning.contains("no model identity")
                                || warning.contains("no firmware identity"))
                        {
                            continue;
                        }
                        lines.push(format!("  warning: {warning}"));
                    }
                }
                Err(AppError::NoProfile) => {
                    lines.push("  warning: no profile matches this product ID".to_owned());
                }
                Err(error) => return Err(error),
            }
        }
        for profile in self.registry.profiles() {
            lines.push(format!(
                "profile {} firmware {} pids {:?}",
                profile.model, profile.firmware, profile.usb_pids
            ));
        }
        Ok(lines)
    }

    pub fn execute(&self, command: Command) -> Result<Vec<String>, AppError> {
        match command {
            Command::Info => self.info(),
            Command::Status { bus, device } => self.status(bus, device),
            Command::DumpAll { out } => self.dump_all(out),
        }
    }

    /// Slow diagnostic read for one connected body: enters service mode once
    /// and reads every EEPROM status field the matched profile defines.
    /// `bus`/`device` select the body; `None`/`None` picks the first one.
    pub fn status(&self, bus: Option<u8>, address: Option<u8>) -> Result<Vec<String>, AppError> {
        let device = nikon_ptp_usb::list_devices()?
            .into_iter()
            .find(|candidate| {
                bus.is_none_or(|bus| candidate.bus == bus)
                    && address.is_none_or(|address| candidate.address == address)
            })
            .ok_or(AppError::DeviceNotFound)?;
        let identity = Self::probe_device_info(device);
        let (model, firmware) = match &identity {
            Some(info) => (
                Some(info.model.as_str()),
                Some(info.device_version.as_str()),
            ),
            None => (None, None),
        };
        let matched = self.select_profile(device.product_id, model, firmware)?;
        let profile = matched.profile;
        let has_fields = profile.shutter_count_address.is_some()
            || profile.error_event_count_address.is_some()
            || profile.event_stamp_range.is_some()
            || profile.timestamp_range.is_some();
        if !has_fields {
            return Err(AppError::NoStatusFields);
        }

        let transport = nikon_ptp_usb::PtpSession::open(device)?;
        let mut session = ServiceSession::new(transport);
        session.enter_service()?;
        let mut lines = Vec::new();
        if let Some(address) = profile.shutter_count_address {
            match session.read_shutter_count(address, false) {
                Ok(count) => lines.push(format!("shutter count: {count}")),
                Err(_) => lines.push("shutter count: unavailable".to_owned()),
            }
        }
        if let Some(address) = profile.error_event_count_address {
            match session.read_eeprom_u8(address, false) {
                Ok(count) => lines.push(format!("error events: {count}")),
                Err(_) => lines.push("error events: unavailable".to_owned()),
            }
        }
        for (label, range) in [
            ("event stamp", profile.event_stamp_range),
            ("timestamp", profile.timestamp_range),
        ] {
            if let Some((start, end)) = range {
                match session.read_eeprom_range(start, end, false) {
                    Ok(data) => lines.push(format!(
                        "{label}: {}",
                        data.iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect::<String>()
                    )),
                    Err(_) => lines.push(format!("{label}: unavailable")),
                }
            }
        }
        let _ = session.exit_service();
        Ok(lines)
    }

    /// Read-only dump of every region in the matched profile to disk.
    pub fn dump_all(&self, out: Option<PathBuf>) -> Result<Vec<String>, AppError> {
        let mut lines = Vec::new();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        for device in nikon_ptp_usb::list_devices()? {
            let identity = Self::probe_device_info(device);
            let (model, firmware, serial) = match &identity {
                Some(info) => (
                    Some(info.model.as_str()),
                    Some(info.device_version.as_str()),
                    info.serial_number.clone(),
                ),
                None => (None, None, "unknown".to_owned()),
            };
            let matched = match self.select_profile(device.product_id, model, firmware) {
                Ok(matched) => matched,
                Err(AppError::NoProfile) => {
                    lines.push(format!(
                        "pid 0x{:04X}: no matching profile, skipping",
                        device.product_id
                    ));
                    continue;
                }
                Err(error) => return Err(error),
            };
            if matched.profile.memory_regions.is_empty() {
                lines.push(format!(
                    "{}: profile has no memory regions to dump",
                    matched.profile.model
                ));
                continue;
            }
            let dir = out.clone().unwrap_or_else(|| {
                PathBuf::from("backups")
                    .join(format!("{}_{}", matched.profile.model, serial))
                    .join(stamp.to_string())
            });
            std::fs::create_dir_all(&dir).map_err(|error| AppError::Io(error.to_string()))?;

            let transport = nikon_ptp_usb::PtpSession::open(device)?;
            let mut session = ServiceSession::new(transport);
            session.enter_service()?;
            for region in &matched.profile.memory_regions {
                let data = match region.operation.as_str() {
                    "fe31" => session.read_mem_block(region.address, region.length)?,
                    "fe34" => session.read_mem_direct(region.address, region.length)?,
                    other => {
                        return Err(AppError::NotImplemented(format!(
                            "region operation {other}"
                        )));
                    }
                };
                let path = dir.join(format!("{}.bin", region.name));
                std::fs::write(&path, &data).map_err(|error| AppError::Io(error.to_string()))?;
                lines.push(format!(
                    "{}: {} ({} bytes, fnv1a={:016x}) -> {}",
                    matched.profile.model,
                    region.name,
                    data.len(),
                    fnv1a(&data),
                    path.display()
                ));
            }
            session.exit_service()?;
            lines.push(format!("{}: service mode exited", matched.profile.model));
        }
        Ok(lines)
    }
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
