//! Documented error marks for an unsuccessful program read.

use std::time::Duration;

use rmcp::model::CallToolResult;

/// The part of a program read error callers can interpret without keeping
/// arbitrary service text from the reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFault {
    SignIn,
    NotFound,
    Refused,
    Wait { seconds: Option<u64> },
    Other,
}

impl ReadFault {
    pub fn from_result(result: &CallToolResult) -> Self {
        let said = result
            .content
            .iter()
            .find_map(|part| part.as_text().map(|part| part.text.as_str()))
            .unwrap_or_default();
        Self::from_message(said, None)
    }

    pub fn from_message(said: &str, retry_after: Option<Duration>) -> Self {
        let mark = said
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .map(|(mark, _)| mark);
        match mark {
            Some("sign in") => Self::SignIn,
            Some("not found") => Self::NotFound,
            Some("refused") => Self::Refused,
            Some(mark) if mark.starts_with("wait ") => Self::Wait {
                seconds: mark
                    .strip_prefix("wait ")
                    .and_then(|seconds| seconds.parse().ok()),
            },
            _ => match retry_after {
                Some(wait) => Self::Wait {
                    seconds: Some(wait.as_secs()),
                },
                None => Self::Other,
            },
        }
    }
}
