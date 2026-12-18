#![allow(clippy::unwrap_used)]

use std::future::ready;

use ticketd_process::{Frame, FrameBuffer, Overflow};
use tokio::io::{AsyncWriteExt, BufReader, duplex};

#[tokio::test]
async fn draining_an_oversize_frame_keeps_the_next_line() {
    let mut reader = BufReader::with_capacity(2, &b"oversized\nok\ntail"[..]);
    let mut frame = FrameBuffer::default();
    assert_eq!(
        frame.read(&mut reader, 4, Overflow::Drain).await.unwrap(),
        Frame::Oversized { bytes: 9 }
    );
    assert_eq!(
        frame.read(&mut reader, 4, Overflow::Drain).await.unwrap(),
        Frame::Line(b"ok".to_vec())
    );
    assert_eq!(
        frame.read(&mut reader, 4, Overflow::Drain).await.unwrap(),
        Frame::Incomplete
    );
}

#[tokio::test]
async fn canceled_read_keeps_partial_bytes_and_can_reject_without_a_newline() {
    let (mut writer, reader) = duplex(16);
    let mut reader = BufReader::new(reader);
    let mut frame = FrameBuffer::default();
    writer.write_all(b"first").await.unwrap();
    tokio::select! {
        biased;
        _ = frame.read(&mut reader, 5, Overflow::Reject) => unreachable!("line is still open"),
        () = ready(()) => {}
    }
    writer.write_all(b"!").await.unwrap();
    assert_eq!(
        frame.read(&mut reader, 5, Overflow::Reject).await.unwrap(),
        Frame::Oversized { bytes: 6 }
    );
}
