//! Session settings and the permission restart policy.

use super::*;
use crate::host::LiveSettingChange;
use crate::{HarnessSettings, SettingChange};

pub(super) struct PermissionSettings {
    /// The person's picks for the next session, kept until it opens.
    start: StartSettings,
    reopen: Option<String>,
    /// Only native history may resume during recovery from a permission restart.
    restart_pending: bool,
    /// Latest locally admitted settings, including permission choices.
    recorded: Option<String>,
}

impl PermissionSettings {
    pub(super) fn new(recorded: Option<String>) -> Self {
        Self {
            start: StartSettings::default(),
            reopen: None,
            restart_pending: false,
            recorded,
        }
    }

    pub(super) fn take_reopen(&mut self) -> Option<String> {
        self.reopen.take()
    }

    pub(super) fn retry_reopen(&mut self) {
        self.reopen = self.start.permission.clone();
    }

    pub(super) fn restart_pending(&self) -> bool {
        self.restart_pending
    }

    pub(super) fn opened(&mut self) {
        self.start = StartSettings::default();
        self.restart_pending = false;
    }

    pub(super) fn start_picks(&self) -> StartSettings {
        self.start.clone()
    }

    pub(super) fn recorded(&self) -> Option<&String> {
        self.recorded.as_ref()
    }

    pub(super) fn admit_recorded(&mut self, settings: &str) {
        self.recorded = Some(settings.to_owned());
    }

    pub(super) fn start_with(&mut self, settings: StartSettings) {
        self.start = settings;
    }

    /// The model a participant's session opens with, unless one was chosen for it;
    /// `None` is the harness's default. What the Chat last ran with was another's.
    pub(super) fn start_own_model(&mut self, model: Option<String>) {
        if self.start.model.is_none() {
            self.start.forget_recorded_model = model.is_none();
            self.start.model = model;
        }
    }
}

#[derive(Default)]
pub(super) struct RuntimeSettings {
    reported: Option<HarnessSettings>,
    changes: Vec<LiveSettingChange>,
}

impl RuntimeSettings {
    pub(super) fn reported(&self) -> Option<&HarnessSettings> {
        self.reported.as_ref()
    }

    pub(super) fn report(&mut self, settings: HarnessSettings) {
        self.reported = Some(settings);
    }

    pub(super) fn live(&self) -> Option<Box<LiveSettings>> {
        self.reported.clone().map(|reported| {
            Box::new(LiveSettings {
                reported,
                changes: self.changes.clone(),
            })
        })
    }
}

impl Supervisor {
    pub(super) async fn change_requested_setting(
        &mut self,
        setting: SettingKey,
        value: String,
    ) -> Result<SettingChangeState, HostError> {
        let previous_pick = self.permissions.start.permission.clone();
        let previous_queue = self.journal.pending_batch_count();
        let state = self.change_setting(setting, value);
        let staged_pick = self.journal.pending_batch_count() > previous_queue;
        async {
            if self.runtime.is_none()
                && state == SettingChangeState::Held
                && self.journal.waiting_for_admission()
            {
                // An idle permission pick should survive a restart before
                // the person sends the next message. A busy journal keeps
                // it held: the admission retry saves it without another pick.
                if let Ok(Err(error)) = timeout(CLOSE_TIMEOUT, self.wait_for_admission()).await {
                    // The journal refused the pick after staging it: it was
                    // never saved, so the Chat keeps showing the mode it had.
                    if staged_pick {
                        self.journal.discard_rejected_idle_settings();
                    }
                    self.permissions.start.permission = previous_pick;
                    return Err(error);
                }
            }
            Ok(state)
        }
        .await
    }

