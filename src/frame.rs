use anyhow::{bail, Context, Result};
use toml::{Table, Value};

pub const MAX_FRAME_SIZE: usize = 1024 * 1024;
pub const MAX_BUFFER_SIZE: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Frame {
    pub message_type: String,
    pub document: Table,
}

#[derive(Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Frame>> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() > MAX_BUFFER_SIZE {
            bail!("AIP receive buffer exceeded 4 MiB");
        }

        let mut frames = Vec::new();
        let mut consumed = 0usize;
        while self.buffer.len() - consumed >= 4 {
            let length = u32::from_le_bytes(
                self.buffer[consumed..consumed + 4]
                    .try_into()
                    .expect("length header"),
            ) as usize;
            if length == 0 || length > MAX_FRAME_SIZE {
                bail!("invalid AIP frame length: {length}");
            }
            let end = consumed
                .checked_add(4 + length)
                .context("AIP frame length overflow")?;
            if end > self.buffer.len() {
                break;
            }
            frames.push(parse_message(&self.buffer[consumed + 4..end])?);
            consumed = end;
        }
        if consumed > 0 {
            self.buffer.drain(..consumed);
        }
        Ok(frames)
    }

    pub fn buffered_len(&self) -> usize {
        self.buffer.len()
    }
}

pub fn encode_frame(body: &[u8]) -> Result<Vec<u8>> {
    if body.is_empty() || body.len() > MAX_FRAME_SIZE {
        bail!("invalid frame body length: {}", body.len());
    }
    if body.ends_with(&[0]) {
        bail!("frame body must not end with NUL");
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body);
    Ok(frame)
}

pub fn encode_table(table: &Table) -> Result<Vec<u8>> {
    let body = toml::to_string(table).context("failed to serialize AIP message")?;
    encode_frame(body.as_bytes())
}

pub fn parse_message(body: &[u8]) -> Result<Frame> {
    if body.is_empty() || body.len() > MAX_FRAME_SIZE {
        bail!("invalid AIP frame body length: {}", body.len());
    }
    if body.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bail!("AIP frame body must not contain a BOM");
    }
    if body.ends_with(&[0]) {
        bail!("AIP frame body must not end with NUL");
    }
    let text = std::str::from_utf8(body).context("AIP frame body is not valid UTF-8")?;
    let document = toml::from_str::<Value>(text)
        .context("AIP frame body is not valid TOML")?
        .as_table()
        .context("AIP frame root must be a table")?
        .clone();
    let message_type = document
        .get("type")
        .and_then(Value::as_str)
        .context("AIP frame is missing a string type field")?;
    if message_type.is_empty() {
        bail!("AIP frame type must not be empty");
    }
    Ok(Frame {
        message_type: message_type.to_owned(),
        document,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(kind: &str) -> Vec<u8> {
        encode_frame(format!("type = \"{kind}\"").as_bytes()).unwrap()
    }

    #[test]
    fn decodes_chunked_and_combined_frames() {
        let first = frame("installProgress");
        let second = frame("installFinished");
        let mut decoder = FrameDecoder::new();
        assert!(decoder.push(&first[..3]).unwrap().is_empty());
        let mut rest = first[3..].to_vec();
        rest.extend_from_slice(&second);
        let frames = decoder.push(&rest).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].message_type, "installProgress");
        assert_eq!(frames[1].message_type, "installFinished");
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn rejects_bad_lengths_and_toml() {
        let mut decoder = FrameDecoder::new();
        assert!(decoder.push(&[0, 0, 0, 0]).is_err());
        assert!(parse_message(b"value = 1").is_err());
        assert!(parse_message(b"type = \"x\"\0").is_err());
    }
}
