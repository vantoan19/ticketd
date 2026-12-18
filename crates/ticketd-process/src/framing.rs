use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

#[derive(Clone, Copy)]
pub enum Overflow {
    /// Stop at the bound. The caller abandons this stream.
    Reject,
    /// Discard the rest of an oversized line and continue at the next one.
    Drain,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    Line(Vec<u8>),
    End,
    Incomplete,
    Oversized { bytes: usize },
}

/// Retains partial bytes when the caller cancels a read to handle other work.
#[derive(Default)]
pub struct FrameBuffer {
    line: Vec<u8>,
    length: usize,
}

impl FrameBuffer {
    pub async fn read(
        &mut self,
        reader: &mut (impl AsyncBufRead + Unpin),
        limit: usize,
        overflow: Overflow,
    ) -> io::Result<Frame> {
        loop {
            let available = reader.fill_buf().await?;
            if available.is_empty() {
                return Ok(if self.length == 0 {
                    Frame::End
                } else {
                    Frame::Incomplete
                });
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let chunk_size = newline.unwrap_or(available.len());
            self.length = self.length.saturating_add(chunk_size);
            if self.length <= limit {
                self.line.extend_from_slice(&available[..chunk_size]);
            } else {
                self.line.clear();
                if matches!(overflow, Overflow::Reject) {
                    return Ok(Frame::Oversized { bytes: self.length });
                }
            }
            reader.consume(chunk_size + usize::from(newline.is_some()));
            if newline.is_some() {
                let length = std::mem::take(&mut self.length);
                return Ok(if length > limit {
                    Frame::Oversized { bytes: length }
                } else {
                    Frame::Line(std::mem::take(&mut self.line))
                });
            }
        }
    }
}
