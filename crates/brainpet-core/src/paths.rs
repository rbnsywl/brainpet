use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Environment variable that overrides the data directory (useful for testing
/// or portable installs).
pub const HOME_ENV: &str = "BRAINPET_HOME";

/// Locations of BrainPet's local files.
///
/// Default root on Windows: `%APPDATA%\BrainPet\` (Roaming AppData).
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Resolve the data directory from `BRAINPET_HOME`, falling back to the
    /// platform config dir (`%APPDATA%` on Windows).
    pub fn resolve() -> Result<Self> {
        if let Some(dir) = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::new(dir));
        }
        let base = dirs::config_dir().ok_or(Error::NoDataDir)?;
        Ok(Self::new(base.join("BrainPet")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn db(&self) -> PathBuf {
        self.root.join("brainpet.db")
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    /// Create the root and vault directories if they don't exist.
    pub fn ensure(&self) -> Result<()> {
        std::fs::create_dir_all(self.vault())?;
        Ok(())
    }
}