    pub(super) fn on_setting_changed(
        &mut self,
        generation: RuntimeGeneration,
        setting: SettingKey,
        value: String,
        outcome: SettingOutcome,
    ) {
        let Some(runtime) = self
            .runtime
            .as_mut()
            .filter(|runtime| runtime.generation == generation)
        else {
            return;
        };
        if outcome == SettingOutcome::Applied
            && let Some(reported) = runtime
                .settings
                .reported
                .as_mut()
                .and_then(|settings| settings.get_mut(setting))
        {
            reported.current = Some(value.clone());
        }
        // A later change of the same setting replaced this one.
        let Some(change) = runtime.settings.changes.iter_mut().find(|change| {
            change.setting == setting
                && change.value == value
                && change.state == SettingChangeState::Sent
        }) else {
            return;
        };
        change.state = SettingChangeState::Done(outcome.clone());
        if setting == SettingKey::Permission {
            if outcome == SettingOutcome::ReopenSession {
                // A handover closes this program before it can be opened again, and
                // may give the Chat back: the choice is saved now.
                if self.held() {
                    let _ = self.record_permission(&value);
                }
                self.permissions.reopen = Some(value);
            } else if outcome == SettingOutcome::Applied {
                // The harness already runs it: unsaved, this process still opens
                // the next session with it.
                if self.record_permission(&value).is_err() {
                    self.permissions.start.permission = Some(value);
                }
            } else {
                // Nothing runs on a mode the person left: the queue waits for
                // them, and the dock says why the change did not take.
                self.hold_queue();
            }
        }
    }

    /// Keeps the person's latest permission change the runtime has not answered (held
    /// for the turn's end, or on its way) for the next session, saved with the Chat: the
    /// runtime it was meant for is going away, and the next one must not open with the
    /// mode they left.
    pub(super) fn keep_unanswered_permission(&mut self) {
        let unanswered = self
            .pending_setting(SettingKey::Permission)
            .map(|change| change.value.clone());
        if let Some(value) = unanswered {
            // Kept for the next session whether or not it could be saved.
            let _ = self.record_permission(&value);
            self.permissions.start.permission = Some(value);
        }
    }

