//! The internal interface between the engine and ticket sources.
//!
//! An adapter translates one provider's operations into the neutral types
//! below. It never touches the workspace database: ticketd's engine decides
//! when to call it, and ticketd's workflows persist whatever it returns.
//!
//! Only the wire contract with out-of-process extensions is versioned.

use std::{error::Error, io, ops::Deref, sync::Arc};

use super::SignInGuidance;
use super::schema::{ChoiceOption, ConfigValues, FieldIssue};
pub use ticketd_source_sdk::{
    CONTRACT_VERSION, Capability, ConnectionCheck, ConnectionInfo,
    ConnectorDescriptor as SourceDescriptor, Conversation, DerivedConfiguration, DestinationRules,
    DestinationValidation, DiscoveryPage, ErrorClass, ExternalComment, ExternalEvent,
    ExternalEventKind, ExternalIdentity, ExternalIssue, ExternalRef, ExternalState,
    PublicationCandidates, PublicationSearch, PublishRequest, SkippedPartition, StateCategory,
    Surface,
};

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{0}")]
    Unauthenticated(String),
    #[error("{message}")]
    SignIn {
        message: String,
        guidance: Box<SignInGuidance>,
    },
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{}", rate_limit_message(*.retry_after_secs))]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("{0}")]
    Unavailable(String),
    /// A host-side approval or shutdown outcome, outside the provider contract.
    #[doc(hidden)]
    #[error("{message}{}", shutdown_recovery(.source.as_deref()))]
    ExtensionLifecycle {
        failure: ExtensionLifecycleFailure,
        message: String,
        #[source]
        source: Option<ShutdownCause>,
    },
    /// A process extension failed after dispatch without evidence about creation.
    #[doc(hidden)]
    #[error(transparent)]
    PublicationUnconfirmed(Box<SourceError>),
    /// Publication was withheld before dispatch due to a local or account check.
    #[doc(hidden)]
    #[error(transparent)]
    PublicationNotSent(Box<SourceError>),
    /// The program confirmed creation, but its reply contained a key.
    #[doc(hidden)]
    #[error(
        "The tracker created the issue. ticketd withheld its reply because it contained a key. Find the issue in the tracker and attach it to this ticket"
    )]
    PublicationConfirmedWithheld,
    #[error("the source extension crashed five times in three minutes. Retry to restart it")]
    ExtensionCrashLimit,
    #[error("the source extension timed out three times in a row. Retry to restart it")]
    ExtensionTimeoutLimit,
    #[error("source refresh canceled")]
    RefreshCanceled,
    /// The request never left this machine (no DNS answer, connection refused),
    /// so the provider certainly did not act on it. Reads as unavailable
    /// everywhere else, but a failed `publish` with it proves nothing was created.
    #[error("{0}")]
    NotSent(String),
    /// Preparing the extension process failed before a request could be sent.
    #[doc(hidden)]
    #[error("{context}: {source}")]
    ExtensionStart {
        context: &'static str,
        #[source]
        source: io::Error,
    },
    /// The provider answered and refused the request itself (for GitHub, a
    /// validation failure or a repository with issues disabled). Unlike
    /// [`Self::Unavailable`] and [`Self::Protocol`], nothing was created.
    #[error("{0}")]
    Rejected(String),
    #[error("unexpected response from the source: {0}")]
    Protocol(String),
    #[error("this source does not support {0}")]
    Unsupported(&'static str),
    #[error("invalid source configuration: {}", describe_issues(.0))]
    InvalidConfiguration(Vec<FieldIssue>),
    #[error("no source named '{0}' is available")]
    UnknownProvider(String),
    #[error(
        "source '{provider}' speaks connector contract {found}, but ticketd supports {CONTRACT_VERSION}"
    )]
    IncompatibleContract { provider: String, found: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionLifecycleFailure {
    ApprovalRetired,
    ShutdownUnconfirmed,
    RegistrationChanged,
}

impl ExtensionLifecycleFailure {
    pub fn desktop_code(self) -> &'static str {
        match self {
            Self::ApprovalRetired => "extension_approval_retired",
            Self::ShutdownUnconfirmed => "extension_shutdown_unconfirmed",
            Self::RegistrationChanged => "extension_registration_changed",
        }
    }

    pub(crate) fn is_desktop_code(code: &str) -> bool {
        [
            Self::ApprovalRetired,
            Self::ShutdownUnconfirmed,
            Self::RegistrationChanged,
        ]
        .into_iter()
        .any(|failure| failure.desktop_code() == code)
    }
}

