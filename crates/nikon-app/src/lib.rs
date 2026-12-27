use std::path::PathBuf;

use clap::Subcommand;
use strum::IntoEnumIterator;

use nikon_models::{ModelProfile, ProfileMatch, ProfileRegistry};
use nikon_ptp_core::PtpError;

#[derive(Debug, Clone, PartialEq, Eq, Subcommand, strum::EnumIter)]
pub enum Command {
    Info,
    EnterService,
    DumpAll {
        out: Option<PathBuf>,
    },
    CalShow {
        block: String,
    },
    CalWrite {
        block: String,
        field: String,
        value: String,
        #[arg(long)]
        dry_run: bool,
    },
    AfShiftGet,
    AfShiftSet {
        value: i16,
    },
    AfCalibrate {
        lens: Option<String>,
    },
    ErrorsList,
    ErrorsReset,
    Restore {
        from: PathBuf,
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
    #[error("feature not implemented yet: {0}")]
    NotImplemented(String),
    #[error("no profile matches the connected body")]
    NoProfile,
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

    pub fn info(&self) -> Result<Vec<String>, AppError> {
        let mut lines = Vec::new();
        for device in nikon_ptp_usb::list_devices()? {
            lines.push(format!(
                "bus {} device {} pid 0x{:04X}",
                device.bus, device.address, device.product_id
            ));
            match self.select_profile(device.product_id, None, None) {
                Ok(matched) => {
                    lines.push(format!(
                        "  profile {} firmware {} match {:?} writes_allowed={}",
                        matched.profile.model,
                        matched.profile.firmware,
                        matched.confidence,
                        matched.allows_writes()
                    ));
                    for warning in &matched.warnings {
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
            other => Err(AppError::NotImplemented(format!("{other:?}"))),
        }
    }
}
