use std::io::Write;
use std::process::{Command, Output, Stdio};

use crate::error::{Error, Result};

fn name(command: &Command) -> String {
    command.get_program().to_string_lossy().into_owned()
}

/// Runs the command and captures its output, whatever the exit status.
pub fn capture(command: &mut Command) -> Result<Output> {
    command.output().map_err(|source| Error::Spawn {
        program: name(command),
        source,
    })
}

/// Runs the command and returns its stdout, failing on a non-zero exit.
pub fn stdout(command: &mut Command) -> Result<String> {
    let output = capture(command)?;
    checked(name(command), &output)
}

/// Like [`stdout`], with `input` on stdin so secrets stay out of the arguments.
pub fn stdout_with_input(command: &mut Command, input: &str) -> Result<String> {
    let program = name(command);
    let spawn_error = |source| Error::Spawn {
        program: program.clone(),
        source,
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_error)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).map_err(spawn_error)?;
    }
    let output = child.wait_with_output().map_err(spawn_error)?;
    checked(program, &output)
}

/// Runs the command on the inherited terminal and reports whether it succeeded.
pub fn succeeds(command: &mut Command) -> Result<bool> {
    command
        .status()
        .map(|status| status.success())
        .map_err(|source| Error::Spawn {
            program: name(command),
            source,
        })
}

fn checked(program: String, output: &Output) -> Result<String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = match stderr.trim() {
        "" => output.status.to_string(),
        text => text.to_owned(),
    };
    Err(Error::Command { program, detail })
}

/// A cargo command free of the variables an outer `cargo run` or a git hook sets.
/// An inherited `RUSTUP_TOOLCHAIN` would override a crate's own `rust-toolchain.toml`, and
/// cargo audit would write its advisory database checkout to the hook's `GIT_INDEX_FILE`.
pub fn cargo() -> Command {
    let mut command = Command::new("cargo");
    for key in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars_os() {
        let text = key.to_string_lossy();
        if text == "CARGO"
            || text == "RUSTUP_TOOLCHAIN"
            || text.starts_with("CARGO_PKG_")
            || text.starts_with("CARGO_MANIFEST_")
        {
            command.env_remove(&key);
        }
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdout_returns_output_or_the_stderr_text() {
        let ok = stdout(Command::new("sh").args(["-c", "echo hi"])).unwrap();
        assert_eq!(ok, "hi\n");
        let error = stdout(Command::new("sh").args(["-c", "echo no >&2; exit 3"])).unwrap_err();
        assert_eq!(error.to_string(), "sh failed: no");
        let error = stdout(Command::new("sh").args(["-c", "exit 3"])).unwrap_err();
        assert!(error.to_string().contains('3'));
    }

    #[test]
    fn missing_program_is_named() {
        let error = capture(&mut Command::new("no-such-program")).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("no-such-program could not be started")
        );
    }

    #[test]
    fn input_reaches_stdin() {
        let echoed = stdout_with_input(&mut Command::new("cat"), "secret").unwrap();
        assert_eq!(echoed, "secret");
    }

    #[test]
    fn status_is_reported() {
        assert!(succeeds(&mut Command::new("true")).unwrap());
        assert!(!succeeds(&mut Command::new("false")).unwrap());
    }

    #[test]
    fn cargo_drops_outer_package_variables() {
        let removed: Vec<_> = cargo()
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(key, _)| key.to_string_lossy().into_owned())
            .collect();
        assert!(removed.iter().any(|key| key == "CARGO_PKG_NAME"));
    }
}
