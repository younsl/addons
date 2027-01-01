pub const MEASURE_ROOT_FS: &str = include_str!("../scripts/measure-rootfs.sh");

pub const RESIZE_ROOT_FS: &str = include_str!("../scripts/resize-rootfs.sh");

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::{Command, Output};

    use super::*;

    const ROOT: &str = "echo 0";
    const NVME: &str =
        r#"case "$2" in SOURCE) echo /dev/nvme0n1p1 ;; FSTYPE) echo "${FSTYPE:-xfs}" ;; esac"#;

    /// Runs a script in a real shell whose disk tools only write down how they were called.
    fn run(script: &str, fstype: &str, tools: &[(&str, &str)]) -> (Output, String) {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("calls");
        for (name, body) in tools {
            let path = dir.path().join(name);
            let text = format!("#!/bin/sh\necho \"{name} $*\" >> \"$CALLS\"\n{body}\n");
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = Command::new("/bin/sh")
            .args(["-c", script])
            .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
            .env("CALLS", &log)
            .env("FSTYPE", fstype)
            .output()
            .unwrap();
        (output, std::fs::read_to_string(&log).unwrap_or_default())
    }

    fn tools(overrides: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
        let mut tools = vec![
            ("id", ROOT),
            ("findmnt", NVME),
            ("lsblk", "echo nvme0n1"),
            ("growpart", ""),
            ("resize2fs", ""),
            ("xfs_growfs", ""),
            ("df", "echo 50%"),
        ];
        for (name, body) in overrides {
            tools.retain(|(tool, _)| tool != name);
            tools.push((*name, *body));
        }
        tools
    }

    #[test]
    fn the_measurement_is_the_bare_percentage() {
        let df = [("df", "printf 'Use%%\\n 87%%\\n'")];
        let (output, calls) = run(MEASURE_ROOT_FS, "xfs", &df);
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "87");
        assert_eq!(calls, "df --output=pcent /\n");
    }

    #[test]
    fn the_partition_and_then_the_filesystem_grow() {
        for (fstype, grown) in [
            ("xfs", "xfs_growfs /\n"),
            ("ext4", "resize2fs /dev/nvme0n1p1\n"),
        ] {
            let (output, calls) = run(RESIZE_ROOT_FS, fstype, &tools(&[]));
            assert!(output.status.success(), "{fstype}");
            let partition = calls.find("growpart /dev/nvme0n1 1\n").unwrap();
            assert!(calls.find(grown).unwrap() > partition, "{calls}");
        }
    }

    #[test]
    fn a_partition_at_its_maximum_still_grows_the_filesystem() {
        let (output, calls) = run(RESIZE_ROOT_FS, "xfs", &tools(&[("growpart", "exit 1")]));
        assert!(output.status.success());
        assert!(calls.contains("xfs_growfs /"), "{calls}");
    }

    #[test]
    fn a_failed_step_fails_the_command() {
        for (fstype, overrides, message) in [
            ("btrfs", vec![], "unsupported root filesystem type: btrfs"),
            (
                "xfs",
                vec![("xfs_growfs", "echo broken >&2; exit 1")],
                "broken",
            ),
            (
                "xfs",
                vec![("findmnt", "")],
                "could not resolve root device",
            ),
            (
                "xfs",
                vec![("findmnt", "echo /dev/mapper/root")],
                "could not derive partition number",
            ),
        ] {
            let (output, _) = run(RESIZE_ROOT_FS, fstype, &tools(&overrides));
            assert!(!output.status.success(), "{message}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains(message), "{stderr}");
        }
    }

    #[test]
    fn a_user_without_root_goes_through_sudo() {
        let sudo = [("id", "echo 1000"), ("sudo", r#""$@""#)];
        let (output, calls) = run(RESIZE_ROOT_FS, "xfs", &tools(&sudo));
        assert!(output.status.success());
        assert!(calls.contains("sudo growpart /dev/nvme0n1 1"), "{calls}");
        assert!(calls.contains("sudo xfs_growfs /"), "{calls}");
    }
}
