use anyhow::{bail, Context, Result};
use std::io::{self, IsTerminal, Write};

use crate::config::ClientConfig;
use crate::i18n::Language;
use crate::messages::{Finished, InstallState, Operation, Progress};

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const CYAN: &str = "\x1b[36m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";

pub struct Ui {
    language: Language,
    color: bool,
    interactive: bool,
    no_pause: bool,
    last_non_tty_percent: Option<u8>,
    last_non_tty_stage: Option<String>,
    progress_started: bool,
}

impl Ui {
    pub fn new(language: Language, color: bool, interactive: bool, no_pause: bool) -> Self {
        let color = color && io::stdout().is_terminal();
        if color {
            enable_windows_ansi();
        }
        Self {
            language,
            color,
            interactive,
            no_pause,
            last_non_tty_percent: None,
            last_non_tty_stage: None,
            progress_started: false,
        }
    }

    pub fn choose_language(&mut self, default: Language) -> Result<Language> {
        if !self.interactive {
            self.language = default;
            return Ok(default);
        }
        println!();
        println!("{}", self.style(BOLD, "Language / 语言"));
        println!("  1) 简体中文");
        println!("  2) English");
        let fallback = if default == Language::ZhCn { 1 } else { 2 };
        loop {
            let input = self.prompt(&format!("Select / 请选择 [{fallback}]: "))?;
            let choice = if input.trim().is_empty() {
                fallback.to_string()
            } else {
                input.trim().to_string()
            };
            match choice.as_str() {
                "1" => {
                    self.language = Language::ZhCn;
                    return Ok(self.language);
                }
                "2" => {
                    self.language = Language::EnUs;
                    return Ok(self.language);
                }
                _ => self.warning(self.text("请输入 1 或 2。", "Enter 1 or 2.")),
            }
        }
    }

    pub fn heading(&self, config: &ClientConfig) {
        let name = sanitize_terminal_text(&config.name);
        let version = sanitize_terminal_text(config.display_version().unwrap_or("-"));
        println!();
        println!(
            "{}",
            self.style(CYAN, "========================================")
        );
        println!("  {}", self.style(BOLD, &name));
        println!(
            "  {}: {}",
            self.text("版本", "Version"),
            self.style(DIM, &version)
        );
        println!(
            "{}",
            self.style(CYAN, "========================================")
        );
    }

    pub fn prompt_location(&self, default: &str) -> Result<String> {
        loop {
            let value = self.prompt(&format!(
                "{} [{}]: ",
                self.text("安装位置", "Install location"),
                sanitize_terminal_text(default)
            ))?;
            let value = if value.trim().is_empty() {
                default.trim().to_string()
            } else {
                value.trim().to_string()
            };
            if !value.is_empty() {
                return Ok(value);
            }
            self.warning(self.text("安装位置不能为空。", "Install location cannot be empty."));
        }
    }

    pub fn prompt_start_menu_folder(&self, default: bool) -> Result<bool> {
        self.prompt_bool(
            self.text(
                "创建开始菜单文件夹（关闭时快捷方式直接放在开始菜单根目录）",
                "Create a Start Menu folder (off places the shortcut directly in Start Menu)",
            ),
            default,
        )
    }

    pub fn prompt_desktop_shortcut(&self, default: bool) -> Result<bool> {
        self.prompt_bool(
            self.text("创建桌面快捷方式", "Create a desktop shortcut"),
            default,
        )
    }

    pub fn show_settings(&self, location: &str, start_menu: bool, desktop: bool) {
        println!();
        println!(
            "{}",
            self.style(BOLD, self.text("安装设置", "Installation settings"))
        );
        println!(
            "  {:<20} {}",
            self.text("安装位置:", "Location:"),
            sanitize_terminal_text(location)
        );
        println!(
            "  {:<20} {}",
            self.text("开始菜单文件夹:", "Start Menu folder:"),
            self.yes_no(start_menu)
        );
        println!(
            "  {:<20} {}",
            self.text("桌面快捷方式:", "Desktop shortcut:"),
            self.yes_no(desktop)
        );
    }