    /// A setting change is on its way to the harness. Nothing is dispatched until it
    /// is answered, so the next turn runs on the settings the person last chose.
    pub(super) fn setting_on_its_way(&self) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| {
            runtime
                .settings
                .changes
                .iter()
                .any(|change| change.state == SettingChangeState::Sent)
        })
    }

    /// The latest change for this setting that the harness has yet to answer.
    pub(super) fn pending_setting(&self, setting: SettingKey) -> Option<&LiveSettingChange> {
        self.runtime
            .as_ref()?
            .settings
            .changes
            .iter()
            .rfind(|change| {
                change.setting == setting
                    && matches!(
                        change.state,
                        SettingChangeState::Held | SettingChangeState::Sent
                    )
            })
    }

    /// Refuses a value the harness did not offer, holds a change while a turn runs and
    /// otherwise sends it now.
    pub(super) fn change_setting(
        &mut self,
        setting: SettingKey,
        value: String,
    ) -> SettingChangeState {
        let busy = self.active.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way();
        let Some(runtime) = &mut self.runtime else {
            return self.pick_for_next_session(setting, value);
        };
        let state = match runtime.settings.reported().and_then(|s| s.get(setting)) {
            None => SettingChangeState::Done(SettingOutcome::Unsupported),
            Some(reported) => match reported.refusal(&value) {
                Some(reason) => SettingChangeState::Done(SettingOutcome::Refused { reason }),
                None if busy => SettingChangeState::Held,
                None => SettingChangeState::Sent,
            },
        };
        // A change still on its way stays tracked until the harness answers it, whatever
        // is asked meanwhile: nothing is dispatched before then (`setting_on_its_way`).
        runtime
            .settings
            .changes
            .retain(|change| change.setting != setting || change.state == SettingChangeState::Sent);
        runtime.settings.changes.push(LiveSettingChange {
            setting,
            value: value.clone(),
            state: state.clone(),
        });
        if state == SettingChangeState::Sent {
            self.send_setting(setting, value);
        }
        state
    }

    /// With no session running, the permission can still be chosen: the next session,
    /// new or resumed, opens with it. Held until then, so the trigger shows it as the
    /// mode the next message runs in.
    pub(super) fn pick_for_next_session(
        &mut self,
        setting: SettingKey,
        value: String,
    ) -> SettingChangeState {
        let refused = |reason: &str| {
            SettingChangeState::Done(SettingOutcome::Refused {
                reason: reason.to_owned(),
            })
        };
        let shown = self.settings_before_session();
        let Some(offered) = shown.as_ref().and_then(|shown| shown.get(setting)) else {
            return refused(if self.opening.is_some() {
                "the session is starting"
            } else {
                "no session is running"
            });
        };
        if let Some(reason) = offered.refusal(&value) {
            return SettingChangeState::Done(SettingOutcome::Refused { reason });
        }
        match setting {
            // The shown mode must be the one the Chat reopens in.
            SettingKey::Permission if self.record_permission(&value).is_err() => {
                return refused("the change could not be saved");
            }
            SettingKey::Permission => self.permissions.start.permission = Some(value),
            // Only the permission is shown before a session.
            SettingKey::Model | SettingKey::Effort => return refused("no session is running"),
        }
        SettingChangeState::Held
    }

    /// Saves `value` with the Chat as the permission its next session opens with, as
    /// soon as the change is accepted, ordered with the Harness's settings reports.
    pub(super) fn record_permission(&mut self, value: &str) -> Result<(), HostError> {
        // Compose successive changes with the staged tail. Idle displays
        // still read only settings that reached the local journal.
        let recorded = self
            .journal
            .pending_recorded_settings()
            .or(self.permissions.recorded.as_deref());
        let Some(updated) = self
            .adapter
            .as_ref()
            .and_then(|adapter| adapter.record_permission(recorded, value))
        else {
            return Ok(());
        };
        // A permission restart can retry after its choice was already staged.
        if recorded == Some(updated.as_str()) {
            return Ok(());
        }
        self.record_effective_settings(updated)
            .map_err(HostError::StorageFailed)
    }

    pub(super) fn record_effective_settings(&mut self, settings: String) -> Result<(), String> {
        self.stage_observations(vec![ChatObservation::EffectiveSettings { settings }])
    }

    /// The settings shown while no session runs or opens: the permission its next
    /// session starts with, as the adapter reads the pick and the Chat's record. An
    /// Automation's agent shows none: its settings are the agent's.
    pub(super) fn settings_before_session(&self) -> Option<HarnessSettings> {
        if self.unattended.is_some() || self.opening.is_some() || self.runtime.is_some() {
            return None;
        }
        let permission = self.adapter.as_ref()?.permission_before_session(
            self.permissions.recorded.as_deref(),
            self.permissions.start.permission.as_deref(),
        )?;
        Some(HarnessSettings {
            model: None,
            effort: None,
            permission: Some(permission),
        })
    }

    pub(super) fn send_setting(&self, setting: SettingKey, value: String) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (handle, done, generation) = (
            runtime.handle.clone(),
            self.done.clone(),
            runtime.generation,
        );
        tokio::spawn(async move {
            let change = SettingChange {
                generation,
                setting,
                value: value.clone(),
            };
            let outcome = timeout(HARNESS_CALL_TIMEOUT, handle.change_setting(change))
                .await
                .unwrap_or(SettingOutcome::Unconfirmed);
            let _ = done.send(Done::SettingChanged {
                generation,
                setting,
                value,
                outcome,
            });
        });
    }

    /// Sends the changes held during a turn once no turn runs or is starting.
    /// Returns whether a held setting was dispatched.
    pub(super) fn send_held_settings(&mut self) -> bool {
        if self.active.is_some()
            || self.dispatching.is_some()
            || self.unconfirmed_start.is_some()
            || self.setting_on_its_way()
        {
            return false;
        }
        let change = self.runtime.as_mut().and_then(|runtime| {
            runtime
                .settings
                .changes
                .iter_mut()
                .find(|change| change.state == SettingChangeState::Held)
        });
        if let Some(change) = change {
            change.state = SettingChangeState::Sent;
            let (setting, value) = (change.setting, change.value.clone());
            self.send_setting(setting, value);
            true
        } else {
            false
        }
    }

    pub(super) fn preserve_model_and_effort_for_reopen(&mut self) {
        let Some(settings) = self
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.settings.reported())
        else {
            return;
        };
        self.permissions.start.model = settings
            .model
            .as_ref()
            .and_then(|model| model.current.clone());
        self.permissions.start.effort = settings
            .effort
            .as_ref()
            .and_then(|effort| effort.current.clone());
    }

    pub(super) async fn reopen_for_permission(&mut self, value: String) {
        // The replacement opens with the last confirmed settings and any later picks.
        self.preserve_model_and_effort_for_reopen();
        if let Some(runtime) = &self.runtime {
            let mut model_changed = false;
            let mut effort_picked = false;
            for change in &runtime.settings.changes {
                if change.state == SettingChangeState::Held {
                    let target = match change.setting {
                        SettingKey::Model => {
                            model_changed =
                                self.permissions.start.model.as_ref() != Some(&change.value);
                            &mut self.permissions.start.model
                        }
                        SettingKey::Effort => {
                            effort_picked = true;
                            &mut self.permissions.start.effort
                        }
                        SettingKey::Permission => &mut self.permissions.start.permission,
                    };
                    *target = Some(change.value.clone());
                }
            }
            self.permissions.start.retain_effort_if_supported = model_changed && !effort_picked;
        }
        self.permissions.start.permission.get_or_insert(value);
        self.permissions.restart_pending = true;
        let direct = std::mem::take(&mut self.direct);
        let resend = self.resend.take();
        // End ownership before checking storage. A paused queue can still be
        // sent to directly.
        let unconfirmed = self.stop_runtime(StopReason::ExplicitResume).await;
        // Chat Off or Restore may be waiting on the old process too.
        if unconfirmed.is_some() || self.lifecycle.serving().is_err() {
            self.hold_queue();
            if let Some(value) = self.permissions.start.permission.clone() {
                let _ = self.record_permission(&value);
            }
            if unconfirmed.is_none() && self.lifecycle.is_off() {
                self.hold_permission_restart_input(direct, resend);
            }
            return;
        }
        let chat_id = self.chat_id.clone();
        let result = self
            .read_workspace_within(CLOSE_TIMEOUT, move |workspace| workspace.chat(&chat_id))
            .await;
        // Off or Restore can start while the previous runtime is gone and the
        // Workspace checkout is still waiting.
        if !self
            .lifecycle
            .serves_workspace_generation(self.workspace_generation)
        {
            self.hold_queue();
            if let Some(value) = self.permissions.start.permission.clone() {
                let _ = self.record_permission(&value);
            }
            if self.lifecycle.is_off() {
                self.hold_permission_restart_input(direct, resend);
            }
            return;
        }
        let chat = match result {
            Some(Ok(chat)) if !chat.trashed => chat,
            result => {
                self.hold_queue();
                match result {
                    Some(Err(error)) if !is_refusal(&error) => {
                        self.journal.fail(error.to_string());
                    }
                    None => {
                        // The old Harness is closed. Save the choice for explicit recovery.
                        if let Some(value) = self.permissions.start.permission.clone() {
                            let _ = self.record_permission(&value);
                        }
                    }
                    _ => {}
                }
                return;
            }
        };
        self.direct = direct;
        self.resend = resend;
        let (session, origin, preamble) = native_session(&chat);
        self.open(&chat, session, origin, preamble, None);
    }

    fn hold_permission_restart_input(
        &mut self,
        direct: VecDeque<(PendingInput, DirectSend)>,
        resend: Option<PendingInput>,
    ) {
        // Explicit Resume can release the previous ordering. Attaching after
        // Chat is switched back on must leave the input parked.
        self.direct_held_after_off = !direct.is_empty() || resend.is_some();
        self.direct = direct;
        self.resend = resend;
    }

    pub(super) fn prepare_permission_restart(
        &mut self,
        origin: ChatSessionOrigin,
    ) -> Result<(), HostError> {
        if self.lifecycle.has_retired_permission_runtime(&self.chat_id) {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        if let Some(detail) = self.journal.failure() {
            return Err(HostError::StorageFailed(detail.clone()));
        }
        // Save the requested mode before the open, including when only a later
        // recovery can open the session.
        if let Some(value) = self.permissions.start.permission.clone() {
            self.record_permission(&value)?;
        }
        if origin == ChatSessionOrigin::New {
            return Err(HostError::Harness(Problem {
                kind: crate::ProblemKind::NativeHistoryUnavailable,
                message: "The native session is unavailable for the permission restart".to_owned(),
                detail: None,
                resets_at: None,
            }));
        }
        Ok(())
    }

    /// Checks the previous generation on an explicit retry before opening a replacement.
    pub(super) async fn confirm_permission_restart_cleanup(&self) -> Result<(), HostError> {
        if self
            .lifecycle
            .close_retired_permission_runtime(&self.chat_id)
            .await
            .is_some()
        {
            return Err(HostError::PermissionRestartCleanupUnconfirmed);
        }
        self.lifecycle.serving()
    }
}
