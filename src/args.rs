use anyhow::{bail, Context, Result};
use std::ffi::OsString;

use crate::i18n::Language;

pub const PIPE_ARGUMENT: &str = "--aip-pipe-name";
pub const CONNECT_TIMEOUT_MS: u32 = 30_000;

#[derive(Clone, Debug, Default)]
pub struct Arguments {
    pub pipe_name: Option<String>,
    pub language: Option<Language>,
    pub install_location: Option<String>,
    pub start_menu_folder: Option<bool>,
    pub desktop_shortcut: Option<bool>,
    pub silent: bool,
    pub no_pause: bool,
    pub no_color: bool,
    pub help: bool,
    pub version: bool,
}

impl Arguments {
    pub fn parse() -> Result<Self> {
        Self::parse_from(std::env::args_os())
    }

    pub fn parse_from<I>(arguments: I) -> Result<Self>
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut arguments = arguments.into_iter();
        let _program = arguments.next();
        let mut parsed = Self::default();
        let mut pending = arguments.peekable();

        while let Some(argument) = pending.next() {
            let text = argument.to_string_lossy();
            match text.as_ref() {
                "--help" | "-h" => parsed.help = true,
                "--version" | "-V" => parsed.version = true,
                "--silent" | "--yes" | "-y" => parsed.silent = true,
                "--no-pause" => parsed.no_pause = true,
                "--no-color" => parsed.no_color = true,
                "--no-start-menu-folder" => parsed.start_menu_folder = Some(false),
                "--no-desktop-shortcut" => parsed.desktop_shortcut = Some(false),
                PIPE_ARGUMENT => {
                    if parsed.pipe_name.is_some() {
                        bail!("{PIPE_ARGUMENT} may only be specified once");
                    }
                    parsed.pipe_name = Some(next_utf8(&mut pending, PIPE_ARGUMENT)?);
                }
                "--language" => {
                    parsed.language =
                        Some(Language::parse(&next_utf8(&mut pending, "--language")?)?);
                }
                "--install-location" => {
                    parsed.install_location = Some(next_utf8(&mut pending, "--install-location")?);
                }
                "--start-menu-folder" => {
                    parsed.start_menu_folder = Some(parse_bool(&next_utf8(
                        &mut pending,
                        "--start-menu-folder",
                    )?)?);
                }
                "--desktop-shortcut" => {
                    parsed.desktop_shortcut =
                        Some(parse_bool(&next_utf8(&mut pending, "--desktop-shortcut")?)?);
                }
                _ => {
                    if let Some(value) = text.strip_prefix("--aip-pipe-name=") {
                        if parsed.pipe_name.is_some() {
                            bail!("{PIPE_ARGUMENT} may only be specified once");
                        }
                        parsed.pipe_name = Some(value.to_string());
                    } else if let Some(value) = text.strip_prefix("--language=") {
                        parsed.language = Some(Language::parse(value)?);
                    } else if let Some(value) = text.strip_prefix("--install-location=") {
                        parsed.install_location = Some(value.to_string());
                    } else if let Some(value) = text.strip_prefix("--start-menu-folder=") {
                        parsed.start_menu_folder = Some(parse_bool(value)?);
                    } else if let Some(value) = text.strip_prefix("--desktop-shortcut=") {
                        parsed.desktop_shortcut = Some(parse_bool(value)?);
                    }
                    // AIP requires unrelated arguments to be ignored.
                }
            }
        }

        if let Some(pipe_name) = &parsed.pipe_name {
            validate_pipe_name(pipe_name)?;
        }
        Ok(parsed)
    }

    pub fn require_pipe_name(&self) -> Result<&str> {
        self.pipe_name
            .as_deref()
            .context("missing required --aip-pipe-name argument")
    }
}

pub fn validate_pipe_name(name: &str) -> Result<()> {
    let Some(session_id) = name
        .strip_prefix("aip-")
        .and_then(|name| name.strip_suffix("-client"))
    else {
        bail!("pipe name must match aip-<random-session-id>-client");
    };
    if !(32..=128).contains(&session_id.len()) {
        bail!("pipe session id must contain 32 to 128 hexadecimal characters");
    }
    if !session_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("pipe session id must contain only hexadecimal characters");
    }
    Ok(())
}

