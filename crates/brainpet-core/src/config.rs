use std::{io::ErrorKind, path::Path};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Contents of `config.toml`. Missing fields fall back to defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub pet: PetConfig,
    pub widget: WidgetConfig,
    pub hotkey: HotkeyConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PetConfig {
    /// Local hour (0-23) when the pet goes to sleep.
    pub sleep_start_hour: u32,
    /// Local hour (0-23) when the pet wakes up.
    pub sleep_end_hour: u32,
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            sleep_start_hour: 22,
            sleep_end_hour: 6,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetConfig {
    /// Last saved window position. Unset until the widget is first dragged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    pub size: u32,
    pub always_on_top: bool,
    pub theme: WidgetTheme,
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            size: 160,
            always_on_top: true,
            theme: WidgetTheme::Transparent,
        }
    }
}

/// `mini-card` is the solid fallback for GPUs/drivers that render
/// transparent windows with artifacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetTheme {
    Transparent,
    MiniCard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub overlay: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            overlay: "Alt+Space".to_string(),
        }
    }
}

impl Config {
    /// Load `config.toml`, writing a default one if it doesn't exist yet.
    pub fn load_or_init(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let config: Config = toml::from_str(&text)?;
                config.validate()?;
                Ok(config)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let config = Config::default();
                config.save(path)?;
                Ok(config)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        for (name, hour) in [
            ("pet.sleep_start_hour", self.pet.sleep_start_hour),
            ("pet.sleep_end_hour", self.pet.sleep_end_hour),
        ] {
            if hour > 23 {
                return Err(Error::Invalid(format!(
                    "invalid config.toml: {name} must be 0-23, got {hour}"
                )));
            }
        }
        Ok(())
    }
}