/// Share the host's recorded failure while exposing the underlying error
/// through `Error::source` via dereferencing.
#[doc(hidden)]
#[derive(Debug)]
pub struct ShutdownCause(Arc<dyn Error + Send + Sync>);

impl Deref for ShutdownCause {
    type Target = dyn Error + Send + Sync;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}

fn shutdown_recovery(cause: Option<&(dyn Error + Send + Sync)>) -> String {
    cause.map_or_else(String::new, |cause| {
        format!(" ({cause}). Quit and restart ticketd before retrying")
    })
}

/// The kinds of failure ticketd records for a source or a ticket, with the one
/// definition of what each means for availability and scheduling. Stored codes
/// are these names; the SQL that counts unavailable tickets is generated from
/// [`Self::is_unavailable`], so Rust and SQL cannot disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureCode {
    Unauthenticated,
    Forbidden,
    NotFound,
    RateLimited,
    Unavailable,
    ExtensionCrashLimit,
    ExtensionTimeoutLimit,
    RefreshCanceled,
    Rejected,
    Protocol,
    Unsupported,
    InvalidConfiguration,
    UnknownProvider,
    IncompatibleContract,
    NotConfigured,
}

impl FailureCode {
    pub(crate) const ALL: [Self; 15] = [
        Self::Unauthenticated,
        Self::Forbidden,
        Self::NotFound,
        Self::RateLimited,
        Self::Unavailable,
        Self::ExtensionCrashLimit,
        Self::ExtensionTimeoutLimit,
        Self::RefreshCanceled,
        Self::Rejected,
        Self::Protocol,
        Self::Unsupported,
        Self::InvalidConfiguration,
        Self::UnknownProvider,
        Self::IncompatibleContract,
        Self::NotConfigured,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::ExtensionCrashLimit => "extension_crash_limit",
            Self::ExtensionTimeoutLimit => "extension_timeout_limit",
            Self::RefreshCanceled => "refresh_canceled",
            Self::Rejected => "rejected",
            Self::Protocol => "protocol",
            Self::Unsupported => "unsupported",
            Self::InvalidConfiguration => "invalid_configuration",
            Self::UnknownProvider => "unknown_provider",
            Self::IncompatibleContract => "incompatible_contract",
            Self::NotConfigured => "not_configured",
        }
    }

    pub(crate) fn class(self) -> ErrorClass {
        match self {
            Self::Unauthenticated | Self::Forbidden => ErrorClass::Auth,
            Self::NotFound
            | Self::Rejected
            | Self::InvalidConfiguration
            | Self::UnknownProvider
            | Self::NotConfigured => ErrorClass::Config,
            Self::RateLimited
            | Self::Unavailable
            | Self::ExtensionCrashLimit
            | Self::ExtensionTimeoutLimit
            | Self::RefreshCanceled => ErrorClass::Transient,
            Self::Protocol | Self::Unsupported | Self::IncompatibleContract => ErrorClass::System,
        }
    }

    pub(crate) fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.as_str() == code)
    }

    /// After this failure an externally owned ticket reads Source unavailable:
    /// the source cannot be reached, rejected the credential, denied access, no
    /// longer has the issue, answered with something unusable, or is not
    /// configured. A rate limit is delayed, not unavailable.
    pub(crate) fn is_unavailable(self) -> bool {
        match self {
            Self::Unavailable
            | Self::ExtensionCrashLimit
            | Self::ExtensionTimeoutLimit
            | Self::Unauthenticated
            | Self::Forbidden
            | Self::NotFound
            | Self::Protocol
            | Self::UnknownProvider
            | Self::NotConfigured => true,
            Self::RefreshCanceled
            | Self::RateLimited
            | Self::Rejected
            | Self::Unsupported
            | Self::InvalidConfiguration
            | Self::IncompatibleContract => false,
        }
    }

    /// The failure says the source as a whole cannot be read right now, so asking
    /// again for other tickets would only repeat it, and a scheduler should back
    /// off. A single issue that is gone, denied or unreadable says nothing about
    /// the others.
    pub(crate) fn interrupts_source(self) -> bool {
        match self {
            Self::Unavailable
            | Self::ExtensionCrashLimit
            | Self::ExtensionTimeoutLimit
            | Self::RateLimited
            | Self::Unauthenticated => true,
            Self::RefreshCanceled
            | Self::Forbidden
            | Self::NotFound
            | Self::Rejected
            | Self::Protocol
            | Self::Unsupported
            | Self::InvalidConfiguration
            | Self::UnknownProvider
            | Self::IncompatibleContract
            | Self::NotConfigured => false,
        }
    }
}

