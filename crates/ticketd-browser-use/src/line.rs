//! ticketd's line to Chromium: JSON messages over two pipes, each ended by a zero byte.
//! Everything that speaks to the browser goes through here, so there is one writer.

use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
};

/// Larger than any picture of a page.
const LIMIT: usize = 64 << 20;

/// Gets the whole answer, or `None` when the browser went away first.
type Reply = Box<dyn FnOnce(Option<Value>) + Send>;
type Listener = Arc<dyn Fn(&Value) + Send + Sync>;

#[derive(Clone)]
pub struct Line {
    state: Arc<Mutex<State>>,
    gone: watch::Receiver<bool>,
}

#[derive(Default)]
struct State {
    /// `None` once the browser is gone.
    writer: Option<mpsc::UnboundedSender<Vec<u8>>>,
    last: u64,
    waiting: HashMap<u64, Reply>,
    listeners: HashMap<u64, Listener>,
}

#[derive(Debug)]
pub enum LineError {
    Gone,
    /// The browser answered with an error.
    Refused(String),
}

impl std::fmt::Display for LineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gone => f.write_str("the browser is gone"),
            Self::Refused(message) => write!(f, "the browser refused: {message}"),
        }
    }
}

impl std::error::Error for LineError {}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Line {
    pub fn new(
        read: impl AsyncRead + Send + Unpin + 'static,
        mut write: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        let (writer, mut messages) = mpsc::unbounded_channel::<Vec<u8>>();
        let (ended, gone) = watch::channel(false);
        let state = Arc::new(Mutex::new(State {
            writer: Some(writer),
            ..State::default()
        }));
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if write.write_all(&message).await.is_err() {
                    break;
                }
            }
        });
        let shared = state.clone();
        tokio::spawn(async move {
            if let Err(error) = receive(&shared, read).await {
                tracing::warn!(%error, "the line to the browser failed");
            }
            let waiting = {
                let mut state = lock(&shared);
                state.writer = None;
                state.listeners.clear();
                std::mem::take(&mut state.waiting)
            };
            for reply in waiting.into_values() {
                reply(None);
            }
            let _ = ended.send(true);
        });
        Self { state, gone }
    }

    /// Sends one command without waiting. `reply` runs in the order in which the browser speaks,
    /// between the events that came before and after. It doesn't run if this returns an error.
    pub fn send(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        reply: impl FnOnce(Option<Value>) + Send + 'static,
    ) -> Result<(), LineError> {
        let mut state = lock(&self.state);
        state.last += 1;
        let id = state.last;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        let writer = state.writer.as_ref().ok_or(LineError::Gone)?;
        writer.send(bytes).map_err(|_| LineError::Gone)?;
        state.waiting.insert(id, Box::new(reply));
        Ok(())
    }

    pub async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, LineError> {
        let (answer, answered) = oneshot::channel();
        self.send(session, method, params, move |message| {
            let _ = answer.send(message);
        })?;
        let mut message = answered.await.ok().flatten().ok_or(LineError::Gone)?;
        match message.get("error") {
            Some(error) => Err(LineError::Refused(
                error["message"].as_str().unwrap_or_default().to_owned(),
            )),
            None => Ok(message["result"].take()),
        }
    }

    /// Hears every event until [`Line::forget`].
    pub fn listen(&self, listener: impl Fn(&Value) + Send + Sync + 'static) -> u64 {
        let mut state = lock(&self.state);
        state.last += 1;
        let id = state.last;
        state.listeners.insert(id, Arc::new(listener));
        id
    }

    pub fn forget(&self, listener: u64) {
        lock(&self.state).listeners.remove(&listener);
    }

    /// Returns when the browser is gone.
    pub async fn gone(&self) {
        let _ = self.gone.clone().wait_for(|gone| *gone).await;
    }
}

async fn receive(state: &Mutex<State>, read: impl AsyncRead + Unpin) -> io::Result<()> {
    let mut read = BufReader::new(read);
    let mut message = Vec::new();
    loop {
        let available = read.fill_buf().await?;
        if available.is_empty() {
            return Ok(());
        }
        let end = available.iter().position(|byte| *byte == 0);
        let part = &available[..end.unwrap_or(available.len())];
        if message.len() + part.len() > LIMIT {
            return Err(io::Error::other("a message of the browser is too large"));
        }
        message.extend_from_slice(part);
        let used = part.len() + usize::from(end.is_some());
        read.consume(used);
        if end.is_none() {
            continue;
        }
        let parsed: Value = serde_json::from_slice(&message)?;
        message.clear();
        match parsed["id"].as_u64() {
            Some(id) => {
                let reply = lock(state).waiting.remove(&id);
                if let Some(reply) = reply {
                    reply(Some(parsed));
                }
            }
            None => {
                let listeners: Vec<_> = lock(state).listeners.values().cloned().collect();
                for listener in listeners {
                    listener(&parsed);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, duplex};

    async fn command(browser: &mut (impl AsyncRead + Unpin)) -> Value {
        let mut bytes = Vec::new();
        loop {
            match browser.read_u8().await.unwrap() {
                0 => return serde_json::from_slice(&bytes).unwrap(),
                byte => bytes.push(byte),
            }
        }
    }

    #[tokio::test]
    async fn answers_reach_their_caller_and_a_lost_browser_reaches_everyone() {
        let (ours, theirs) = duplex(1024);
        let (read, write) = tokio::io::split(ours);
        let (mut hears, mut says) = tokio::io::split(theirs);
        let line = Line::new(read, write);

        let first = tokio::spawn({
            let line = line.clone();
            async move { line.call(None, "A.a", json!({})).await }
        });
        let id = command(&mut hears).await["id"].clone();
        says.write_all(format!("{}\0", json!({"id": id, "result": 7})).as_bytes())
            .await
            .unwrap();
        assert_eq!(first.await.unwrap().unwrap(), json!(7));

        let waiting = tokio::spawn({
            let line = line.clone();
            async move { line.call(None, "B.b", json!({})).await }
        });
        command(&mut hears).await;
        drop(says);
        drop(hears);
        assert!(matches!(waiting.await.unwrap(), Err(LineError::Gone)));
        line.gone().await;
        assert!(matches!(
            line.call(None, "C.c", json!({})).await,
            Err(LineError::Gone)
        ));
    }
}
