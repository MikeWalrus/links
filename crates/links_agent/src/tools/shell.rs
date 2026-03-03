use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

#[cfg(target_os = "linux")]
use landlock::{
    path_beneath_rules, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr, ABI,
};

#[derive(Clone, Debug, Default)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct ShellOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub enum ShellError {
    Spawn(String),
}

impl std::fmt::Display for ShellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ShellError {}

#[derive(Clone, Copy, Debug)]
pub enum LandlockMode {
    Disabled,
    Enabled,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ShellToolArgs {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ShellCallArgs {
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub max_output_length: Option<u64>,
}

#[derive(Default)]
pub struct ShellTool;

impl ShellTool {
    pub fn new() -> Self {
        Self
    }

    pub fn execute(
        &self,
        command: ShellCommand,
        _sandbox_paths: &[PathBuf],
        landlock_mode: LandlockMode,
    ) -> Result<ShellOutput, ShellError> {
        if command.program.trim().is_empty() {
            return Err(ShellError::Spawn(
                "shell command program is empty".to_string(),
            ));
        }
        let mut cmd = Command::new(&command.program);
        cmd.args(&command.args);
        if let Some(cwd) = &command.cwd {
            cmd.current_dir(cwd);
        }
        apply_landlock(&mut cmd, &command, _sandbox_paths, landlock_mode)?;
        for (key, value) in &command.env {
            cmd.env(key, value);
        }
        let output = cmd
            .output()
            .map_err(|e| ShellError::Spawn(format!("failed to run command: {e}")))?;

        Ok(ShellOutput {
            status: output.status.code().unwrap_or_default(),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        })
    }

    pub fn execute_interactive(
        &self,
        command: ShellCommand,
        _sandbox_paths: &[PathBuf],
        landlock_mode: LandlockMode,
    ) -> Result<i32, ShellError> {
        if command.program.trim().is_empty() {
            return Err(ShellError::Spawn(
                "shell command program is empty".to_string(),
            ));
        }

        let mut cmd = Command::new(&command.program);
        cmd.args(&command.args);
        if let Some(cwd) = &command.cwd {
            cmd.current_dir(cwd);
        }
        apply_landlock(&mut cmd, &command, _sandbox_paths, landlock_mode)?;
        for (key, value) in &command.env {
            cmd.env(key, value);
        }

        let status = cmd
            .status()
            .map_err(|e| ShellError::Spawn(format!("failed to run command: {e}")))?;
        Ok(status.code().unwrap_or_default())
    }
}

pub fn shell_tool_definition() -> Value {
    serde_json::json!({
        "type": "function",
        "name": "shell",
        "description": "Run a shell command on the host system and return stdout/stderr. Keep output short to save tokens (use pipes like head/tail/grep and read only what you need).",
        "parameters": {
            "type": "object",
            "properties": {
                "program": { "type": "string", "description": "Executable to run" },
                "args": { "type": "array", "items": { "type": "string" } },
                "cwd": { "type": ["string", "null"], "description": "Working directory" },
                "env": { "type": "object", "additionalProperties": { "type": "string" } }
            },
            "required": ["program"],
            "additionalProperties": false
        }
    })
}

pub fn parse_shell_call_args(json: &str) -> Result<ShellCallArgs, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid shell call arguments: {e}"))
}

pub fn parse_shell_tool_args(json: &str) -> Result<ShellToolArgs, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid shell tool arguments: {e}"))
}

pub fn build_shell_call_commands(args: &ShellCallArgs) -> Vec<ShellCommand> {
    args.commands
        .iter()
        .map(|command| ShellCommand {
            program: "bash".to_string(),
            args: vec!["-lc".to_string(), command.clone()],
            cwd: None,
            env: HashMap::new(),
        })
        .collect()
}

pub fn build_shell_call_output(
    call_id: &str,
    out: &ShellOutput,
    max_output_length: Option<u64>,
) -> Value {
    serde_json::json!({
        "type": "shell_call_output",
        "call_id": call_id,
        "max_output_length": max_output_length,
        "output": [
            {
                "stdout": out.stdout,
                "stderr": out.stderr,
                "outcome": {
                    "type": "exit",
                    "exit_code": out.status
                }
            }
        ]
    })
}

pub fn build_shell_tool_output(out: &ShellOutput) -> Value {
    serde_json::json!({
        "status": out.status,
        "stdout": out.stdout,
        "stderr": out.stderr,
    })
}

const MAX_TOOL_OUTPUT_CHARS: usize = 4000;
const MAX_TOOL_OUTPUT_NOTICE: &str = "\n...<truncated to save tokens>";

pub fn truncate_shell_output(out: ShellOutput) -> ShellOutput {
    ShellOutput {
        status: out.status,
        stdout: truncate_text(out.stdout, MAX_TOOL_OUTPUT_CHARS),
        stderr: truncate_text(out.stderr, MAX_TOOL_OUTPUT_CHARS),
    }
}

fn truncate_text(text: String, max_chars: usize) -> String {
    if max_chars == 0 || text.len() <= max_chars {
        return text;
    }
    let mut truncated = text[..max_chars].to_string();
    truncated.push_str(MAX_TOOL_OUTPUT_NOTICE);
    truncated
}

#[cfg(target_os = "linux")]
fn apply_landlock(
    cmd: &mut Command,
    _command: &ShellCommand,
    sandbox_paths: &[PathBuf],
    landlock_mode: LandlockMode,
) -> Result<(), ShellError> {
    if !matches!(landlock_mode, LandlockMode::Enabled) {
        return Ok(());
    }

    use std::os::unix::process::CommandExt;

    let mut rw_paths = default_rw_paths();
    let mut ro_paths = default_ro_paths();
    ro_paths.extend(sandbox_paths.iter().cloned());
    rw_paths.retain(|p| p.exists());
    ro_paths.retain(|p| p.exists());

    unsafe {
        cmd.pre_exec(move || {
            let abi = ABI::V6;
            let ruleset = Ruleset::default()
                .handle_access(AccessFs::from_all(abi))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            let ruleset = ruleset
                .create()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?
                .add_rules(path_beneath_rules(
                    ro_paths.iter().map(|p| p.as_os_str()),
                    AccessFs::from_read(abi),
                ))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?
                .add_rules(path_beneath_rules(
                    rw_paths.iter().map(|p| p.as_os_str()),
                    AccessFs::from_all(abi),
                ))
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

            ruleset
                .restrict_self()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            Ok(())
        });
    }

    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn apply_landlock(
    _cmd: &mut Command,
    _command: &ShellCommand,
    _sandbox_paths: &[PathBuf],
    landlock_mode: LandlockMode,
) -> Result<(), ShellError> {
    if matches!(landlock_mode, LandlockMode::Enabled) {
        return Err(ShellError::Spawn(
            "Landlock sandboxing is only supported on Linux".to_string(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn default_ro_paths() -> Vec<PathBuf> {
    vec!["/bin", "/usr", "/lib", "/lib64", "/etc", "/proc", "/dev"]
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

#[cfg(target_os = "linux")]
fn default_rw_paths() -> Vec<PathBuf> {
    vec![
        "/tmp",
        "/var/tmp",
        "/dev/shm",
        "/dev/pts",
        "/dev/null",
        "/dev/zero",
        "/dev/full",
        "/dev/urandom",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}
