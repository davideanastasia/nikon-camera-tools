// SPDX-License-Identifier: MIT OR Apache-2.0

use std::{collections::HashMap, fs, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfFineTuneProfile {
    pub min: i16,
    pub max: i16,
    pub menu_path: String,
    pub user_assisted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryRegion {
    pub name: String,
    /// Read operation: `"fe31"` (base-relative) or `"fe34"` (absolute).
    pub operation: String,
    /// Absolute address for `fe34`, base-relative offset for `fe31`.
    pub address: u32,
    pub length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelProfile {
    pub model: String,
    pub firmware: String,
    #[serde(default)]
    pub usb_pids: Vec<u16>,
    #[serde(default)]
    pub addresses: HashMap<String, u32>,
    #[serde(default)]
    pub memory_regions: Vec<MemoryRegion>,
    #[serde(default)]
    pub features: HashMap<String, bool>,
    #[serde(default)]
    pub af_fine_tune: Option<AfFineTuneProfile>,
    /// Sub-controller EEPROM address of the u32be lifetime shutter counter.
    #[serde(default)]
    pub shutter_count_address: Option<u32>,
    /// Sub-controller EEPROM address of the u8 error-event counter.
    #[serde(default)]
    pub error_event_count_address: Option<u32>,
    /// Inclusive EEPROM address range of the per-event rolling stamp.
    #[serde(default)]
    pub event_stamp_range: Option<(u32, u32)>,
    /// Inclusive EEPROM address range of the obfuscated timestamp.
    #[serde(default)]
    pub timestamp_range: Option<(u32, u32)>,
}

impl ModelProfile {
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.model.trim().is_empty() {
            return Err(ProfileError::Invalid("model must not be empty".to_owned()));
        }
        if self.firmware.trim().is_empty() {
            return Err(ProfileError::Invalid(
                "firmware must not be empty".to_owned(),
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for pid in &self.usb_pids {
            if !seen.insert(*pid) {
                return Err(ProfileError::Invalid(format!(
                    "duplicate USB product ID 0x{pid:04X}"
                )));
            }
        }
        for region in &self.memory_regions {
            if region.name.trim().is_empty() {
                return Err(ProfileError::Invalid(
                    "memory region name must not be empty".to_owned(),
                ));
            }
            if region.operation != "fe31" && region.operation != "fe34" {
                return Err(ProfileError::Invalid(format!(
                    "memory region {} has unsupported operation {:?}",
                    region.name, region.operation
                )));
            }
            if region.length == 0 {
                return Err(ProfileError::Invalid(format!(
                    "memory region {} has length 0",
                    region.name
                )));
            }
        }
        if let Some(address) = self.shutter_count_address
            && address > 0xFFFF
        {
            return Err(ProfileError::Invalid(format!(
                "shutter_count_address 0x{address:X} exceeds the 16-bit EEPROM address space"
            )));
        }
        if let Some(address) = self.error_event_count_address
            && address > 0xFFFF
        {
            return Err(ProfileError::Invalid(format!(
                "error_event_count_address 0x{address:X} exceeds the 16-bit EEPROM address space"
            )));
        }
        for (name, range) in [
            ("event_stamp_range", self.event_stamp_range),
            ("timestamp_range", self.timestamp_range),
        ] {
            if let Some((start, end)) = range
                && (start > 0xFFFF || end > 0xFFFF || start > end)
            {
                return Err(ProfileError::Invalid(format!(
                    "{name} {start:#x}..{end:#x} is not a valid ascending 16-bit EEPROM range"
                )));
            }
        }
        if let Some(af) = &self.af_fine_tune {
            if af.min > af.max {
                return Err(ProfileError::Invalid(format!(
                    "af_fine_tune min {} is greater than max {}",
                    af.min, af.max
                )));
            }
            if af.menu_path.trim().is_empty() {
                return Err(ProfileError::Invalid(
                    "af_fine_tune menu_path must not be empty".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("cannot read profile directory: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid profile: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("invalid profile: {0}")]
    Invalid(String),
}

/// Normalizes a camera-reported identity string for comparison: trims NUL
/// padding and whitespace, lowercases, and strips common prefixes
/// (`NIKON `, `Ver.`, `Version `, a leading `v` before a digit).
pub fn normalize_identity(value: &str) -> String {
    let mut text = value.trim_end_matches('\0').trim().to_lowercase();
    if let Some(rest) = text.strip_prefix("nikon ") {
        text = rest.trim().to_owned();
    }
    for prefix in ["version ", "ver.", "ver "] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.trim().to_owned();
            break;
        }
    }
    if let Some(rest) = text.strip_prefix('v')
        && rest.chars().next().is_some_and(|ch| ch.is_ascii_digit())
    {
        text = rest.to_owned();
    }
    // Terse service firmware codes from FE01 look like "111b"/"222c":
    // three digits (major.minor-tens) plus an optional build letter.
    // Normalize to dotted form for comparison with profiles (e.g. three
    // digits "abc" become "a.bc").
    let digits: String = text.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    let suffix = &text[digits.len()..];
    if digits.len() == 3 && suffix.chars().all(|ch| ch.is_ascii_alphabetic()) {
        let mut chars = digits.chars();
        let major = chars.next().unwrap();
        let minor: String = chars.collect();
        return format!("{major}.{minor}");
    }
    text.trim().to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchConfidence {
    /// USB PID and reported model/firmware both agree with the profile.
    Exact,
    /// Only the USB PID matched; identity was missing or disagreed.
    PidOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileMatch<'a> {
    pub profile: &'a ModelProfile,
    pub confidence: MatchConfidence,
    pub warnings: Vec<String>,
}

impl ProfileMatch<'_> {
    /// Writes require an exact PID + identity match (enforced from T8 on;
    /// PID-only matches may be used for read-only discovery with warnings).
    pub fn allows_writes(&self) -> bool {
        self.confidence == MatchConfidence::Exact
    }
}

#[derive(Debug, Default)]
pub struct ProfileRegistry {
    profiles: Vec<ModelProfile>,
}

impl ProfileRegistry {
    pub fn load_dir(path: &Path) -> Result<Self, ProfileError> {
        let mut profiles = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("toml") {
                continue;
            }
            let contents = fs::read_to_string(&path)?;
            let profile: ModelProfile = toml::from_str(&contents)
                .map_err(|error| ProfileError::Invalid(format!("{}: {error}", path.display())))?;
            profile.validate().map_err(|error| match error {
                ProfileError::Invalid(message) => {
                    ProfileError::Invalid(format!("{}: {message}", path.display()))
                }
                other => other,
            })?;
            profiles.push(profile);
        }
        Ok(Self { profiles })
    }

    pub fn from_profiles(profiles: Vec<ModelProfile>) -> Result<Self, ProfileError> {
        for profile in &profiles {
            profile.validate()?;
        }
        Ok(Self { profiles })
    }

    pub fn profiles(&self) -> &[ModelProfile] {
        &self.profiles
    }

    pub fn find_by_pid(&self, pid: u16) -> Option<&ModelProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.usb_pids.contains(&pid))
    }

    pub fn find_by_model(&self, model: &str) -> Option<&ModelProfile> {
        let wanted = normalize_identity(model);
        self.profiles
            .iter()
            .find(|profile| normalize_identity(&profile.model) == wanted)
    }

    /// Select a profile by USB product ID plus the model/firmware strings the
    /// camera reports (`FE01`/`FE02`). A PID match with missing or disagreeing
    /// identity yields `PidOnly` with warnings instead of failing, so read-only
    /// discovery still works; `allows_writes()` stays false for such matches.
    pub fn find_by_pid_and_identity<'a>(
        &'a self,
        pid: u16,
        model: Option<&str>,
        firmware: Option<&str>,
    ) -> Option<ProfileMatch<'a>> {
        let candidates: Vec<&ModelProfile> = self
            .profiles
            .iter()
            .filter(|profile| profile.usb_pids.contains(&pid))
            .collect();
        if candidates.is_empty() {
            return None;
        }

        let evaluate = |profile: &'a ModelProfile| -> ProfileMatch<'a> {
            let mut warnings = Vec::new();
            let mut exact = true;
            match model {
                Some(reported)
                    if normalize_identity(reported) == normalize_identity(&profile.model) => {}
                Some(reported) => {
                    exact = false;
                    warnings.push(format!(
                        "reported model {reported:?} does not match profile model {:?}",
                        profile.model
                    ));
                }
                None => {
                    exact = false;
                    warnings.push("no model identity reported; matched by USB PID only".to_owned());
                }
            }
            match firmware {
                Some(reported)
                    if normalize_identity(reported) == normalize_identity(&profile.firmware) => {}
                Some(reported) => {
                    exact = false;
                    warnings.push(format!(
                        "reported firmware {reported:?} does not match profile firmware {:?}",
                        profile.firmware
                    ));
                }
                None => {
                    exact = false;
                    warnings
                        .push("no firmware identity reported; matched by USB PID only".to_owned());
                }
            }
            ProfileMatch {
                profile,
                confidence: if exact {
                    MatchConfidence::Exact
                } else {
                    MatchConfidence::PidOnly
                },
                warnings,
            }
        };

        for candidate in &candidates {
            let matched = evaluate(candidate);
            if matched.confidence == MatchConfidence::Exact {
                return Some(matched);
            }
        }
        Some(evaluate(candidates[0]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_profile() -> ModelProfile {
        ModelProfile {
            model: "test".to_owned(),
            firmware: "0.00".to_owned(),
            usb_pids: vec![0x1234],
            addresses: HashMap::new(),
            memory_regions: Vec::new(),
            features: HashMap::from([("user_assisted_af".to_owned(), true)]),
            af_fine_tune: None,
            shutter_count_address: None,
            error_event_count_address: None,
            event_stamp_range: None,
            timestamp_range: None,
        }
    }

    #[test]
    fn profile_lookup_is_data_driven() {
        let registry = ProfileRegistry {
            profiles: vec![test_profile()],
        };
        assert_eq!(registry.find_by_pid(0x1234).unwrap().model, "test");
        assert_eq!(registry.find_by_pid(0x9999), None);
        assert!(registry.find_by_model("TEST").unwrap().features["user_assisted_af"]);
    }

    #[test]
    fn validation_rejects_bad_profiles() {
        let mut empty_model = test_profile();
        empty_model.model = "  ".to_owned();
        assert!(empty_model.validate().is_err());

        let mut duplicate_pid = test_profile();
        duplicate_pid.usb_pids.push(0x1234);
        assert!(duplicate_pid.validate().is_err());

        let mut bad_range = test_profile();
        bad_range.af_fine_tune = Some(AfFineTuneProfile {
            min: 20,
            max: -20,
            menu_path: "SETUP".to_owned(),
            user_assisted: true,
        });
        assert!(bad_range.validate().is_err());

        let mut bad_region = test_profile();
        bad_region.memory_regions.push(MemoryRegion {
            name: "x".to_owned(),
            operation: "feb1".to_owned(),
            address: 0,
            length: 16,
        });
        assert!(bad_region.validate().is_err());
        assert!(test_profile().validate().is_ok());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let parsed: Result<ModelProfile, _> =
            toml::from_str("model = \"x\"\nfirmware = \"1\"\nbogus = true\n");
        assert!(parsed.is_err());
    }

    #[test]
    fn exact_match_allows_writes() {
        let registry = ProfileRegistry {
            profiles: vec![test_profile()],
        };
        let matched = registry
            .find_by_pid_and_identity(0x1234, Some("NIKON TEST"), Some("Ver.0.00"))
            .unwrap();
        assert_eq!(matched.confidence, MatchConfidence::Exact);
        assert!(matched.allows_writes());
        assert!(matched.warnings.is_empty());
    }

    #[test]
    fn pid_only_match_warns_and_blocks_writes() {
        let registry = ProfileRegistry {
            profiles: vec![test_profile()],
        };
        let mismatched = registry
            .find_by_pid_and_identity(0x1234, Some("test"), Some("9.99"))
            .unwrap();
        assert_eq!(mismatched.confidence, MatchConfidence::PidOnly);
        assert!(!mismatched.allows_writes());
        assert_eq!(mismatched.warnings.len(), 1);

        let unidentified = registry
            .find_by_pid_and_identity(0x1234, None, None)
            .unwrap();
        assert_eq!(unidentified.confidence, MatchConfidence::PidOnly);
        assert_eq!(unidentified.warnings.len(), 2);

        assert!(
            registry
                .find_by_pid_and_identity(0x9999, Some("test"), Some("0.00"))
                .is_none()
        );
    }

    #[test]
    fn identity_normalization() {
        assert_eq!(normalize_identity("NIKON TEST\0"), "test");
        assert_eq!(normalize_identity("Ver.2.01a"), "2.01a");
        assert_eq!(normalize_identity("v3.11"), "3.11");
        assert_eq!(normalize_identity("  Version 2.0 "), "2.0");
        // Terse FE01-style codes: three digits + optional build letter.
        assert_eq!(normalize_identity("222c"), "2.22");
        assert_eq!(normalize_identity("222"), "2.22");
        // Dotted forms are untouched.
        assert_eq!(normalize_identity("2.22"), "2.22");
    }
}
