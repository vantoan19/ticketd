//! Sending is the approval: the message is saved with the handover, and the Chat host
//! takes every step after that from the saved row. It goes by itself once, unless
//! something on the row says it has to wait for the person.

use chrono::SecondsFormat;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    BeginHandover, BriefEdit, ChatHandover, ContinueHandover, HandoverAccess,
    HandoverAccountBinding, HandoverBrief, HandoverDesktopAccess, HandoverPhase, HandoverReview,
    HandoverTiming, HandoverTo, PartVersion,
    access::{TERMINAL_ACCESS_UNAVAILABLE, TERMINALS_PART},
    account, brief, draft, kinds,
    review::{fingerprint, pending, workflow_guide_section},
};
use crate::chats::{
    ChatAttachmentContent, ChatLink, CodexAccount, QUEUED_CHAT_INPUT, add_links, invalid,
    journal::workspace_generation, log, name, read_chat, trim,
};
use crate::{ContextSection, ContextSectionKind, Error, Workspace};

/// Why an open handover waits for the person instead of going on by itself.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverWait {
    /// The person's own Stop.
    Stopped,
    /// The outgoing Turn ended failed or without a recorded result.
    Failed,
    /// The same, at a usage limit.
    Limit,
    /// ticketd was closed meanwhile.
    Reopened,
    SignIn,
    Folder,
    /// Something the person agreed to differs.
    Changed,
    /// The destination account needs a fresh review in the composer.
    AccountReview,
    /// The task or the destination is no longer there.
    Gone,
    /// The destination didn't start or refused the message.
    Refused,
}

/// A new handover with the message that approves it.
#[derive(Debug, Clone)]
pub struct SendHandover {
    pub begin: BeginHandover,
    pub text: String,
    pub files: Vec<ChatAttachmentContent>,
    /// Explicit record links from the message, including quotes.
    pub links: Vec<ChatLink>,
    /// Review section IDs to leave out.
    pub left_out: Vec<String>,
    /// Changes to the excerpts, replayed in order.
    pub edits: Vec<BriefEdit>,
    /// The destination's sign-in, when it isn't the Chat's own.
    pub account: Option<CodexAccount>,
    /// Observed access information to retain for the person reading the history.
    pub desktop_access: HandoverDesktopAccess,
}

/// What a destination would get for a handover that does not exist yet.
#[derive(Debug, Clone)]
pub struct HandoverPreview {
    pub review: HandoverReview,
    pub brief: HandoverBrief,
    pub access: HandoverAccess,
}

/// A cancelled handover's message, for the person to edit.
#[derive(Debug, Clone)]
pub struct TakenBack {
    pub chat_id: String,
    pub to: HandoverTo,
    pub text: String,
    pub files: Vec<ChatAttachmentContent>,
    pub left_out: Vec<String>,
    pub edits: Vec<BriefEdit>,
}

/// The ID of the row a preview holds for a moment.
const PREVIEW: &str = "preview";

/// The newest Turn that has ended.
pub(super) fn ended_turn(connection: &Connection, chat_id: &str) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(MAX(position), 0) FROM chat_turns
             WHERE chat_id = ?1 AND state <> 'active'",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