impl SourceError {
    pub(crate) fn failure_code(&self) -> FailureCode {
        match self {
            Self::PublicationUnconfirmed(error) | Self::PublicationNotSent(error) => {
                error.failure_code()
            }
            Self::Unauthenticated(_) | Self::SignIn { .. } => FailureCode::Unauthenticated,
            Self::Forbidden(_) => FailureCode::Forbidden,
            Self::NotFound(_) => FailureCode::NotFound,
            Self::RateLimited { .. } => FailureCode::RateLimited,
            Self::Unavailable(_)
            | Self::NotSent(_)
            | Self::ExtensionStart { .. }
            | Self::ExtensionLifecycle { .. } => FailureCode::Unavailable,
            Self::ExtensionCrashLimit => FailureCode::ExtensionCrashLimit,
            Self::ExtensionTimeoutLimit => FailureCode::ExtensionTimeoutLimit,
            Self::RefreshCanceled => FailureCode::RefreshCanceled,
            Self::Rejected(_) => FailureCode::Rejected,
            Self::Protocol(_) | Self::PublicationConfirmedWithheld => FailureCode::Protocol,
            Self::Unsupported(_) => FailureCode::Unsupported,
            Self::InvalidConfiguration(_) => FailureCode::InvalidConfiguration,
            Self::UnknownProvider(_) => FailureCode::UnknownProvider,
            Self::IncompatibleContract { .. } => FailureCode::IncompatibleContract,
        }
    }

    pub fn class(&self) -> ErrorClass {
        self.failure_code().class()
    }

    /// Records an internal diagnostic without adding it to the error returned
    /// to the workflow. The adapter must omit credentials and record content.
    pub fn with_detail(self, detail: impl std::fmt::Display) -> Self {
        tracing::debug!(
            error_kind = self.code(),
            error_class = self.class().as_str(),
            error_detail = %detail,
            "source operation failed"
        );
        self
    }

