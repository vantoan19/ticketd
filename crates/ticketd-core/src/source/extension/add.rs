//! Adding an extension from a person's folder: why a folder is refused before
//! anything is shown, and the one approval the app and the CLI both end in.

use std::{path::Path, sync::Mutex};

use serde::Serialize;

use super::registry::{
    ExtensionConsent, ExtensionRegistry, MANIFEST, MANIFEST_LIMIT, Manifest, PreparedExtension,
    RegisteredExtension, read_limited,
};
use crate::source::{SavedSource, SourceError};

/// What the manifest of this version of ticketd can say. A folder with anything
/// else was written for a newer ticketd.
const KNOWN_FIELDS: [&str; 6] = ["id", "version", "executable", "args", "env", "hosts"];

/// Why a folder cannot be added. Said before any consent, because nothing in
/// the folder has been run and there is nothing to approve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum FolderRefusal {
    /// The chosen path is not a folder.
    NotAFolder,
    /// There is no `ticketd-source.json` in it.
    NoManifest,
    /// Its manifest uses fields this ticketd does not know.
    NeedsNewerTicketd,
    /// The manifest is there but cannot be used; the message says what to fix.
    Invalid { message: String },
}

impl FolderRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotAFolder => "not_a_folder",
            Self::NoManifest => "no_manifest",
            Self::NeedsNewerTicketd => "needs_newer_ticketd",
            Self::Invalid { .. } => "invalid_manifest",
        }
    }
}

impl std::fmt::Display for FolderRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAFolder => write!(formatter, "This isn't a folder"),
            Self::NoManifest => write!(formatter, "This folder has no {MANIFEST}"),
            Self::NeedsNewerTicketd => write!(formatter, "It needs a newer ticketd"),
            Self::Invalid { message } => write!(formatter, "{MANIFEST} can't be used: {message}"),
        }
    }
}

impl std::error::Error for FolderRefusal {}

/// The sentence inside the error, without the prefix its kind adds.
fn message(error: &SourceError) -> String {
    match error {
        SourceError::Protocol(message) | SourceError::NotSent(message) => message.clone(),
        other => other.to_string(),
    }
}

/// Reads only the manifest: runs nothing in the folder.
pub fn check_extension_folder(path: &Path) -> Result<(), FolderRefusal> {
    if !path.is_dir() {
        return Err(FolderRefusal::NotAFolder);
    }
    if !path.join(MANIFEST).is_file() {
        return Err(FolderRefusal::NoManifest);
    }
    let invalid = |text: &str| FolderRefusal::Invalid {
        message: text.into(),
    };
    let bytes = read_limited(&path.join(MANIFEST), MANIFEST_LIMIT)
        .map_err(|_| invalid("it is too large or cannot be read"))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| invalid("it is not valid JSON"))?;
    let Some(fields) = value.as_object() else {
        return Err(invalid("it must be a JSON object"));
    };
    if fields
        .keys()
        .any(|key| !KNOWN_FIELDS.contains(&key.as_str()))
    {
        return Err(FolderRefusal::NeedsNewerTicketd);
    }
    Manifest::read(path)
        .map(drop)
        .map_err(|error| FolderRefusal::Invalid {
            message: message(&error),
        })
}

/// The command only identifies a folder. The desktop prepares and approves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionAction {
    Add,
    Link,
}

#[derive(Serialize, Clone)]
pub struct PendingConsent {
    pub token: String,
    #[serde(flatten)]
    pub consent: ExtensionConsent,
    pub saved_keys: Vec<String>,
}

enum Prepared {
    Add(Box<PreparedExtension>),
    Link(Box<super::registry::Launch>),
}

type Outcome = Result<RegisteredExtension, String>;

struct Review {
    shown: PendingConsent,
    prepared: Prepared,
    reply: Option<tokio::sync::oneshot::Sender<Outcome>>,
    keys: Vec<SavedKey>,
}

#[derive(PartialEq, Eq)]
struct SavedKey {
    id: String,
    name: String,
    revision: String,
    fields: Vec<String>,
}

fn keys_for(provider: &str, saved: &[(SavedSource, String)]) -> Vec<SavedKey> {
    saved
        .iter()
        .filter(|(source, _)| source.provider == provider && !source.secret_fields.is_empty())
        .map(|(source, revision)| SavedKey {
            id: source.id.clone(),
            name: source.name.clone(),
            revision: revision.clone(),
            fields: source.secret_fields.clone(),
        })
        .collect()
}