/// The wait that the outgoing side's end asks for, when the message was to go after
/// the Turn. Only a Turn that ended after the message was sent counts.
pub(super) fn end_wait(
    connection: &Connection,
    handover: &ChatHandover,
) -> Result<Option<HandoverWait>, Error> {
    if handover.timing != HandoverTiming::AfterTurn {
        return Ok(None);
    }
    let newest: Option<(String, Option<String>, Option<String>)> = connection
        .prepare_cached(
            "SELECT state, problem, ending FROM chat_turns
             WHERE chat_id = ?1 AND state <> 'active'
                 AND position > (SELECT since_turn FROM chat_handovers WHERE id = ?2)
             ORDER BY position DESC LIMIT 1",
        )?
        .query_row([&handover.chat_id, &handover.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    // Quit may leave the Turn interrupted or its outcome unknown, depending on
    // whether the Harness reported its end. The persisted ending tells why.
    Ok(newest.and_then(|(state, problem, ending)| {
        if ending.as_deref() == Some("stopped_by_ticketd:quit") {
            return Some(HandoverWait::Reopened);
        }
        match state.as_str() {
            "completed" => None,
            // Older records may only carry the interruption state.
            "interrupted" => Some(HandoverWait::Stopped),
            "failed" if problem.as_deref() == Some("quota_exhausted") => Some(HandoverWait::Limit),
            _ => Some(HandoverWait::Failed),
        }
    }))
}

/// Makes the row wait. A Stop says more than any other reason; otherwise the first
/// one stands. Nothing changes once the message has been tried.
pub(super) fn hold(
    connection: &Connection,
    handover_id: &str,
    why: HandoverWait,
    sentence: Option<&str>,
) -> Result<bool, Error> {
    let changed = connection.execute(
        "UPDATE chat_handovers SET waits = ?2, refusal = ?3
         WHERE id = ?1 AND settled_at IS NULL
             AND phase IN ('waiting', 'review', 'starting')
             AND (attempt_id IS NULL OR (phase = 'starting' AND ?2 = 'stopped'))
             AND (waits IS NULL OR (?2 = 'stopped' AND waits NOT IN ('stopped', 'account_review')))",
        params![handover_id, name(why)?, sentence],
    )?;
    Ok(changed > 0)
}

/// What the words, files and choices of a repeated request must match.
fn sent_fingerprints(request: &SendHandover) -> Result<(String, Option<String>), Error> {
    let files = request
        .files
        .iter()
        .map(|file| Ok((file.name(), file.media_type(), fingerprint(&file.bytes())?)))
        .collect::<Result<Vec<_>, Error>>()?;
    let begin = &request.begin;
    let contents = (&request.text, &files, &request.left_out, &request.edits);
    let selection = (
        &begin.chat_id,
        &begin.to,
        begin.timing,
        &begin.cancel_restart,
        contents,
    );
    if !request.links.is_empty() {
        return Ok((
            format!("v3:{}", fingerprint(&(selection, &request.links))?),
            None,
        ));
    }
    let sent = fingerprint(&selection)?;
    // Earlier sends recorded these fields separately and used the resolved account.
    let legacy = fingerprint(&(
        &request.text,
        files,
        &request.left_out,
        &request.edits,
        request
            .account
            .as_ref()
            .map(|account| account.id.to_string()),
    ))?;
    Ok((format!("v2:{sent}"), Some(legacy)))
}

pub(super) fn require_words(word: &str, text: &str, files: bool) -> Result<(), Error> {
    let text = text.trim_start();
    if text.starts_with('/') || text.starts_with('!') {
        return Err(invalid(format!(
            "A {word} cannot start with a command. Write what should happen next."
        )));
    }
    if text.is_empty() && !files {
        return Err(invalid("Write what should happen next."));
    }
    Ok(())
}

impl Workspace {
    /// Saves the words, files and choices with the hold, in one write. Nothing is saved
    /// when it is refused. Repeating the request returns the row.
    pub fn send_chat_handover(&mut self, request: &SendHandover) -> Result<ChatHandover, Error> {
        self.send_chat_handover_for_harness(request, None)
            .map(|(handover, _)| handover)
    }

    /// Saves a handover after the host has checked the destination Harness.
    /// The second result says whether a new hold was saved.
    pub fn send_chat_handover_for_harness(
        &mut self,
        request: &SendHandover,
        expected_harness: Option<&str>,
    ) -> Result<(ChatHandover, bool), Error> {
        self.send_chat_handover_with_account_binding(request, expected_harness, None)
    }

    pub fn send_chat_handover_with_account_binding(
        &mut self,
        request: &SendHandover,
        expected_harness: Option<&str>,
        binding: Option<&HandoverAccountBinding>,
    ) -> Result<(ChatHandover, bool), Error> {
        require_words("handoff", &request.text, !request.files.is_empty())?;
        let (sent, legacy) = sent_fingerprints(request)?;
        self.in_immediate_write(|workspace| {
            if let Some(saved) = super::read_one(
                &workspace.connection,
                "request_id = ?1",
                [&request.begin.request_id],
            )? {
                let earlier: Option<String> = workspace.connection.query_row(
                    "SELECT sent FROM chat_handovers WHERE id = ?1",
                    [&saved.id],
                    |row| row.get(0),
                )?;
                return match earlier.as_deref() {
                    Some(earlier) if earlier == sent => Ok((saved, false)),
                    Some(earlier) if Some(earlier) == legacy.as_deref() => workspace
                        .hold_chat(&request.begin, None, false)
                        .map(|saved| (saved, false)),
                    _ => Err(Error::RequestConflict(request.begin.request_id.clone())),
                };
            }
            let handover = workspace.hold_chat(&request.begin, None, false)?;
            if expected_harness.is_some_and(|harness| handover.to.harness != harness) {
                return Err(Error::HandoverWaits {
                    why: HandoverWait::Changed,
                    message: "The destination Harness changed. Review it and send again.".into(),
                });
            }
            let id = handover.id.as_str();
            workspace.change_brief(&handover, &request.edits)?;
            if !request.links.is_empty() {
                add_links(&workspace.connection, &handover.chat_id, &request.links)?;
            }
            let limit = crate::attachments::upload_limit(&workspace.connection)?;
            for (position, file) in request.files.iter().enumerate() {
                file.ensure_fits(limit)?;
                workspace.connection.execute(
                    "INSERT INTO chat_handover_files
                         (id, handover_id, chat_id, position, name, media_type, bytes)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        Uuid::new_v4().to_string(),
                        id,
                        handover.chat_id,
                        position,
                        file.name(),
                        file.media_type(),
                        file.bytes()
                    ],
                )?;
            }
            // Sending cancels the planned restart the person agreed to lose.
            workspace.connection.execute(
                "UPDATE chat_handovers SET draft = ?2, left_out = ?3, sign_in = ?4, sent = ?5,
                     continue_at = NULL
                 WHERE id = ?1",
                params![
                    id,
                    request.text,
                    serde_json::to_string(&request.left_out)?,
                    request
                        .account
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    sent,
                ],
            )?;
            let handover = pending(workspace, id)?;
            let checked = workspace.checked(
                &handover,
                &request.text,
                &request.left_out,
                request.account.as_ref(),
            )?;
            let checked = checked.map_err(|(_, message)| invalid(message))?;
            let agreed =
                workspace.agreed_parts_for(&handover, &checked.review, &handover.left_out)?;
            if let Some(binding) = binding {
                account::save_binding(&workspace.connection, id, binding)?;
            }
            save_agreement(&workspace.connection, id, &agreed)?;
            workspace.save_handover_access(&handover, request.desktop_access.clone())?;
            Ok((pending(workspace, id)?, true))
        })
    }

    /// Whether a handover was already saved for this request, open or settled: a
    /// repeated Send is then answered with it and not judged again.
    pub fn chat_handover_requested(&self, request_id: &str) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(super::read_one(connection, "request_id = ?1", [request_id])?.is_some())
        })
    }

    /// What the destination would get. Saves nothing: it holds the Chat and changes the
    /// excerpts exactly as a send would, reads the review, and always rolls back. So it
    /// is the code that sends, and it works while a Turn runs.
    pub fn preview_chat_handover(
        &mut self,
        chat_id: &str,
        to: &HandoverTo,
        edits: &[BriefEdit],
        text: &str,
        links: &[ChatLink],
    ) -> Result<HandoverPreview, Error> {
        let mut preview = None;
        let rolled_back = self.in_immediate_write(|workspace| {
            let request = BeginHandover {
                request_id: PREVIEW.to_owned(),
                chat_id: chat_id.to_owned(),
                to: to.clone(),
                timing: HandoverTiming::AfterTurn,
                cancel_restart: read_chat(&workspace.connection, chat_id)?.continue_at,
            };
            // A kind of Chat or a destination that is refused is named in the review.
            let handover = workspace.hold_chat(&request, Some(PREVIEW), true)?;
            workspace.change_brief(&handover, edits)?;
            if !links.is_empty() {
                add_links(&workspace.connection, chat_id, links)?;
            }
            let chat = read_chat(&workspace.connection, chat_id)?;
            preview = Some(HandoverPreview {
                review: workspace.review_of(&handover, text)?,
                brief: workspace.brief(&handover.id)?,
                access: workspace.access_of(&chat)?,
            });
            Err::<(), _>(invalid("a preview is never saved"))
        });
        match (preview, rolled_back) {
            (Some(preview), _) => Ok(preview),
            (None, Err(error)) => Err(error),
            (None, Ok(())) => Err(invalid("the preview could not be read")),
        }
    }

    /// Cancels a handover that has not been sent and returns its message, in one write.
    pub fn take_back_chat_handover(&mut self, id: &str) -> Result<TakenBack, Error> {
        self.in_immediate_write(|workspace| {
            let handover = pending(workspace, id)?;
            if !matches!(
                handover.phase,
                HandoverPhase::Waiting | HandoverPhase::Review
            ) {
                // Says why, as a cancel would.
                workspace.cancel_held(id)?;
                return Err(invalid("This handoff was already cancelled."));
            }
            let picked: Option<String> = workspace.connection.query_row(
                "SELECT picked FROM chat_handovers WHERE id = ?1",
                [id],
                |row| row.get(0),
            )?;
            let mut to: HandoverTo = picked
                .map(|picked| serde_json::from_str(&picked))
                .transpose()?
                .unwrap_or_default();
            if matches!(
                handover.waits,
                Some(HandoverWait::AccountReview | HandoverWait::Reopened)
            ) && account::broader_permission(&handover.to)
            {
                to.permission = None;
            }
            let files = draft::contents(&workspace.connection, id)?;
            let edits = brief::saved_as_changes(workspace, id)?;
            let taken = TakenBack {
                chat_id: handover.chat_id.clone(),
                to,
                text: handover.draft,
                files,
                left_out: handover.left_out,
                edits,
            };
            workspace.cancel_held(id)?;
            Ok(taken)
        })
    }

    /// The person's click on a waiting message confirms its known wait. A newly
    /// changed approval is shown first and needs its own Start.
    pub fn start_chat_handover(&mut self, id: &str) -> Result<ChatHandover, Error> {
        self.start_chat_handover_with_access(id, None, HandoverDesktopAccess::default())
    }

    pub fn start_chat_handover_with_access(
        &mut self,
        id: &str,
        expected_revision: Option<&str>,
        desktop_access: HandoverDesktopAccess,
    ) -> Result<ChatHandover, Error> {
        self.start_chat_handover_checked(id, expected_revision, desktop_access)
            .map(|(handover, _)| handover)
    }

    /// Also tells the host whether this request actually cleared the hold.
    pub fn start_chat_handover_checked(
        &mut self,
        id: &str,
        expected_revision: Option<&str>,
        desktop_access: HandoverDesktopAccess,
    ) -> Result<(ChatHandover, bool), Error> {
        self.start_chat_handover_with_binding(id, expected_revision, desktop_access, None)
    }

    pub fn start_chat_handover_with_binding(
        &mut self,
        id: &str,
        expected_revision: Option<&str>,
        desktop_access: HandoverDesktopAccess,
        binding: Option<&HandoverAccountBinding>,
    ) -> Result<(ChatHandover, bool), Error> {
        self.in_immediate_write(|workspace| {
            let handover = pending(workspace, id)?;
            if handover.waits == Some(HandoverWait::AccountReview) {
                return Ok((handover, false));
            }
            match handover.phase {
                HandoverPhase::Cancelled | HandoverPhase::SetAside => {
                    return Err(invalid("This handoff was cancelled."));
                }
                HandoverPhase::Waiting | HandoverPhase::Review if handover.waits.is_some() => {}
                _ => return Ok((handover, false)),
            }
            if expected_revision.is_some() && expected_revision != handover.wait_revision.as_deref()
            {
                return Ok((handover, false));
            }
            let chat_id = handover.chat_id.as_str();
            let connection = &workspace.connection;
            workspace.destination_agent(&handover)?;
            let live = kinds::live_at_begin(connection, id)?;
            let taker = kinds::Taker::of(&handover);
            let rule = workspace.kind_rule(chat_id, Some(&taker), Some(&live))?;
            if let Some(blocker) = rule.blocker(&live) {
                // An ended assignment cannot be reapproved. Name the condition
                // that prevents the handoff, even if the previous wait was a Stop.
                if handover.waits != Some(HandoverWait::Gone)
                    || handover.refusal.as_deref() != Some(blocker.message.as_str())
                {
                    connection.execute(
                        "UPDATE chat_handovers SET waits = 'gone', refusal = ?2,
                             noticed_agreement = NULL WHERE id = ?1",
                        params![id, blocker.message],
                    )?;
                    log(connection, chat_id, "chat", chat_id)?;
                    trim(connection, chat_id)?;
                }
                return Ok((pending(workspace, id)?, false));
            }
            let terminal_parts = workspace.handover_terminal_parts(&handover, &desktop_access)?;
            if !desktop_access.terminals_observed()
                && (terminal_parts.is_some()
                    || handover.refusal.as_deref() == Some(TERMINAL_ACCESS_UNAVAILABLE))
            {
                if handover.waits != Some(HandoverWait::Changed)
                    || handover.refusal.as_deref() != Some(TERMINAL_ACCESS_UNAVAILABLE)
                {
                    connection.execute(
                        "UPDATE chat_handovers SET waits = 'changed', refusal = ?2,
                             noticed_agreement = NULL WHERE id = ?1",
                        params![id, TERMINAL_ACCESS_UNAVAILABLE],
                    )?;
                    log(connection, chat_id, "chat", chat_id)?;
                    trim(connection, chat_id)?;
                }
                return Ok((pending(workspace, id)?, false));
            }
            let mut current = workspace.agreed_parts(&handover)?;
            let mut agreed = read_agreement(connection, id)?;
            if let Some((approved, observed)) = terminal_parts {
                agreed.get_or_insert_with(|| current.clone()).push(approved);
                current.push(observed);
            }
            if let Some(mut agreed) = agreed {
                // Choosing another folder is the remedy already offered for this wait.
                if handover.waits == Some(HandoverWait::Folder) {
                    agreed.retain(|part| part.id != "folder");
                }
                if let Some((why, message)) = difference(&agreed, &current) {
                    let version = fingerprint(&current)?;
                    let noticed: Option<String> = connection.query_row(
                        "SELECT noticed_agreement FROM chat_handovers WHERE id = ?1",
                        [id],
                        |row| row.get(0),
                    )?;
                    if handover.waits != Some(why) || noticed.as_deref() != Some(version.as_str()) {
                        connection.execute(
                            "UPDATE chat_handovers SET waits = ?2, refusal = ?3,
                                 noticed_agreement = ?4 WHERE id = ?1",
                            params![id, name(why)?, message, version],
                        )?;
                        log(connection, chat_id, "chat", chat_id)?;
                        trim(connection, chat_id)?;
                        return Ok((pending(workspace, id)?, false));
                    }
                }
            }
            if expected_revision.is_none()
                && matches!(
                    handover.waits,
                    Some(HandoverWait::Changed | HandoverWait::SignIn | HandoverWait::Folder)
                )
            {
                return Ok((handover, false));
            }
            connection.execute(
                "UPDATE chat_handovers SET waits = NULL, refusal = NULL, noticed_agreement = NULL,
                     since_turn = ?2 WHERE id = ?1",
                params![id, ended_turn(connection, chat_id)?],
            )?;
            current.retain(|part| part.id != TERMINALS_PART);
            save_agreement(connection, id, &current)?;
            if let Some(binding) = binding {
                account::save_binding(connection, id, binding)?;
            }
            workspace.save_handover_access(&handover, desktop_access)?;
            log(&workspace.connection, chat_id, "chat", chat_id)?;
            trim(&workspace.connection, chat_id)?;
            Ok((pending(workspace, id)?, true))
        })
    }

    /// Reissues a waiting notice whose external observation changed without changing its words.
    pub fn renew_chat_handover_wait(
        &mut self,
        id: &str,
        expected_revision: &str,
    ) -> Result<Option<String>, Error> {
        self.in_immediate_write(|workspace| {
            let handover = pending(workspace, id)?;
            if handover.wait_revision.as_deref() != Some(expected_revision)
                || !matches!(
                    handover.phase,
                    HandoverPhase::Waiting | HandoverPhase::Review
                )
                || handover.waits != Some(HandoverWait::Changed)
            {
                return Ok(None);
            }
            let connection = &workspace.connection;
            let revision = Uuid::new_v4().simple().to_string();
            connection.execute(
                "UPDATE chat_handovers SET wait_revision = ?2 WHERE id = ?1",
                params![id, revision],
            )?;
            log(connection, &handover.chat_id, "chat", &handover.chat_id)?;
            trim(connection, &handover.chat_id)?;
            Ok(Some(revision))
        })
    }

    /// Take over now: the Turn no longer has to end by itself.
    pub fn take_over_chat_now(&mut self, id: &str) -> Result<ChatHandover, Error> {
        self.in_immediate_write(|workspace| {
            let handover = pending(workspace, id)?;
            if handover.waits == Some(HandoverWait::AccountReview) {
                return Ok(handover);
            }
            match handover.phase {
                HandoverPhase::Cancelled | HandoverPhase::SetAside => {
                    return Err(invalid("This handoff was cancelled."));
                }
                HandoverPhase::Waiting | HandoverPhase::Review => {}
                _ => return Ok(handover),
            }
            let connection = &workspace.connection;
            let chat_id = handover.chat_id.as_str();
            connection.execute(
                "UPDATE chat_handovers SET timing = ?2, waits = NULL, refusal = NULL,
                     since_turn = ?3, stop_at = ?4 WHERE id = ?1",
                params![
                    id,
                    name(HandoverTiming::Stop)?,
                    ended_turn(connection, chat_id)?,
                    chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
                ],
            )?;
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            pending(workspace, id)
        })
    }

    /// Makes the message wait for the person, for this reason.
    pub fn hold_chat_handover(
        &mut self,
        id: &str,
        why: HandoverWait,
        sentence: Option<&str>,
    ) -> Result<(), Error> {
        self.hold_chat_handover_with_access(id, why, sentence, None)
    }

    pub fn hold_chat_handover_with_access(
        &mut self,
        id: &str,
        why: HandoverWait,
        sentence: Option<&str>,
        desktop_access: Option<&HandoverDesktopAccess>,
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            let handover = super::read_one(connection, "id = ?1", [id])?
                .ok_or_else(|| invalid("that handoff was not found"))?;
            // A Stop drops the planned restart the hold kept.
            if why == HandoverWait::Stopped {
                super::drop_restart(connection, &handover.chat_id)?;
            }
            if hold(connection, id, why, sentence)? {
                self.note_approval_change(&handover, why, sentence, desktop_access)?;
                log(connection, &handover.chat_id, "chat", &handover.chat_id)?;
                trim(connection, &handover.chat_id)?;
            }
            Ok(())
        })
    }

    /// Every message still waiting when the Workspace is opened needs a click. One that
    /// is being sent is not marked.
    pub fn reopen_chat_handovers(&mut self) -> Result<(), Error> {
        self.chat_write(|connection| {
            let generation = workspace_generation(connection)?;
            let chats = connection
                .prepare(
                    "UPDATE chat_handovers SET waits = 'reopened', refusal = NULL
                     WHERE settled_at IS NULL AND generation = ?1 AND waits IS NULL
                         AND phase IN ('waiting', 'review')
                     RETURNING chat_id",
                )?
                .query_map([generation], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for chat_id in chats {
                log(connection, &chat_id, "chat", &chat_id)?;
                trim(connection, &chat_id)?;
            }
            Ok(())
        })
    }

    /// What the host may claim: `None` while the message waits for the person, or
    /// there is nothing to claim. The request ID is the host's to make.
    pub fn chat_handover_to_claim(&self, id: &str) -> Result<Option<ContinueHandover>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let Some(handover) = super::read_one(connection, "id = ?1", [id])? else {
                return Ok(None);
            };
            let open = handover.settled_at.is_none()
                && handover.set_aside_at.is_none()
                && handover.generation == workspace_generation(connection)?;
            if !open || handover.phase != HandoverPhase::Review || handover.waits.is_some() {
                return Ok(None);
            }
            let (account, agreed): (Option<String>, Option<String>) = connection.query_row(
                "SELECT sign_in, agreed FROM chat_handovers WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok(Some(ContinueHandover {
                handover_id: handover.id,
                request_id: String::new(),
                text: handover.draft,
                account: account
                    .map(|account| serde_json::from_str(&account))
                    .transpose()?,
                left_out: handover.left_out,
                agreed: agreed
                    .map(|agreed| serde_json::from_str(&agreed))
                    .transpose()?
                    .unwrap_or_default(),
            }))
        })
    }

    /// The messages that wait behind the handover's own: written after it was sent.
    pub fn chat_handover_behind(&self, id: &str) -> Result<Vec<String>, Error> {
        crate::read_scope::run(&self.connection, |connection| behind(connection, id))
    }
}

