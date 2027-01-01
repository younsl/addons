//! SSM session management with escape sequence support.

use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;
use tracing::debug;

use crate::ec2::Instance;
use crate::error::{Error, Result};
use crate::forward::PortForward;

#[cfg(unix)]
mod pty;

/// Pre-resolved STS credentials to inject into the spawned `aws` CLI.
///
/// When present, the credentials are passed via `AWS_*` environment variables
/// and `--profile` is omitted, so the AWS CLI skips its own credential
/// resolution (and any MFA prompt that would imply).
#[derive(Clone)]
pub struct SessionCredentials {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
}

/// `session-manager-plugin` is built with `tlsmlkem=0`, and the last entry for a key wins.
fn with_post_quantum_tls(godebug: Option<&str>) -> String {
    match godebug {
        Some(current) if !current.is_empty() => format!("{current},tlsmlkem=1"),
        _ => "tlsmlkem=1".to_string(),
    }
}

/// The `Debug` output of a `Command` includes its environment, which holds the credentials.
fn loggable(cmd: &Command) -> String {
    std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(std::ffi::OsStr::to_string_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Session manager for SSM connections.
pub struct SessionManager {
    profile: Option<String>,
    shell_commands: Vec<String>,
    credentials: Option<SessionCredentials>,
}

impl SessionManager {
    /// Create a new session manager.
    pub const fn new(profile: Option<String>, shell_commands: Vec<String>) -> Self {
        Self {
            profile,
            shell_commands,
            credentials: None,
        }
    }

    /// Attach pre-resolved STS credentials. When set, the spawned `aws` CLI
    /// receives them via env vars and `--profile` is suppressed.
    pub fn with_credentials(mut self, credentials: SessionCredentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    fn apply_auth(&self, cmd: &mut Command) {
        if let Some(ref c) = self.credentials {
            cmd.env("AWS_ACCESS_KEY_ID", &c.access_key_id)
                .env("AWS_SECRET_ACCESS_KEY", &c.secret_access_key)
                .env("AWS_SESSION_TOKEN", &c.session_token)
                // The user's shell may export AWS_PROFILE; explicit env-var
                // creds take precedence in the AWS CLI, but removing the
                // profile env avoids any ambiguity.
                .env_remove("AWS_PROFILE");
        } else if let Some(ref profile) = self.profile {
            cmd.args(["--profile", profile]);
        }
    }

    fn start_session_command(&self, instance: &Instance, document_args: &[&str]) -> Command {
        let mut cmd = Command::new("aws");
        cmd.args([
            "ssm",
            "start-session",
            "--target",
            &instance.instance_id,
            "--region",
            instance.region(),
        ])
        .args(document_args)
        .env(
            "GODEBUG",
            with_post_quantum_tls(std::env::var("GODEBUG").ok().as_deref()),
        );
        self.apply_auth(&mut cmd);
        cmd
    }

    fn connect_command(&self, instance: &Instance) -> Command {
        if self.shell_commands.is_empty() {
            return self.start_session_command(instance, &[]);
        }
        debug!("Using shell commands: {:?}", self.shell_commands);
        let params = serde_json::json!({"command": [self.shell_commands.join("; ")]}).to_string();
        self.start_session_command(
            instance,
            &[
                "--document-name",
                "AWS-StartInteractiveCommand",
                "--parameters",
                &params,
            ],
        )
    }

    fn port_forward_command(&self, instance: &Instance, pf: &PortForward) -> Command {
        self.start_session_command(
            instance,
            &[
                "--document-name",
                pf.document_name(),
                "--parameters",
                &pf.parameters_json(),
            ],
        )
    }

    /// Connect to an EC2 instance via SSM.
    pub fn connect(&self, instance: &Instance) -> Result<()> {
        debug!(
            "Connecting to {} in {} via Session Manager",
            instance.instance_id,
            instance.region()
        );

        let cmd = self.connect_command(instance);
        debug!("Executing: {}", loggable(&cmd));

        #[cfg(unix)]
        {
            let end = pty::connect_with_pty(&cmd).map_err(|e| Error::Session(e.to_string()))?;
            if let pty::SessionEnd::Escaped { session_id } = end {
                self.terminate(instance, session_id.as_deref());
            }
            Ok(())
        }

        #[cfg(not(unix))]
        {
            let status = cmd
                .status()
                .map_err(|e| Error::Session(format!("Failed to execute aws ssm: {}", e)))?;

            if !status.success() {
                return Err(Error::Session(format!(
                    "Session Manager connection failed with status: {}",
                    status
                )));
            }
            Ok(())
        }
    }

    /// Close the session on the AWS side, where it would stay open until its idle timeout.
    #[cfg(unix)]
    fn terminate(&self, instance: &Instance, session_id: Option<&str>) {
        let Some(session_id) = session_id else {
            debug!("No session ID seen, nothing to terminate");
            return;
        };
        debug!("Ending the session on {}", instance.instance_id);
        let reason = match self
            .terminate_command(instance, session_id)
            .stdin(Stdio::null())
            .output()
        {
            Ok(output) if output.status.success() => return,
            Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_string(),
            Err(e) => e.to_string(),
        };
        eprintln!(
            "The session on {} stays open on AWS until its idle timeout: {reason}",
            instance.instance_id
        );
    }

    /// The escape sequence is for stuck connections, so the call gives up after a few seconds.
    #[cfg(unix)]
    fn terminate_command(&self, instance: &Instance, session_id: &str) -> Command {
        let mut cmd = Command::new("aws");
        cmd.args([
            "ssm",
            "terminate-session",
            "--session-id",
            session_id,
            "--region",
            instance.region(),
            "--cli-connect-timeout",
            "3",
            "--cli-read-timeout",
            "5",
        ])
        .env("AWS_MAX_ATTEMPTS", "1");
        self.apply_auth(&mut cmd);
        cmd
    }

    /// Start a port forwarding session via SSM.
    pub fn port_forward(&self, instance: &Instance, pf: &PortForward) -> Result<()> {
        debug!(
            "Port forwarding via {} in {}: {}",
            instance.instance_id,
            instance.region(),
            pf.display_info(),
        );

        let mut cmd = self.port_forward_command(instance, pf);
        debug!("Executing: {}", loggable(&cmd));

        let status = cmd
            .status()
            .map_err(|e| Error::Session(format!("Failed to execute aws ssm: {e}")))?;

        if !status.success() {
            return Err(Error::Session(format!(
                "Port forwarding session failed with status: {status}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance() -> Instance {
        Instance {
            name: "web".into(),
            instance_id: "i-0123456789abcdef0".into(),
            instance_type: "t4g.micro".into(),
            state: "running".into(),
            az: "ap-northeast-2a".into(),
            private_ip: "10.0.0.1".into(),
            platform: "Linux".into(),
            age: "1d".into(),
        }
    }

    fn env(cmd: &Command, name: &str) -> Option<String> {
        cmd.get_envs()
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| Some(value?.to_string_lossy().into_owned()))
    }

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn post_quantum_tls_is_last_and_keeps_the_users_settings() {
        assert_eq!(with_post_quantum_tls(None), "tlsmlkem=1");
        assert_eq!(with_post_quantum_tls(Some("")), "tlsmlkem=1");
        assert_eq!(
            with_post_quantum_tls(Some("netdns=go,tlsmlkem=0")),
            "netdns=go,tlsmlkem=0,tlsmlkem=1"
        );
    }

    #[test]
    fn every_session_enables_post_quantum_tls_in_the_plugin() {
        let forward = PortForward::parse("8080:80").unwrap();
        for shell_commands in [vec![], vec!["bash".to_string()]] {
            let manager = SessionManager::new(Some("prod".into()), shell_commands);
            for cmd in [
                manager.connect_command(&instance()),
                manager.port_forward_command(&instance(), &forward),
            ] {
                assert!(env(&cmd, "GODEBUG").unwrap().ends_with("tlsmlkem=1"));
            }
        }
    }

    #[test]
    fn a_plain_session_passes_the_target_region_and_profile() {
        let manager = SessionManager::new(Some("prod".into()), vec![]);
        assert_eq!(
            args(&manager.connect_command(&instance())),
            [
                "ssm",
                "start-session",
                "--target",
                "i-0123456789abcdef0",
                "--region",
                "ap-northeast-2",
                "--profile",
                "prod"
            ]
        );
    }

    #[test]
    fn shell_commands_run_through_the_interactive_document() {
        let manager = SessionManager::new(None, vec!["cd /tmp".into(), "bash".into()]);
        let args = args(&manager.connect_command(&instance()));
        assert!(args.contains(&"AWS-StartInteractiveCommand".to_string()));
        assert!(args.contains(&r#"{"command":["cd /tmp; bash"]}"#.to_string()));
    }

    #[test]
    fn terminating_uses_the_same_region_and_profile_and_gives_up_quickly() {
        let manager = SessionManager::new(Some("prod".into()), vec![]);
        let cmd = manager.terminate_command(&instance(), "user-0abc");
        assert_eq!(
            args(&cmd).join(" "),
            "ssm terminate-session --session-id user-0abc --region ap-northeast-2 \
             --cli-connect-timeout 3 --cli-read-timeout 5 --profile prod"
        );
        assert_eq!(env(&cmd, "AWS_MAX_ATTEMPTS").as_deref(), Some("1"));
    }

    #[test]
    fn resolved_credentials_replace_the_profile() {
        let manager =
            SessionManager::new(Some("prod".into()), vec![]).with_credentials(SessionCredentials {
                access_key_id: "id".into(),
                secret_access_key: "key".into(),
                session_token: "token".into(),
            });
        let cmd = manager.connect_command(&instance());
        assert!(!args(&cmd).contains(&"--profile".to_string()));
        assert_eq!(env(&cmd, "AWS_ACCESS_KEY_ID").as_deref(), Some("id"));
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "AWS_PROFILE" && value.is_none())
        );
    }

    #[test]
    fn logged_commands_leave_out_the_credentials() {
        let manager =
            SessionManager::new(Some("prod".into()), vec![]).with_credentials(SessionCredentials {
                access_key_id: "fake-id".into(),
                secret_access_key: "fake-key".into(),
                session_token: "fake-token".into(),
            });
        let forward = PortForward::parse("8080:80").unwrap();
        for cmd in [
            manager.connect_command(&instance()),
            manager.port_forward_command(&instance(), &forward),
        ] {
            let line = loggable(&cmd);
            assert!(line.starts_with("aws ssm start-session --target i-0123456789abcdef0"));
            assert!(!line.contains("fake-"));
        }
    }
}
