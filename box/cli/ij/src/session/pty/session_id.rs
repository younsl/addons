//! Finds the session ID in the banner `session-manager-plugin` prints first.

const PREFIX: &[u8] = b"Starting session with SessionId: ";
const MAX_SCANNED: usize = 4096;

/// Scans the start of the session output for the session ID.
#[derive(Debug, Default)]
pub struct SessionIdScanner {
    seen: Vec<u8>,
    id: Option<String>,
}

impl SessionIdScanner {
    /// Only the first ID counts, so later output of the remote host cannot replace it.
    pub fn scan(&mut self, output: &[u8]) {
        if self.id.is_some() || self.seen.len() >= MAX_SCANNED {
            return;
        }
        let room = MAX_SCANNED - self.seen.len();
        self.seen
            .extend_from_slice(&output[..output.len().min(room)]);
        self.id = find(&self.seen);
    }

    pub fn into_id(self) -> Option<String> {
        self.id
    }
}

fn find(output: &[u8]) -> Option<String> {
    let start = output
        .windows(PREFIX.len())
        .position(|window| window == PREFIX)?
        + PREFIX.len();
    let rest = &output[start..];
    let end = rest.iter().position(|byte| matches!(byte, b'\r' | b'\n'))?;
    let id = std::str::from_utf8(&rest[..end]).ok()?.trim();
    let valid = id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+=,.@_-".contains(c));
    valid.then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&str]) -> Option<String> {
        let mut scanner = SessionIdScanner::default();
        for chunk in chunks {
            scanner.scan(chunk.as_bytes());
        }
        scanner.into_id()
    }

    #[test]
    fn reads_the_id_from_the_banner() {
        let banner = "\r\nStarting session with SessionId: user@example.com-0abc\r\nsh-5.2$ ";
        assert_eq!(scan(&[banner]).as_deref(), Some("user@example.com-0abc"));
    }

    #[test]
    fn waits_for_the_end_of_an_id_split_across_reads() {
        assert_eq!(scan(&["Starting session with SessionId: user-0"]), None);
        assert_eq!(
            scan(&["\r\nStarting session with Sess", "ionId: user-0", "abc\r\n"]).as_deref(),
            Some("user-0abc")
        );
    }

    #[test]
    fn later_output_does_not_replace_the_id() {
        let spoofed = "Starting session with SessionId: other-1\r\n";
        assert_eq!(
            scan(&["Starting session with SessionId: user-0abc\r\n", spoofed]).as_deref(),
            Some("user-0abc")
        );
        assert_eq!(scan(&[&"x".repeat(MAX_SCANNED), spoofed]), None);
    }

    #[test]
    fn rejects_an_id_that_could_be_read_as_an_option_or_holds_odd_characters() {
        for id in ["--profile", "", "user 1", "user;1"] {
            let banner = format!("Starting session with SessionId: {id}\r\n");
            assert_eq!(scan(&[&banner]), None, "{id}");
        }
    }
}
