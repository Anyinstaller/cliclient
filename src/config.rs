use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const MAX_CONFIG_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct ClientConfig {
    pub protocol: u32,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    pub defaults: Defaults,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Defaults {
    pub install_location: String,
    pub create_start_menu_folder: bool,
    pub create_desktop_shortcut: bool,
}

impl ClientConfig {
    pub fn read(path: &Path) -> Result<Self> {
        let file = File::open(path)
            .with_context(|| format!("failed to open config.toml: {}", path.display()))?;
        let metadata = file.metadata().context("failed to inspect config.toml")?;
        if !metadata.is_file() {
            bail!("config.toml is not a regular file");
        }
        if metadata.len() > MAX_CONFIG_BYTES as u64 {
            bail!("config.toml is larger than 64 KiB");
        }
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .context("failed to read config.toml")?;
        if bytes.len() > MAX_CONFIG_BYTES {
            bail!("config.toml is larger than 64 KiB");
        }
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            bail!("config.toml must not contain a UTF-8 BOM");
        }
        let text = std::str::from_utf8(&bytes).context("config.toml is not valid UTF-8")?;
        Self::parse(text)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text).context("config.toml is not valid AIP TOML")?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if self.protocol != 1 {
            bail!("unsupported AIP protocol: {}", self.protocol);
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 128 {
            bail!("name must contain between 1 and 128 characters");
        }
        if self
            .version
            .as_ref()
            .is_some_and(|version| version.is_empty() || version.chars().count() > 64)
        {
            bail!("version must contain between 1 and 64 characters when present");
        }
        let location = self.defaults.install_location.trim();
        if location.is_empty() || location.encode_utf16().count() > 32_767 {
            bail!("defaults.installLocation is empty or too long");
        }
        Ok(())
    }

    pub fn display_version(&self) -> Option<&str> {
        self.version
            .as_deref()
            .filter(|version| !version.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
protocol = 1
name = "Demo"
version = "1.2.3"

[defaults]
installLocation = '%LocalAppData%\Programs\Demo'
createStartMenuFolder = true
createDesktopShortcut = false
"#;

    #[test]
    fn parses_valid_config_and_ignores_unknown_fields() {
        let text = format!("{VALID}\nappId = \"com.example.demo\"\nbackground = \"acrylic\"\n");
        let config = ClientConfig::parse(&text).unwrap();
        assert_eq!(config.name, "Demo");
        assert_eq!(config.display_version(), Some("1.2.3"));
        assert!(config.defaults.create_start_menu_folder);
        assert!(!config.defaults.create_desktop_shortcut);
    }

    #[test]
    fn rejects_wrong_protocol_and_empty_values() {
        assert!(ClientConfig::parse(&VALID.replace("protocol = 1", "protocol = 2")).is_err());
        assert!(ClientConfig::parse(&VALID.replace("name = \"Demo\"", "name = \"\"")).is_err());
        assert!(ClientConfig::parse(&VALID.replace(
            "installLocation = '%LocalAppData%\\Programs\\Demo'",
            "installLocation = ''"
        ))
        .is_err());
    }

    #[test]
    fn rejects_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(VALID.as_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert!(ClientConfig::read(&path).is_err());
    }
}
