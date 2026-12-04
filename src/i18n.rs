use anyhow::{bail, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    ZhCn,
    EnUs,
}

impl Language {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "zh" | "zh-cn" | "zh-hans" => Ok(Self::ZhCn),
            "en" | "en-us" | "en-gb" => Ok(Self::EnUs),
            _ => bail!("unsupported language {value:?}; use zh-CN or en-US"),
        }
    }

    pub fn system_default() -> Self {
        let language_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        if language_id & 0x03FF == 0x0004 {
            Self::ZhCn
        } else {
            Self::EnUs
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_language_aliases() {
        assert_eq!(Language::parse("zh_CN").unwrap(), Language::ZhCn);
        assert_eq!(Language::parse("en-US").unwrap(), Language::EnUs);
        assert!(Language::parse("fr-FR").is_err());
    }
}