    pub fn show_install_state(&self, state: &InstallState) {
        let operation = self.operation(state.operation);
        println!();
        println!(
            "{}: {}",
            self.text("安装状态", "Installation state"),
            self.style(BOLD, operation)
        );
        if let Some(current) = &state.current_version {
            println!(
                "  {}: {}",
                self.text("已安装版本", "Installed version"),
                sanitize_terminal_text(current)
            );
        }
        if let Some(version) = &state.version {
            println!(
                "  {}: {}",
                self.text("安装器版本", "Installer version"),
                sanitize_terminal_text(version)
            );
        }
        if !state.allowed {
            let reason = state.reason.as_deref().unwrap_or_else(|| {
                self.text("当前操作不被允许。", "This operation is not allowed.")
            });
            self.warning(&sanitize_terminal_text(reason));
        } else if !state.valid {
            self.warning(&sanitize_terminal_text(
                state.reason.as_deref().unwrap_or_else(|| {
                    self.text(
                        "无法读取现有安装状态。",
                        "Could not read the existing installation state.",
                    )
                }),
            ));
        }
    }

    pub fn confirm_install(&self) -> Result<bool> {
        if !self.interactive {
            return Ok(true);
        }
        self.prompt_bool(self.text("开始安装？", "Start installation?"), true)
    }

    pub fn progress(&mut self, progress: &Progress) {
        if io::stdout().is_terminal() {
            let width = 24usize;
            let filled = (usize::from(progress.percent) * width + 50) / 100;
            let bar = format!(
                "[{}{}] {:>3}% {}",
                "#".repeat(filled),
                "-".repeat(width - filled),
                progress.percent,
                self.stage(&progress.stage)
            );
            print!("\r{}", self.style(CYAN, &bar));
            let _ = io::stdout().flush();
            self.progress_started = true;
        } else {
            let stage_changed = self.last_non_tty_stage.as_deref() != Some(&progress.stage);
            let percent_changed = self
                .last_non_tty_percent
                .is_none_or(|last| progress.percent.saturating_sub(last) >= 10);
            if stage_changed || percent_changed || progress.percent == 100 {
                println!("[{:>3}%] {}", progress.percent, self.stage(&progress.stage));
                self.last_non_tty_stage = Some(progress.stage.clone());
                self.last_non_tty_percent = Some(progress.percent);
            }
        }
    }

    pub fn finish_progress_line(&mut self) {
        if self.progress_started {
            println!();
            self.progress_started = false;
        }
    }

    pub fn show_finished(&self, finished: &Finished, location: &str) {
        if finished.success {
            println!();
            println!(
                "{} {}",
                self.style(GREEN, "[OK]"),
                self.style(BOLD, self.text("安装完成", "Installation complete"))
            );
            self.print_result_details(finished, location);
        } else {
            println!();
            println!(
                "{} {}",
                self.style(RED, "[FAILED]"),
                self.style(BOLD, self.text("安装失败", "Installation failed"))
            );
            self.print_result_details(finished, location);
            println!(
                "{}",
                sanitize_terminal_text(
                    finished.error.as_deref().unwrap_or_else(
                        || self.text("未知安装错误。", "Unknown installation error.")
                    )
                )
            );
        }
    }

    fn print_result_details(&self, finished: &Finished, location: &str) {
        println!(
            "  {:<20} {}",
            self.text("安装位置:", "Location:"),
            sanitize_terminal_text(location)
        );
        if let Some(operation) = finished.operation {
            println!(
                "  {:<20} {}",
                self.text("操作:", "Operation:"),
                self.operation(operation)
            );
        }
    }

    pub fn pause_before_exit(&self) -> Result<()> {
        if !self.interactive || self.no_pause || !io::stdin().is_terminal() {
            return Ok(());
        }
        let _ = self.prompt(&format!(
            "{} ",
            self.text(
                "按回车结束安装器...",
                "Press Enter to close the installer..."
            )
        ))?;
        Ok(())
    }

    pub fn warning(&self, message: &str) {
        println!(
            "{} {}",
            self.style(YELLOW, "[!]"),
            sanitize_terminal_text(message)
        );
    }

