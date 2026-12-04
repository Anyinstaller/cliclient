use anyhow::{Context, Result};
use toml::{Table, Value};

use crate::frame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Install,
    Upgrade,
    Reinstall,
    Downgrade,
}

impl Operation {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "install" => Some(Self::Install),
            "upgrade" => Some(Self::Upgrade),
            "reinstall" => Some(Self::Reinstall),
            "downgrade" => Some(Self::Downgrade),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: String,
    pub percent: u8,
    pub current: Option<u64>,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallState {
    pub valid: bool,
    pub installed: bool,
    pub operation: Operation,
    pub allowed: bool,
    pub current_version: Option<String>,
    pub version: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub success: bool,
    pub error: Option<String>,
    pub operation: Option<Operation>,
}

pub fn settings_frames(location: &str, start_menu_folder: bool, desktop: bool) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    output.extend_from_slice(&message_with_string(
        "setInstallLocation",
        "value",
        location,
    )?);
    output.extend_from_slice(&message_with_bool(
        "setCreateStartMenuFolder",
        start_menu_folder,
    )?);
    output.extend_from_slice(&message_with_bool("setCreateDesktopShortcut", desktop)?);
    Ok(output)
}

pub fn query_state_frame(location: &str) -> Result<Vec<u8>> {
    message_with_string("queryInstallState", "location", location)
}

pub fn start_install_frame() -> Result<Vec<u8>> {
    message("startInstall")
}

pub fn ready_to_exit_frame() -> Result<Vec<u8>> {
    message("readyToExit")
}

pub fn parse_progress(document: &Table) -> Option<Progress> {
    let stage = document
        .get("stage")
        .and_then(Value::as_str)
        .filter(|stage| !stage.is_empty())?;
    let percent = document.get("percent").and_then(Value::as_integer)?;
    if !(0..=100).contains(&percent) {
        return None;
    }
    let current = optional_u64(document.get("current"))?;
    let total = optional_u64(document.get("total"))?;
    if matches!((current, total), (Some(current), Some(total)) if current > total) {
        return None;
    }
    Some(Progress {
        stage: stage.to_owned(),
        percent: percent as u8,
        current,
        total,
    })
}

pub fn parse_install_state(document: &Table) -> Option<InstallState> {
    let valid = document.get("valid").and_then(Value::as_bool)?;
    let installed = document.get("installed").and_then(Value::as_bool)?;
    let operation = document
        .get("operation")
        .and_then(Value::as_str)
        .and_then(Operation::parse)?;
    let allowed = document.get("allowed").and_then(Value::as_bool)?;
    Some(InstallState {
        valid,
        installed,
        operation,
        allowed,
        current_version: optional_string(document.get("currentVersion")),
        version: optional_string(document.get("version")),
        reason: optional_string(document.get("reason")),
    })
}

pub fn parse_finished(document: &Table) -> Result<Finished> {
    let success = document
        .get("success")
        .and_then(Value::as_bool)
        .context("installFinished is missing a boolean success field")?;
    let error = optional_string(document.get("error"));
    let operation = document
        .get("operation")
        .and_then(Value::as_str)
        .and_then(Operation::parse);
    Ok(Finished {
        success,
        error,
        operation,
    })
}

fn message(kind: &str) -> Result<Vec<u8>> {
    let mut table = Table::new();
    table.insert("type".into(), Value::String(kind.into()));
    frame::encode_table(&table)
}

fn message_with_string(kind: &str, field: &str, value: &str) -> Result<Vec<u8>> {
    let mut table = Table::new();
    table.insert("type".into(), Value::String(kind.into()));
    table.insert(field.into(), Value::String(value.into()));
    frame::encode_table(&table)
}

fn message_with_bool(kind: &str, value: bool) -> Result<Vec<u8>> {
    let mut table = Table::new();
    table.insert("type".into(), Value::String(kind.into()));
    table.insert("value".into(), Value::Boolean(value));
    frame::encode_table(&table)
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(ToOwned::to_owned)
}

fn optional_u64(value: Option<&Value>) -> Option<Option<u64>> {
    match value {
        None => Some(None),
        Some(value) => {
            let number = value.as_integer()?;
            u64::try_from(number).ok().map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Table {
        toml::from_str::<Value>(text)
            .unwrap()
            .as_table()
            .unwrap()
            .clone()
    }

    #[test]
    fn parses_valid_progress_and_ignores_bad_values() {
        let progress = parse_progress(&parse(
            "type = \"installProgress\"\nstage = \"extracting\"\npercent = 42\ncurrent = 5\ntotal = 10",
        ))
        .unwrap();
        assert_eq!(progress.stage, "extracting");
        assert_eq!(progress.percent, 42);
        assert!(parse_progress(&parse(
            "type = \"installProgress\"\nstage = \"x\"\npercent = 101"
        ))
        .is_none());
        assert!(parse_progress(&parse(
            "type = \"installProgress\"\nstage = \"x\"\npercent = 20\ncurrent = 10\ntotal = 5"
        ))
        .is_none());
    }

    #[test]
    fn parses_finished_and_install_state() {
        let finished = parse_finished(&parse(
            "type = \"installFinished\"\nsuccess = false\nerror = \"bad\"",
        ))
        .unwrap();
        assert!(!finished.success);
        assert_eq!(finished.error.as_deref(), Some("bad"));

        let state = parse_install_state(&parse(
            "type = \"installState\"\nvalid = true\ninstalled = true\noperation = \"upgrade\"\nallowed = true\ncurrentVersion = \"1.0\"\nversion = \"1.1\"",
        ))
        .unwrap();
        assert_eq!(state.operation, Operation::Upgrade);
        assert!(state.allowed);
    }
}
