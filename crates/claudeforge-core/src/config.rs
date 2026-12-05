use crate::error::ForgeResult;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoPolicy {
    NotifyOnly,
    DownloadOnly,
    AutoBuild,
}

impl Default for AutoPolicy {
    fn default() -> Self {
        Self::NotifyOnly
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgeConfig {
    pub schedule_enabled: bool,
    pub check_interval_hours: u32,
    pub auto_policy: AutoPolicy,
    pub launch_at_login: bool,
    pub proxy_url: Option<String>,
    pub remote_recipe_url: Option<String>,
    pub windows_install_dir: Option<String>,
    pub macos_app_path: Option<String>,
    pub macos_sign_identity: Option<String>,
    #[serde(default)]
    pub claude_locale: Option<String>,
    pub last_check_at: Option<DateTime<Utc>>,
    pub last_remote_version: Option<String>,
    pub last_build_at: Option<DateTime<Utc>>,
}

impl Default for ForgeConfig {
    fn default() -> Self {
        Self {
            schedule_enabled: true,
            check_interval_hours: 12,
            auto_policy: AutoPolicy::NotifyOnly,
            launch_at_login: false,
            proxy_url: None,
            remote_recipe_url: None,
            windows_install_dir: None,
            macos_app_path: None,
            macos_sign_identity: None,
            claude_locale: None,
            last_check_at: None,
            last_remote_version: None,
            last_build_at: None,
        }
    }
}

impl ForgeConfig {
    pub fn data_root() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ClaudeForge")
    }

    pub fn config_path() -> PathBuf {
        Self::data_root().join("config.json")
    }

    pub fn backups_dir() -> PathBuf {
        Self::data_root().join("backups")
    }

    pub fn downloads_dir() -> PathBuf {
        Self::data_root().join("downloads")
    }

    pub fn load() -> ForgeResult<Self> {
        let p = Self::config_path();
        if !p.is_file() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(p)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn save(&self) -> ForgeResult<()> {
        let p = Self::config_path();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn is_check_due(&self, now: DateTime<Utc>) -> bool {
        if !self.schedule_enabled {
            return false;
        }
        match self.last_check_at {
            None => true,
            Some(last) => {
                let hours = self.check_interval_hours.max(1) as i64;
                now >= last + Duration::hours(hours)
            }
        }
    }

    pub fn next_check_at(&self) -> Option<DateTime<Utc>> {
        if !self.schedule_enabled {
            return None;
        }
        let hours = self.check_interval_hours.max(1) as i64;
        Some(self.last_check_at.unwrap_or_else(Utc::now) + Duration::hours(hours))
    }
}