    pub fn operation(&self, operation: Operation) -> &'static str {
        match (self.language, operation) {
            (Language::ZhCn, Operation::Install) => "全新安装",
            (Language::ZhCn, Operation::Upgrade) => "升级安装",
            (Language::ZhCn, Operation::Reinstall) => "重新安装",
            (Language::ZhCn, Operation::Downgrade) => "降级安装",
            (Language::EnUs, Operation::Install) => "Install",
            (Language::EnUs, Operation::Upgrade) => "Upgrade",
            (Language::EnUs, Operation::Reinstall) => "Reinstall",
            (Language::EnUs, Operation::Downgrade) => "Downgrade",
        }
    }

    fn stage(&self, stage: &str) -> String {
        let value = match (self.language, stage) {
            (Language::ZhCn, "validating") => "正在校验安装参数",
            (Language::ZhCn, "preparing") => "正在准备安装",
            (Language::ZhCn, "extracting") => "正在解压文件",
            (Language::ZhCn, "verifying") => "正在校验安装内容",
            (Language::ZhCn, "committing") => "正在提交安装目录",
            (Language::ZhCn, "creatingShortcuts") => "正在创建快捷方式",
            (Language::ZhCn, "finishing") => "正在完成安装",
            (Language::EnUs, "validating") => "Validating installation settings",
            (Language::EnUs, "preparing") => "Preparing installation",
            (Language::EnUs, "extracting") => "Extracting files",
            (Language::EnUs, "verifying") => "Verifying installed content",
            (Language::EnUs, "committing") => "Committing installation",
            (Language::EnUs, "creatingShortcuts") => "Creating shortcuts",
            (Language::EnUs, "finishing") => "Finishing installation",
            (_, other) => return sanitize_terminal_text(other),
        };
        value.to_string()
    }

    fn prompt_bool(&self, label: &str, default: bool) -> Result<bool> {
        let hint = if default {
            self.text("[Y/n]", "[Y/n]")
        } else {
            self.text("[y/N]", "[y/N]")
        };
        loop {
            let input = self.prompt(&format!("{label} {hint}: "))?;
            match parse_bool_input(input.trim(), default) {
                Some(value) => return Ok(value),
                None => self.warning(self.text("请输入 yes 或 no。", "Enter yes or no.")),
            }
        }
    }

    fn yes_no(&self, value: bool) -> &'static str {
        match (self.language, value) {
            (Language::ZhCn, true) => "开",
            (Language::ZhCn, false) => "关",
            (Language::EnUs, true) => "On",
            (Language::EnUs, false) => "Off",
        }
    }

    fn prompt(&self, label: &str) -> Result<String> {
        print!("{label}");
        io::stdout().flush().context("failed to flush stdout")?;
        let mut line = String::new();
        let count = io::stdin()
            .read_line(&mut line)
            .context("failed to read terminal input")?;
        if count == 0 {
            bail!("terminal input closed");
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_string())
    }

    fn style(&self, code: &str, value: &str) -> String {
        if self.color {
            format!("{code}{value}{RESET}")
        } else {
            value.to_string()
        }
    }

    fn text(&self, zh: &'static str, en: &'static str) -> &'static str {
        match self.language {
            Language::ZhCn => zh,
            Language::EnUs => en,
        }
    }
}

pub fn sanitize_terminal_text(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            '\r' | '\n' | '\t' => ' ',
            character if character.is_control() => '?',
            character => character,
        })
        .collect()
}

fn parse_bool_input(value: &str, default: bool) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "" => Some(default),
        "y" | "yes" | "1" | "true" | "on" => Some(true),
        "n" | "no" | "0" | "false" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
fn enable_windows_ansi() {
    use windows::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_OUTPUT_HANDLE,
    };
    unsafe {
        if let Ok(handle) = GetStdHandle(STD_OUTPUT_HANDLE) {
            let mut mode = windows::Win32::System::Console::CONSOLE_MODE(0);
            if GetConsoleMode(handle, &mut mode).is_ok() {
                let _ = SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bool_defaults_and_values() {
        assert_eq!(parse_bool_input("", true), Some(true));
        assert_eq!(parse_bool_input("", false), Some(false));
        assert_eq!(parse_bool_input("yes", false), Some(true));
        assert_eq!(parse_bool_input("0", true), Some(false));
        assert_eq!(parse_bool_input("maybe", true), None);
        assert_eq!(
            sanitize_terminal_text("safe\x1b[31m\nnext"),
            "safe?[31m next"
        );
    }
}
