use std::fs;
use std::path::{Path, PathBuf};

use crate::domain::config::AppConfig;
use crate::domain::error::DomainError;
use crate::domain::ports::ConfigPort;

#[derive(Debug, Clone)]
pub struct TomlConfigStore {
    path: PathBuf,
}

impl TomlConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("monofiles")
            .join("config.toml")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Default for TomlConfigStore {
    fn default() -> Self {
        Self::new(Self::default_path())
    }
}

impl ConfigPort for TomlConfigStore {
    fn load(&self) -> Result<AppConfig, DomainError> {
        if !self.path.exists() {
            return Ok(AppConfig::default());
        }
        let raw = fs::read_to_string(&self.path)
            .map_err(|e| DomainError::Config(format!("failed to read config: {e}")))?;
        toml::from_str(&raw)
            .map_err(|e| DomainError::Config(format!("failed to parse config: {e}")))
    }

    fn save(&self, config: &AppConfig) -> Result<(), DomainError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| DomainError::Config(format!("failed to create config dir: {e}")))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }

        let serialized = toml::to_string_pretty(config)
            .map_err(|e| DomainError::Config(format!("failed to serialize config: {e}")))?;
        fs::write(&self.path, serialized)
            .map_err(|e| DomainError::Config(format!("failed to write config: {e}")))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600))
                .map_err(|e| DomainError::Config(format!("failed to set config perms: {e}")))?;
        }

        Ok(())
    }
}
