use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const HELPER_COMMAND: &str = "host-exec";
const SHELL: &str = "/bin/sh";
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const FIRST_POLL: Duration = Duration::from_millis(1);
const POLL: Duration = Duration::from_millis(50);
const STDERR_TAIL: usize = 300;
const STDERR_BYTES: usize = 4096;

#[derive(Clone, Debug)]
pub enum Scripts {
    Disabled,
    /// The image has no shell, so the agent starts itself again inside the host root.
    Host {
        exe: PathBuf,
        root: PathBuf,
    },
    #[cfg(test)]
    Local,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    pub success: bool,
    pub detail: String,
}

impl Scripts {
    pub fn host(root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self::Host {
            exe: std::env::current_exe()?,
            root: root.into(),
        })
    }

    fn command(&self, script: &str) -> io::Result<Command> {
        let mut command = match self {
            Self::Disabled => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "scripts are disabled on this agent, set agent.allowScripts in the chart",
                ));
            }
            Self::Host { exe, root } => {
                let mut command = Command::new(exe);
                command
                    .arg(HELPER_COMMAND)
                    .arg("--root")
                    .arg(root)
                    .arg("--script")
                    .arg(script);
                command
            }
            #[cfg(test)]
            Self::Local => {
                let mut command = Command::new(SHELL);
                command.arg("-c").arg(script);
                command
            }
        };
        command
            .env_clear()
            .env("PATH", PATH)
            .env("HOME", "/root")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        Ok(command)
    }

    pub fn run(&self, script: &str, timeout: Duration) -> io::Result<Finished> {
        let mut child = self.command(script)?.spawn()?;
        let stderr = child.stderr.take();
        let reader = thread::spawn(move || {
            let bytes = stderr.map_or_default(tail);
            String::from_utf8_lossy(&bytes).trim().to_string()
        });

        let deadline = Instant::now() + timeout;
        let mut poll = FIRST_POLL;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("timed out after {} seconds", timeout.as_secs()),
                ));
            }
            thread::sleep(poll);
            poll = (poll * 2).min(POLL);
        };
        let errors = reader.join().unwrap_or_default();
        let tail: String = errors
            .chars()
            .rev()
            .take(STDERR_TAIL)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let code = status.code().map_or_else(
            || "killed by a signal".to_string(),
            |c| format!("exit code {c}"),
        );
        Ok(Finished {
            success: status.success(),
            detail: if tail.is_empty() {
                code
            } else {
                format!("{code}, {tail}")
            },
        })
    }
}

/// Drains the output to its end, but a script that never stops writing cannot fill the memory.
fn tail(mut output: impl io::Read) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut chunk = [0; STDERR_BYTES];
    loop {
        match output.read(&mut chunk) {
            Ok(0) => return kept,
            Ok(n) => {
                kept.extend_from_slice(&chunk[..n]);
                let excess = kept.len().saturating_sub(STDERR_BYTES);
                kept.drain(..excess);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return kept,
        }
    }
}

pub fn host_exec(root: &str, script: &str) -> io::Error {
    if let Err(e) = std::os::unix::fs::chroot(root) {
        return e;
    }
    if let Err(e) = std::env::set_current_dir("/") {
        return e;
    }
    Command::new(SHELL).arg("-c").arg(script).exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_secs(10);

    #[test]
    fn a_script_reports_its_exit_status_and_error_output() {
        let ok = Scripts::Local.run("true", SHORT).unwrap();
        assert_eq!(
            ok,
            Finished {
                success: true,
                detail: "exit code 0".into()
            }
        );
        let failed = Scripts::Local
            .run("echo hidden; echo broken >&2; exit 3", SHORT)
            .unwrap();
        assert_eq!(
            failed,
            Finished {
                success: false,
                detail: "exit code 3, broken".into()
            }
        );
    }

    #[test]
    fn only_the_end_of_a_long_error_output_is_kept() {
        let long = [b"start".repeat(5000), b"the end".to_vec()].concat();
        let kept = tail(long.as_slice());
        assert_eq!(kept.len(), STDERR_BYTES);
        assert!(kept.ends_with(b"the end"));
        assert_eq!(tail(b"short".as_slice()), b"short");

        let run = Scripts::Local
            .run(
                "i=0; while [ $i -lt 20000 ]; do echo line-$i; i=$((i+1)); done >&2",
                SHORT,
            )
            .unwrap();
        assert!(run.detail.ends_with("line-19999"), "{}", run.detail);
        assert_eq!(
            run.detail.chars().count(),
            "exit code 0, ".len() + STDERR_TAIL
        );
    }

    #[test]
    fn the_environment_is_fixed() {
        let run = Scripts::Local
            .run("echo \"$PATH $HOME $NODE_NAME.\" >&2", SHORT)
            .unwrap();
        assert_eq!(run.detail, format!("exit code 0, {PATH} /root ."));
    }

    #[test]
    fn a_script_is_killed_at_its_timeout() {
        let err = Scripts::Local
            .run("sleep 30", Duration::from_millis(200))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn scripts_can_be_disabled() {
        let err = Scripts::Disabled.run("true", SHORT).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn the_helper_command_carries_the_root_and_the_script() {
        let scripts = Scripts::host("/host").unwrap();
        let command = scripts.command("echo hi").unwrap();
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(
            args,
            [HELPER_COMMAND, "--root", "/host", "--script", "echo hi"]
        );
    }

    #[test]
    fn the_helper_fails_without_a_host_root() {
        let err = host_exec("/nonexistent/host/root", "true");
        assert!(
            matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ),
            "{err}"
        );
    }
}