    /// A stable machine-readable kind, so clients can branch without parsing
    /// messages.
    pub fn code(&self) -> &'static str {
        self.failure_code().as_str()
    }

    /// Desktop presentation distinguishes host lifecycle outcomes from transport failures.
    pub fn desktop_code(&self) -> &'static str {
        self.lifecycle_failure()
            .map_or_else(|| self.code(), ExtensionLifecycleFailure::desktop_code)
    }

    pub(crate) fn lifecycle_failure(&self) -> Option<ExtensionLifecycleFailure> {
        match self {
            Self::ExtensionLifecycle { failure, .. } => Some(*failure),
            Self::Unauthenticated(_)
            | Self::SignIn { .. }
            | Self::Forbidden(_)
            | Self::NotFound(_)
            | Self::RateLimited { .. }
            | Self::Unavailable(_)
            | Self::PublicationUnconfirmed(_)
            | Self::PublicationNotSent(_)
            | Self::PublicationConfirmedWithheld
            | Self::ExtensionCrashLimit
            | Self::ExtensionTimeoutLimit
            | Self::RefreshCanceled
            | Self::NotSent(_)
            | Self::ExtensionStart { .. }
            | Self::Rejected(_)
            | Self::Protocol(_)
            | Self::Unsupported(_)
            | Self::InvalidConfiguration(_)
            | Self::UnknownProvider(_)
            | Self::IncompatibleContract { .. } => None,
        }
    }

    pub(crate) fn shutdown_unconfirmed(
        failure: ExtensionLifecycleFailure,
        context: impl std::fmt::Display,
        source: Arc<impl Error + Send + Sync + 'static>,
    ) -> Self {
        Self::ExtensionLifecycle {
            failure,
            message: context.to_string(),
            source: Some(ShutdownCause(source)),
        }
    }

    /// Whether a failed `publish` proves the provider created nothing.
    ///
    /// True only when the provider answered and refused, or the request was
    /// never sent. A timeout, dropped connection, server error or unreadable
    /// answer proves nothing: the issue may exist, so those return false and the
    /// publication stays unresolved until someone can look.
    pub fn ruled_out_creation(&self) -> bool {
        match self {
            Self::Unauthenticated(_)
            | Self::SignIn { .. }
            | Self::Forbidden(_)
            | Self::NotFound(_)
            | Self::RateLimited { .. }
            | Self::Rejected(_)
            | Self::NotSent(_)
            | Self::PublicationNotSent(_)
            | Self::ExtensionStart { .. }
            | Self::ExtensionCrashLimit
            | Self::ExtensionTimeoutLimit
            | Self::Unsupported(_)
            | Self::InvalidConfiguration(_)
            | Self::UnknownProvider(_)
            | Self::IncompatibleContract { .. } => true,
            Self::ExtensionLifecycle { failure, .. } => match failure {
                ExtensionLifecycleFailure::ApprovalRetired
                | ExtensionLifecycleFailure::ShutdownUnconfirmed => true,
                ExtensionLifecycleFailure::RegistrationChanged => false,
            },
            Self::PublicationUnconfirmed(_)
            | Self::PublicationConfirmedWithheld
            | Self::Unavailable(_)
            | Self::Protocol(_)
            | Self::RefreshCanceled => false,
        }
    }

    /// Adds adapter guidance at the engine boundary so all callers can format
    /// a credential error for their own surface.
    pub(crate) fn with_sign_in(self, guidance: impl FnOnce() -> SignInGuidance) -> Self {
        match self {
            Self::Unauthenticated(message) => Self::SignIn {
                message,
                guidance: Box::new(guidance()),
            },
            Self::PublicationUnconfirmed(error) => {
                Self::PublicationUnconfirmed(Box::new(error.with_sign_in(guidance)))
            }
            Self::PublicationNotSent(error) => {
                Self::PublicationNotSent(Box::new(error.with_sign_in(guidance)))
            }
            other => other,
        }
    }

    /// The message with the guidance that fits `surface`.
    pub fn message_for(&self, surface: Surface) -> String {
        match self {
            Self::SignIn { guidance, .. } => guidance
                .hint(surface)
                .map_or_else(|| self.to_string(), |hint| format!("{self} {hint}")),
            Self::PublicationUnconfirmed(error) | Self::PublicationNotSent(error) => {
                error.message_for(surface)
            }
            other => other.to_string(),
        }
    }

    /// Field-level problems, when the failure is about configuration values.
    pub fn issues(&self) -> &[FieldIssue] {
        match self {
            Self::InvalidConfiguration(issues) => issues,
            Self::PublicationUnconfirmed(error) | Self::PublicationNotSent(error) => error.issues(),
            _ => &[],
        }
    }
}