pub fn pipe_path(name: &str) -> Result<String> {
    validate_pipe_name(name)?;
    Ok(format!(r"\\.\pipe\{name}"))
}

pub fn help_text(language: Language) -> &'static str {
    match language {
        Language::ZhCn => {
            "用法: cliclient --aip-pipe-name <NAME> [选项]\n\n选项:\n  --language <zh-CN|en-US>          界面语言\n  --install-location <PATH>         安装位置\n  --start-menu-folder <BOOL>        是否创建开始菜单文件夹\n  --no-start-menu-folder            不创建开始菜单文件夹\n  --desktop-shortcut <BOOL>         是否创建桌面快捷方式\n  --no-desktop-shortcut             不创建桌面快捷方式\n  --silent, --yes                   无人值守，使用参数和默认值\n  --no-pause                        结束后不等待回车\n  --no-color                        禁用彩色输出\n  -h, --help                        显示帮助\n  -V, --version                     显示版本\n"
        }
        Language::EnUs => {
            "Usage: cliclient --aip-pipe-name <NAME> [options]\n\nOptions:\n  --language <zh-CN|en-US>          Interface language\n  --install-location <PATH>         Installation directory\n  --start-menu-folder <BOOL>        Create a Start Menu folder\n  --no-start-menu-folder            Do not create a Start Menu folder\n  --desktop-shortcut <BOOL>         Create a desktop shortcut\n  --no-desktop-shortcut             Do not create a desktop shortcut\n  --silent, --yes                   Unattended mode using flags and defaults\n  --no-pause                        Do not wait for Enter at the end\n  --no-color                        Disable ANSI colors\n  -h, --help                        Show help\n  -V, --version                     Show version\n"
        }
    }
}

fn next_utf8<I>(arguments: &mut std::iter::Peekable<I>, option: &str) -> Result<String>
where
    I: Iterator<Item = OsString>,
{
    arguments
        .next()
        .with_context(|| format!("{option} requires a value"))?
        .into_string()
        .map_err(|_| anyhow::anyhow!("{option} value is not valid UTF-8"))
}

fn parse_bool(value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "y" | "on" => Ok(true),
        "false" | "0" | "no" | "n" | "off" => Ok(false),
        _ => bail!("expected a boolean value, got {value:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    const PIPE: &str = "aip-0123456789abcdef0123456789abcdef-client";

    #[test]
    fn parses_interactive_and_silent_options() {
        let parsed = Arguments::parse_from(args(&[
            "cliclient.exe",
            PIPE_ARGUMENT,
            PIPE,
            "--language",
            "zh_CN",
            "--install-location=D:\\Apps\\Demo",
            "--no-start-menu-folder",
            "--desktop-shortcut",
            "false",
            "--silent",
            "--no-pause",
            "--unrelated",
            "value",
        ]))
        .unwrap();
        assert_eq!(parsed.pipe_name.as_deref(), Some(PIPE));
        assert_eq!(parsed.language, Some(Language::ZhCn));
        assert_eq!(parsed.install_location.as_deref(), Some(r"D:\Apps\Demo"));
        assert_eq!(parsed.start_menu_folder, Some(false));
        assert_eq!(parsed.desktop_shortcut, Some(false));
        assert!(parsed.silent);
        assert!(parsed.no_pause);
    }

    #[test]
    fn ignores_unrelated_arguments() {
        let parsed = Arguments::parse_from(args(&[
            "cliclient.exe",
            "--ignored",
            "x",
            &format!("{PIPE_ARGUMENT}={PIPE}"),
        ]))
        .unwrap();
        assert_eq!(parsed.pipe_name.as_deref(), Some(PIPE));
    }

    #[test]
    fn rejects_wrong_pipe_role_and_session_id() {
        for name in [
            "",
            "aip-0123456789abcdef0123456789abcdef-backend",
            "aip-short-client",
            "aip-0123456789abcdef0123456789abcdeg-client",
        ] {
            assert!(validate_pipe_name(name).is_err(), "accepted {name:?}");
        }
    }

    #[test]
    fn rejects_duplicate_pipe_argument() {
        assert!(Arguments::parse_from(args(&[
            "cliclient.exe",
            PIPE_ARGUMENT,
            PIPE,
            PIPE_ARGUMENT,
            PIPE
        ]))
        .is_err());
    }
}
