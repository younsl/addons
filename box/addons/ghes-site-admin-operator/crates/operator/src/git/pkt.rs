//! pkt-line framing of the Git wire protocol.

use bytes::{Buf as _, Bytes, BytesMut};

/// The largest pkt-line, length prefix included.
const MAX_LEN: usize = 65520;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    Flush,
    Delim,
    End,
    Data(Bytes),
}

/// Appends one data pkt-line.
pub fn line(out: &mut Vec<u8>, payload: &[u8]) {
    let len = payload.len() + 4;
    debug_assert!(len <= MAX_LEN, "pkt-line too long");
    out.extend_from_slice(format!("{len:04x}").as_bytes());
    out.extend_from_slice(payload);
}

pub fn flush(out: &mut Vec<u8>) {
    out.extend_from_slice(b"0000");
}

pub fn delim(out: &mut Vec<u8>) {
    out.extend_from_slice(b"0001");
}

/// Takes the next whole pkt-line from the front of `buf`. `None` until
/// `buf` holds all of it.
pub fn take(buf: &mut BytesMut) -> Result<Option<Packet>, String> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let prefix =
        std::str::from_utf8(&buf[..4]).map_err(|_| "invalid pkt-line length".to_string())?;
    let len = usize::from_str_radix(prefix, 16)
        .map_err(|_| format!("invalid pkt-line length {prefix:?}"))?;
    let packet = match len {
        0 => Packet::Flush,
        1 => Packet::Delim,
        2 => Packet::End,
        3 => return Err("invalid pkt-line length 3".into()),
        n if n > MAX_LEN => return Err(format!("pkt-line length {n} exceeds {MAX_LEN}")),
        n if buf.len() < n => return Ok(None),
        n => {
            let mut data = buf.split_to(n);
            data.advance(4);
            return Ok(Some(Packet::Data(data.freeze())));
        }
    };
    buf.advance(4);
    Ok(Some(packet))
}

/// Every pkt-line of a complete body.
pub fn parse(body: &[u8]) -> Result<Vec<Packet>, String> {
    let mut buf = BytesMut::from(body);
    let mut out = Vec::new();
    while let Some(p) = take(&mut buf)? {
        out.push(p);
    }
    if buf.is_empty() {
        Ok(out)
    } else {
        Err("the response ends inside a pkt-line".into())
    }
}

/// The payload as text without its trailing newline.
pub fn text(data: &[u8]) -> String {
    let s = String::from_utf8_lossy(data);
    s.strip_suffix('\n').unwrap_or(&s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_lines_and_markers() {
        let mut out = Vec::new();
        line(&mut out, b"command=ls-refs\n");
        delim(&mut out);
        line(&mut out, b"");
        flush(&mut out);
        assert_eq!(out, b"0014command=ls-refs\n000100040000");
    }

    #[test]
    fn takes_whole_lines_only() {
        let mut buf = BytesMut::from(&b"0009hel"[..]);
        assert_eq!(take(&mut buf).unwrap(), None);
        buf.extend_from_slice(b"lo0000");
        assert_eq!(
            take(&mut buf).unwrap(),
            Some(Packet::Data(Bytes::from_static(b"hello")))
        );
        assert_eq!(take(&mut buf).unwrap(), Some(Packet::Flush));
        assert_eq!(take(&mut buf).unwrap(), None);
    }

    #[test]
    fn parses_markers_and_rejects_garbage() {
        assert_eq!(
            parse(b"000100020000").unwrap(),
            [Packet::Delim, Packet::End, Packet::Flush]
        );
        assert!(parse(b"0003").is_err());
        assert!(parse(b"zzzz").is_err());
        assert!(parse(b"fff1").is_err());
        assert!(parse(b"0008ab").is_err());
    }

    #[test]
    fn text_drops_the_newline() {
        assert_eq!(text(b"unpack ok\n"), "unpack ok");
        assert_eq!(text(b"ok"), "ok");
    }
}
