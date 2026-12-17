use std::{collections::HashMap, fs, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AfFineTuneProfile {
    pub min: i16,
    pub max: i16,
    pub menu_path: String,
    pub user_assisted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProfile {
    pub model: String,
    pub firmware: String,
    #[serde(default)]
    pub usb_pids: Vec<u16>,
    #[serde(default)]
    pub addresses: HashMap<String, u32>,
    #[serde(default)]
    pub features: HashMap<String, bool>,
    #[serde(default)]
    pub af_fine_tune: Option<AfFineTuneProfile>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("cannot read profile directory: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid profile: {0}")]
    Parse(#[from] toml::de::Error),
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
            profiles.push(toml::from_str::<ModelProfile>(&contents)?);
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
        self.profiles
            .iter()
            .find(|profile| profile.model.eq_ignore_ascii_case(model))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_lookup_is_data_driven() {
        let profile = ModelProfile {
            model: "test".to_owned(),
            firmware: "0.00".to_owned(),
            usb_pids: vec![0x1234],
            addresses: HashMap::new(),
            features: HashMap::from([("user_assisted_af".to_owned(), true)]),
            af_fine_tune: None,
        };
        let registry = ProfileRegistry {
            profiles: vec![profile],
        };
        assert_eq!(registry.find_by_pid(0x1234).unwrap().model, "test");
        assert_eq!(registry.find_by_pid(0x9999), None);
        assert!(registry.find_by_model("TEST").unwrap().features["user_assisted_af"]);
    }
}
