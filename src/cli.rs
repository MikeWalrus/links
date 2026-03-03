#[cfg(feature = "server")]
use clap::{Parser, Subcommand};

#[cfg(feature = "server")]
use crate::config::build_sandbox_paths;
#[cfg(feature = "server")]
use links_agent::{LandlockMode, ShellCommand, ShellTool};

#[cfg(feature = "server")]
pub fn maybe_run_sandbox_shell() -> Option<i32> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if err.use_stderr() {
                err.print().ok();
            }
            return Some(2);
        }
    };

    let command = match cli.command {
        Some(Command::SandboxShell { program, args }) => ShellCommand {
            program,
            args,
            cwd: None,
            env: std::collections::HashMap::new(),
        },
        None => return None,
    };
    let sandbox_paths = match build_sandbox_paths() {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("failed to build sandbox paths: {err}");
            return Some(1);
        }
    };

    let shell = ShellTool::new();
    match shell.execute_interactive(command, &sandbox_paths, LandlockMode::Enabled) {
        Ok(code) => Some(code),
        Err(err) => {
            eprintln!("sandbox shell failed: {err}");
            Some(1)
        }
    }
}

#[cfg(feature = "server")]
#[derive(Debug, Parser)]
#[command(name = "dioxus-pdf-highlight")]
#[command(about = "Links Explorer UI and sandboxed tools", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[cfg(feature = "server")]
#[derive(Debug, Subcommand)]
enum Command {
    /// Run an interactive shell inside the sandbox
    SandboxShell {
        /// Shell executable (default: /bin/bash)
        #[arg(default_value = "/bin/bash")]
        program: String,
        /// Arguments passed to the shell
        #[arg(trailing_var_arg = true)]
        args: Vec<String>,
    },
}
