use crate::asar::sha256_hex;
use crate::error::{ForgeError, ForgeResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub version: String,
    pub created_at: DateTime<Utc>,
    pub asar_sha256: String,
    pub asar_size: u64,
    pub exe_sha256: Option<String>,
    pub exe_size: Option<u64>,
    pub dir: String,
}

pub struct BackupStore {
    root: PathBuf,
}

impl BackupStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn version_dir(&self, version: &str) -> PathBuf {
        let safe = version
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
            .collect::<String>();
        self.root.join(safe)
    }

    pub fn has_backup(&self, version: &str) -> bool {
        self.version_dir(version).join("app.asar").is_file()
    }

    pub fn load_record(&self, version: &str) -> ForgeResult<Option<BackupRecord>> {
        let p = self.version_dir(version).join("manifest.json");
        if !p.is_file() {
            return Ok(None);
        }
        let text = fs::read_to_string(p)?;
        Ok(Some(serde_json::from_str(&text)?))
    }

    /// Create a pristine backup for `version` if one does not already exist.
    /// Returns the existing or newly created [`BackupRecord`].
    pub fn ensure_backup(
        &self,
        version: &str,
        asar_src: &Path,
        exe_src: Option<&Path>,
    ) -> ForgeResult<BackupRecord> {
        if let Some(existing) = self.load_record(version)?
            && self.version_dir(version).join("app.asar").is_file()
        {
            return Ok(existing);
        }

        let dir = self.version_dir(version);
        fs::create_dir_all(&dir)?;

        let asar_bytes = fs::read(asar_src)?;
        let asar_sha256 = sha256_hex(&asar_bytes);
        let asar_dst = dir.join("app.asar");
        fs::write(&asar_dst, &asar_bytes)?;

        let (exe_sha256, exe_size) = if let Some(exe) = exe_src {
            let exe_bytes = fs::read(exe)?;
            let hash = sha256_hex(&exe_bytes);
            let len = exe_bytes.len() as u64;
            fs::write(dir.join("claude.exe"), &exe_bytes)?;
            (Some(hash), Some(len))
        } else {
            (None, None)
        };

        let record = BackupRecord {
            version: version.to_owned(),
            created_at: Utc::now(),
            asar_sha256,
            asar_size: asar_bytes.len() as u64,
            exe_sha256,
            exe_size,
            dir: dir.display().to_string(),
        };

        fs::write(
            dir.join("manifest.json"),
            serde_json::to_string_pretty(&record)?,
        )?;
        Ok(record)
    }

    pub fn backup_asar_path(&self, version: &str) -> PathBuf {
        self.version_dir(version).join("app.asar")
    }

    pub fn backup_exe_path(&self, version: &str) -> PathBuf {
        self.version_dir(version).join("claude.exe")
    }

    pub fn list_backups(&self) -> ForgeResult<Vec<BackupRecord>> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let mut records = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let manifest = entry.path().join("manifest.json");
            if manifest.is_file()
                && let Ok(text) = fs::read_to_string(manifest)
                && let Ok(rec) = serde_json::from_str::<BackupRecord>(&text)
            {
                records.push(rec);
            }
        }
        records.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(records)
    }

    pub fn delete_backup(&self, version: &str) -> ForgeResult<()> {
        let dir = self.version_dir(version);
        if !dir.exists() {
            return Err(ForgeError::Backup(format!("backup for {version} not found")));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