fn rate_limit_message(retry_after_secs: Option<u64>) -> String {
    match retry_after_secs {
        Some(seconds) => {
            format!("the source is rate limiting requests; retry in {seconds} seconds")
        }
        None => "the source is rate limiting requests; retry later".into(),
    }
}

fn describe_issues(issues: &[FieldIssue]) -> String {
    issues
        .iter()
        .map(|issue| match &issue.field {
            Some(field) => format!("{field} {}", issue.message),
            None => issue.message.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The latest issue and the reference a built-in adapter proved it moved from.
#[doc(hidden)]
pub struct FetchedIssue {
    pub(crate) issue: ExternalIssue,
    pub(crate) transferred_from: Option<ExternalRef>,
}

impl From<ExternalIssue> for FetchedIssue {
    fn from(issue: ExternalIssue) -> Self {
        Self {
            issue,
            transferred_from: None,
        }
    }
}

/// The questions ticketd asks a tracker. Only facts are known offline.
/// The engine owns forms, keys, paging, identity checks and publication attempts.
pub trait TicketSource: Send + Sync {
    fn facts(&self, settings: &ConfigValues) -> Facts;

    /// When saving or previewing, also check the complete form and report field errors.
    fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError>;

    fn choices(
        &self,
        by: Asking<'_>,
        field: &str,
        typed: &str,
    ) -> Result<Vec<ChoiceOption>, SourceError>;

    /// One page across all selected destinations.
    fn list(
        &self,
        by: Asking<'_>,
        page: Option<&str>,
        size: usize,
    ) -> Result<DiscoveryPage, SourceError>;

    fn get(&self, by: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError>;

    /// Read lazily in request order so cancellation can stop between issues.
    fn conversations<'a>(
        &'a self,
        _by: Asking<'a>,
        of: &'a [&'a ExternalRef],
    ) -> Conversations<'a> {
        Box::new(of.iter().map(|_| Err(SourceError::Unsupported("comments"))))
    }

    /// Send once. Only a proven refusal may rule out creation.
    fn create(&self, _by: Asking<'_>, _new: New<'_>) -> Result<ExternalIssue, SourceError> {
        Err(SourceError::Unsupported("publishing"))
    }

    fn recent(
        &self,
        _by: Asking<'_>,
        _lost: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        Err(SourceError::Unsupported("publishing"))
    }
}

pub type Conversations<'a> = Box<dyn Iterator<Item = Result<Conversation, SourceError>> + 'a>;

pub struct Facts {
    pub description: super::SourceDescription,
    /// Empty for the public site. None if unknown.
    pub site: Option<String>,
    /// Destinations name repositories on this host, ignoring case.
    pub repository_host: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Asking<'a> {
    pub connection: &'a super::SourceConnection,
    /// May differ from the connection, e.g. when checking a saved GitHub login.
    pub settings: &'a ConfigValues,
    pub refresh: Option<&'a super::RefreshControl>,
    pub(super) publication_preflight: Option<&'a super::publication::PublicationSend>,
    pub(super) github: &'a super::github::Workflow,
}

#[derive(Clone, Copy)]
pub enum Which<'a> {
    Known(&'a ExternalRef),
    Named { place: &'a str, text: &'a str },
}

#[derive(Clone, Copy)]
pub struct New<'a> {
    pub request: &'a PublishRequest,
    /// The durable publication attempt ID.
    pub once: &'a str,
    pub until: Option<std::time::Instant>,
    pub(super) fence: Option<&'a super::publication::PublicationFence>,
}

pub(super) fn check_publication_deadline(
    deadline: Option<std::time::Instant>,
) -> Result<(), SourceError> {
    if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
        return Err(SourceError::NotSent(
            "the publication's time to send expired".into(),
        ));
    }
    Ok(())
}
