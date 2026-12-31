use std::{
    io::{self, PipeReader, PipeWriter, Write},
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    io::AsyncWrite,
    time::{Sleep, sleep},
};
use win_pipes_sys::{PipeMode, PipeStateUpdate, set_named_pipe_handle_state};

const WRITE_CHUNK: usize = 4 * 1024;
const RETRY_DELAY: Duration = Duration::from_millis(10);

pub(in crate::source::extension) struct WindowsStdin {
    writer: Option<PipeWriter>,
    retry: Option<Pin<Box<Sleep>>>,
}

impl WindowsStdin {
    pub(in crate::source::extension) fn pipe() -> io::Result<(PipeReader, Self)> {
        let (reader, writer) = io::pipe()?;
        // Tokio ChildStdin can queue a write that outlives the approval lock.
        // Set NOWAIT only on the writer so each write commits synchronously
        // to the OS pipe while the child keeps ordinary blocking stdin.
        set_named_pipe_handle_state(
            &writer,
            &PipeStateUpdate {
                mode: Some(PipeMode::NOWAIT),
                ..PipeStateUpdate::default()
            },
        )?;
        Ok((
            reader,
            Self {
                writer: Some(writer),
                retry: None,
            },
        ))
    }
}

impl AsyncWrite for WindowsStdin {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if let Some(retry) = &mut self.retry {
            std::task::ready!(retry.as_mut().poll(cx));
            self.retry = None;
        }
        let Some(writer) = &mut self.writer else {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        };
        // A NOWAIT write larger than the pipe buffer can accept zero bytes
        // even with a reader. Offer one small chunk per approval check so
        // retrying a large frame can make progress without queuing a write.
        match writer.write(&bytes[..bytes.len().min(WRITE_CHUNK)]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            result => return Poll::Ready(result),
        }
        // There is no readiness notification for this synchronous handle.
        // A timer allows the caller to release the approval lock and cancel.
        let mut retry = Box::pin(sleep(RETRY_DELAY));
        if retry.as_mut().poll(cx).is_ready() {
            cx.waker().wake_by_ref();
        }
        self.retry = Some(retry);
        Poll::Pending
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.writer.take();
        self.retry.take();
        Poll::Ready(Ok(()))
    }
}