/// Settings and commands share one review. The token stays inside the desktop.
#[derive(Default)]
pub struct PendingExtensions {
    pending: Mutex<Option<Review>>,
}

impl PendingExtensions {
    pub fn prepare(
        &self,
        registry: &ExtensionRegistry,
        path: &Path,
        saved: &[(SavedSource, String)],
    ) -> Result<PendingConsent, AddError> {
        self.hold(registry, path, ExtensionAction::Add, saved, None)
    }

    pub fn request(
        &self,
        registry: &ExtensionRegistry,
        path: &Path,
        action: ExtensionAction,
        saved: &[(SavedSource, String)],
    ) -> Result<(String, tokio::sync::oneshot::Receiver<Outcome>), AddError> {
        let (reply, outcome) = tokio::sync::oneshot::channel();
        let shown = self.hold(registry, path, action, saved, Some(reply))?;
        Ok((shown.token, outcome))
    }

    pub fn command(&self) -> Option<PendingConsent> {
        self.slot()
            .as_ref()
            .filter(|review| review.reply.is_some())
            .map(|review| review.shown.clone())
    }

    fn hold(
        &self,
        registry: &ExtensionRegistry,
        path: &Path,
        action: ExtensionAction,
        saved: &[(SavedSource, String)],
        reply: Option<tokio::sync::oneshot::Sender<Outcome>>,
    ) -> Result<PendingConsent, AddError> {
        let busy = || {
            AddError::Source(SourceError::NotSent(
                "Finish the open ticket source request in ticketd first.".into(),
            ))
        };
        let mut slot = self.pending.try_lock().map_err(|_| busy())?;
        if slot.is_some() {
            return Err(busy());
        }
        check_extension_folder(path)?;
        let (prepared, consent) = match action {
            ExtensionAction::Add => {
                let package = registry.prepare_add(path).map_err(AddError::Source)?;
                let consent = package.consent().clone();
                (Prepared::Add(Box::new(package)), consent)
            }
            ExtensionAction::Link => {
                let launch = super::registry::Launch::load(path).map_err(AddError::Source)?;
                let consent = launch.link_consent();
                (Prepared::Link(Box::new(launch)), consent)
            }
        };
        let keys = keys_for(&consent.extension.id, saved);
        let shown = PendingConsent {
            token: uuid::Uuid::new_v4().to_string(),
            consent,
            saved_keys: keys.iter().map(|key| key.name.clone()).collect(),
        };
        *slot = Some(Review {
            shown: shown.clone(),
            prepared,
            reply,
            keys,
        });
        Ok(shown)
    }

    pub fn approve(
        &self,
        registry: &ExtensionRegistry,
        token: &str,
        saved: &[(SavedSource, String)],
    ) -> Result<RegisteredExtension, AddError> {
        // Keep rejecting competing requests until this handshake is complete.
        let mut slot = self.slot();
        let review = slot
            .take_if(|review| review.shown.token == token)
            .ok_or(AddError::Expired)?;
        let result = if review.keys != keys_for(&review.shown.consent.extension.id, saved) {
            Err(AddError::Expired)
        } else {
            match review.prepared {
                Prepared::Add(package) => registry.add(*package),
                Prepared::Link(launch) => registry.approve_link(*launch),
            }
            .map_err(AddError::Source)
        };
        drop(slot);
        if let Some(reply) = review.reply {
            let _ = reply.send(result.as_ref().cloned().map_err(ToString::to_string));
        }
        result
    }

    pub fn cancel(&self, token: &str) {
        if let Some(review) = self.slot().take_if(|review| review.shown.token == token)
            && let Some(reply) = review.reply
        {
            let _ = reply.send(Err("Ticket source request canceled.".into()));
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Review>> {
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

/// Why an add did not finish.
#[derive(Debug)]
pub enum AddError {
    Refused(FolderRefusal),
    /// The consent being approved is not the one last shown.
    Expired,
    Source(SourceError),
}

impl From<FolderRefusal> for AddError {
    fn from(refusal: FolderRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl std::fmt::Display for AddError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(refusal) => refusal.fmt(formatter),
            Self::Expired => write!(
                formatter,
                "This request is out of date. Choose the folder again"
            ),
            Self::Source(error) => write!(formatter, "{}", message(error)),
        }
    }
}

impl std::error::Error for AddError {}