/// The queued messages written after the handover began, in the order they wait in.
pub(super) fn behind(connection: &Connection, id: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT m.id FROM chat_handovers h
         JOIN chat_messages m ON m.chat_id = h.chat_id AND m.position > h.written_through
         WHERE h.id = ?1 AND m.id IS NOT h.message_id AND {QUEUED_CHAT_INPUT}
         ORDER BY COALESCE(m.queue_position, m.position), m.position"
    ))?;
    Ok(statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// What a claim would send.
pub(super) struct Checked {
    pub review: HandoverReview,
    pub sections: Vec<ContextSection>,
    /// The destination's sign-in as it is saved on the Chat.
    pub account: Option<String>,
}

impl Workspace {
    /// Whether the handover can be sent as things stand: the checks of a send and of a
    /// claim. The outer error is a failed read; the inner one says why not.
    pub(super) fn checked(
        &self,
        handover: &ChatHandover,
        text: &str,
        left_out: &[String],
        account: Option<&CodexAccount>,
    ) -> Result<Result<Checked, (HandoverWait, String)>, Error> {
        use HandoverWait as Wait;
        let refused = |why, message: String| Ok(Err((why, message)));
        let word = handover.word();
        let review = match self.review_of(handover, text) {
            Ok(review) => review,
            // A deleted Agent, or one whose Harness moved.
            Err(Error::Chat(message)) => return refused(Wait::Gone, message),
            Err(error) => return Err(error),
        };
        // Recheck the assignment in this same write, including its current deadline.
        if let Some(blocker) = &review.blocker {
            return refused(Wait::Gone, blocker.message.clone());
        }
        if review.over > 0 {
            return refused(
                Wait::Refused,
                format!(
                    "The excerpts are {} characters over what a {word} can carry. Edit or \
                     remove some.",
                    review.over
                ),
            );
        }
        let mut sections: Vec<ContextSection> = Vec::new();
        for section in &review.sections {
            if left_out.contains(&section.id) && section.id.starts_with("handover:") {
                return refused(
                    Wait::Refused,
                    "Remove that excerpt from the brief instead.".to_owned(),
                );
            }
            if !left_out.contains(&section.id) {
                sections.push(section.clone().sent());
            } else if !section.removable {
                return refused(
                    Wait::Refused,
                    format!("\"{}\" cannot be left out.", section.title),
                );
            }
        }
        let chat = read_chat(&self.connection, &handover.chat_id)?;
        let own = chat
            .codex_account
            .as_ref()
            .filter(|own| Some(own.id.to_string()) == review.destination.account_id);
        let account = match (&review.destination.account_id, account, own) {
            (None, _, _) => None,
            (Some(_), _, Some(own)) => Some(serde_json::to_string(own)?),
            (Some(wanted), Some(account), None) if account.id.to_string() == *wanted => {
                Some(serde_json::to_string(account)?)
            }
            _ => {
                return refused(
                    Wait::Changed,
                    format!("The sign-in chosen for this {word} is not available."),
                );
            }
        };
        Ok(Ok(Checked {
            review,
            sections,
            account,
        }))
    }

    /// Record the revision that actually accompanies a specific waiting reason.
    /// An unrelated refusal never agrees to the current context.
    pub(super) fn note_approval_change(
        &self,
        handover: &ChatHandover,
        why: HandoverWait,
        sentence: Option<&str>,
        desktop_access: Option<&HandoverDesktopAccess>,
    ) -> Result<(), Error> {
        let mut noticed = None;
        if why == HandoverWait::Changed
            && let Some(sentence) = sentence
            && let Some(mut agreed) = read_agreement(&self.connection, &handover.id)?
        {
            let mut current = self.agreed_parts(handover)?;
            if let Some(desktop_access) = desktop_access
                && let Some((approved, observed)) =
                    self.handover_terminal_parts(handover, desktop_access)?
            {
                agreed.push(approved);
                current.push(observed);
            }
            if difference(&agreed, &current)
                .is_some_and(|(changed, message)| changed == why && message == sentence)
            {
                noticed = Some(fingerprint(&current)?);
            }
        }
        self.connection.execute(
            "UPDATE chat_handovers SET noticed_agreement = ?2 WHERE id = ?1",
            params![handover.id, noticed],
        )?;
        Ok(())
    }

    /// The parts of what would be sent and opened that a click agrees to.
    pub(super) fn agreed_parts(&self, handover: &ChatHandover) -> Result<Vec<PartVersion>, Error> {
        let review = self.review_of(handover, &handover.draft)?;
        self.agreed_parts_for(handover, &review, &handover.left_out)
    }

    pub(super) fn agreed_parts_for(
        &self,
        handover: &ChatHandover,
        review: &HandoverReview,
        left_out: &[String],
    ) -> Result<Vec<PartVersion>, Error> {
        let chat = read_chat(&self.connection, &handover.chat_id)?;
        let mut parts = vec![
            PartVersion::of("account", &self.destination_account(handover)?)?,
            PartVersion::of(
                "folder",
                &(
                    &chat.execution_folder,
                    chat.folder_managed,
                    self.chat_worktree_id(&chat.id)?,
                ),
            )?,
        ];
        let live = kinds::live_at_begin(&self.connection, &handover.id)?;
        let taker = kinds::Taker::of(handover);
        for assignment in self
            .kind_rule(&chat.id, Some(&taker), Some(&live))?
            .assignments
        {
            parts.push(PartVersion::of(
                format!("assignment:{}", assignment.key),
                &assignment,
            )?);
        }
        if let Some(guide) = workflow_guide_section(&self.connection, &chat.id)? {
            parts.push(PartVersion {
                id: guide.id,
                version: guide.version,
            });
        }
        if let Some(agent) = &review.destination.agent_id {
            let role = format!("agent:{agent}:defaults");
            let defaults = review.sections.iter().find(|section| section.id == role);
            parts.push(PartVersion::of(
                "defaults",
                &(
                    defaults.map(|section| &section.version),
                    &review.destination.model,
                    &review.destination.effort,
                    &review.destination.permission,
                ),
            )?);
            parts.extend(
                review
                    .sections
                    .iter()
                    .filter(|section| {
                        section.kind == ContextSectionKind::Memory
                            && !section.body.is_empty()
                            && !left_out.contains(&section.id)
                    })
                    .map(|section| PartVersion {
                        id: section.id.clone(),
                        version: section.version.clone(),
                    }),
            );
        }
        let chosen = brief::chosen(&self.connection, &handover.id)?;
        if !chosen.is_empty() {
            for section in self.brief(&handover.id)?.sections {
                if chosen.contains(&section.id) {
                    parts.push(PartVersion::of(
                        format!("excerpt:{}", section.id),
                        &(&section.body, &section.original, section.changed),
                    )?);
                }
            }
        }
        let access = self.access_of(&chat)?;
        let mut linked = chat
            .links
            .iter()
            .map(|link| brief::record_section(&chat.id, link.kind, &link.id))
            .collect::<Vec<_>>();
        let mut accessible = access
            .records
            .iter()
            .map(|record| brief::record_section(&chat.id, record.kind, &record.id))
            .collect::<Vec<_>>();
        linked.sort_unstable();
        accessible.sort_unstable();
        parts.push(PartVersion::of("links", &(linked, accessible))?);
        parts.extend(access.services.into_iter().map(|service| PartVersion {
            id: format!("service:{}", service.connector),
            version: service.version,
        }));
        Ok(parts)
    }
}

pub(super) fn read_agreement(
    connection: &Connection,
    id: &str,
) -> Result<Option<Vec<PartVersion>>, Error> {
    let saved: Option<String> = connection.query_row(
        "SELECT agreed FROM chat_handovers WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    Ok(saved
        .map(|saved| serde_json::from_str(&saved))
        .transpose()?)
}

pub(super) fn save_agreement(
    connection: &Connection,
    id: &str,
    agreed: &[PartVersion],
) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET agreed = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(agreed)?],
    )?;
    Ok(())
}

