//! Length-prefixed frames on a Unix-domain socket.
//!
//! A frame is a 4-byte big-endian length followed by that many bytes of UTF-8
//! JSON. Binary framing rather than newline-delimited JSON so a pane dump
//! containing any byte sequence can travel without escaping.

use std::io::{self, Read, Write};

/// Largest frame a peer may send. A snapshot of a screenful of panes fits well
/// inside this; anything larger is treated as a protocol error.
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

/// Write one length-prefixed frame and flush it.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "frame of {} bytes exceeds the {MAX_FRAME}-byte limit",
                payload.len()
            ),
        ));
    }
    writer.write_all(&(payload.len() as u32).to_be_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Read one length-prefixed frame. `Ok(None)` means the peer closed the socket
/// cleanly between frames.
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    match reader.read_exact(&mut header) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("peer announced a {len}-byte frame, over the {MAX_FRAME}-byte limit"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_several_frames_in_one_stream() {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, b"{\"a\":1}").expect("write");
        write_frame(&mut buffer, b"second").expect("write");
        let mut cursor = io::Cursor::new(buffer);
        assert_eq!(
            read_frame(&mut cursor).expect("read"),
            Some(b"{\"a\":1}".to_vec())
        );
        assert_eq!(
            read_frame(&mut cursor).expect("read"),
            Some(b"second".to_vec())
        );
        assert_eq!(read_frame(&mut cursor).expect("read at eof"), None);
    }

    #[test]
    fn frame_layout_is_a_big_endian_length_then_payload() {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, b"abc").expect("write");
        assert_eq!(buffer, vec![0, 0, 0, 3, b'a', b'b', b'c']);
    }

    #[test]
    fn empty_payload_is_a_valid_frame() {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, b"").expect("write");
        let mut cursor = io::Cursor::new(buffer);
        assert_eq!(read_frame(&mut cursor).expect("read"), Some(Vec::new()));
    }

    #[test]
    fn oversized_frame_is_rejected_on_write() {
        let mut buffer = Vec::new();
        let payload = vec![0u8; MAX_FRAME + 1];
        let err = write_frame(&mut buffer, &payload).expect_err("must refuse");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(buffer.is_empty(), "nothing written");
    }

    #[test]
    fn oversized_announcement_is_rejected_on_read() {
        let mut bytes = ((MAX_FRAME + 1) as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(b"ignored");
        let mut cursor = io::Cursor::new(bytes);
        let err = read_frame(&mut cursor).expect_err("must refuse");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn truncated_payload_is_an_error_not_a_short_frame() {
        let mut bytes = 9u32.to_be_bytes().to_vec();
        bytes.extend_from_slice(b"short");
        let mut cursor = io::Cursor::new(bytes);
        assert!(read_frame(&mut cursor).is_err());
    }
}
