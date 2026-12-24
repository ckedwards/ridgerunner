//! Native messaging's framing: each message is UTF-8 JSON after its length,
//! a 32-bit unsigned integer in the machine's byte order. The browser writes
//! to the host's stdin and reads its stdout. The same framing carries the
//! local socket's messages, so one reader serves both.

use std::io::{self, Read, Write};

use serde_json::Value;

/// The most a browser accepts from a host in one message (Chrome's and
/// Firefox's limit). Messages the other way may be larger.
pub const MAX_TO_BROWSER: usize = 1024 * 1024;

/// Refuses anything larger, so a corrupt length can't ask for gigabytes.
const MAX_FROM_BROWSER: usize = 64 * 1024 * 1024;

/// The next message, or none at the end of the stream (the browser closed
/// the port).
pub fn read(r: &mut impl Read) -> io::Result<Option<Value>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_FROM_BROWSER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a message of {len} bytes is too large"),
        ));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write(w: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_TO_BROWSER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "a message of {} bytes is over the browser's limit",
                body.len()
            ),
        ));
    }
    w.write_all(&(body.len() as u32).to_ne_bytes())?;
    w.write_all(&body)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_reads_back_as_written() {
        let mut buf = Vec::new();
        write(&mut buf, &json!({"type": "hello", "n": 1})).unwrap();
        write(&mut buf, &json!("é")).unwrap();
        assert_eq!(&buf[..4], &22u32.to_ne_bytes());
        let mut r = buf.as_slice();
        assert_eq!(
            read(&mut r).unwrap(),
            Some(json!({"type": "hello", "n": 1}))
        );
        assert_eq!(read(&mut r).unwrap(), Some(json!("é")));
        assert_eq!(read(&mut r).unwrap(), None, "the end of the stream");
    }

    #[test]
    fn a_short_or_huge_message_is_an_error() {
        let mut buf = 10u32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"{}");
        assert!(read(&mut buf.as_slice()).is_err());
        let huge = u32::MAX.to_ne_bytes();
        assert!(read(&mut huge.as_slice()).is_err());
    }

    #[test]
    fn nothing_over_the_browsers_limit_is_sent() {
        let big = json!("x".repeat(MAX_TO_BROWSER));
        assert!(write(&mut Vec::new(), &big).is_err());
    }
}