/// Why a claim must not go on: what the person agreed to differs from how it is now.
pub(super) fn difference(
    agreed: &[PartVersion],
    now: &[PartVersion],
) -> Option<(HandoverWait, String)> {
    let version = |parts: &[PartVersion], id: &str| {
        parts
            .iter()
            .find(|part| part.id == id)
            .map(|part| part.version.clone())
    };
    let changed: Vec<&str> = agreed
        .iter()
        .filter(|part| match version(now, &part.id) {
            Some(current) => current != part.version,
            // Forgetting or omitting a selected memory can only narrow the opening.
            // A replacement that enters the selection still requires review below.
            None => !part.id.starts_with("memory:"),
        })
        // Some parts may first become available while a handover waits.
        .chain(now.iter().filter(|part| {
            (matches!(part.id.as_str(), "links" | "defaults")
                || part.id.starts_with("memory:")
                || part.id.starts_with("guide:")
                || part.id.starts_with("service:"))
                && version(agreed, &part.id).is_none()
        }))
        .map(|part| part.id.as_str())
        .collect();
    // The folder is chosen again before a click can agree to it.
    if changed.contains(&"folder") {
        return Some((
            HandoverWait::Folder,
            "This Chat's folder is not the one you sent this for.".to_owned(),
        ));
    }
    let mut subjects = Vec::new();
    for part in changed {
        let subject = match part.split(':').next().unwrap_or_default() {
            "account" => "the sign-in",
            "assignment" => "the task",
            "guide" => "the workflow guide",
            "links" => "the Chat's linked records",
            "excerpt" => "something you changed or added to what goes along",
            "service" => "what a connected service allows",
            "defaults" => "the destination Agent’s role and instructions",
            "memory" => "saved memory",
            TERMINALS_PART => "terminal access",
            _ => "something",
        };
        if !subjects.contains(&subject) {
            subjects.push(subject);
        }
    }
    let first = subjects.first()?;
    let message = if subjects.len() == 1 {
        let mut chars = first.chars();
        let capital = chars.next()?.to_ascii_uppercase();
        format!("{capital}{} changed since you sent this.", chars.as_str())
    } else {
        let (last, earlier) = subjects.split_last()?;
        format!(
            "Review the changes to {} and {last} before starting.",
            earlier.join(", ")
        )
    };
    Some((HandoverWait::Changed, message))
}
