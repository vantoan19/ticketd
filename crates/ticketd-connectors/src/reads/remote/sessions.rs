//! A registered Connector keeps one hosted MCP session available for reuse.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::{sync::watch, time::Instant};
use uuid::Uuid;

use ticketd_core::connector_setup::ConnectorCredentialError;

use super::{
    CredentialPin, Fault, ReadPermit, RemoteLine, RemoteRead, credential_error, open_hosted,
};

const IDLE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

#[derive(Default)]
pub(in crate::reads) struct HostedSessions {
    slot: Mutex<Slot>,
    opening: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Slot {
    session: Option<Arc<Session>>,
    generation: u64,
    disconnecting: usize,
    /// The reviewed tools the last live listing refused, for Settings to say so.
    /// Memory only, and only for the saved connection it was learned from.
    refused: Option<(Uuid, Vec<String>)>,
}

pub(in crate::reads) struct Disconnecting(Arc<HostedSessions>);

impl Drop for Disconnecting {
    fn drop(&mut self) {
        lock(&self.0.slot).disconnecting -= 1;
    }
}

impl Slot {
    fn check(&self, generation: u64) -> Result<(), Fault> {
        if self.disconnecting == 0 && self.generation == generation {
            Ok(())
        } else {
            Err(credential_error(ConnectorCredentialError::SignInAgain).into())
        }
    }
}

struct Session {
    pin: CredentialPin,
    line: RemoteLine,
    retired: AtomicBool,
    leases: Mutex<usize>,
    idle: watch::Sender<Option<Instant>>,
}

pub(super) struct HostedLease(Arc<Session>);

impl HostedSessions {
    pub(in crate::reads) fn begin_disconnect(self: &Arc<Self>) -> Disconnecting {
        let session = {
            let mut slot = lock(&self.slot);
            slot.generation = slot.generation.wrapping_add(1);
            slot.disconnecting += 1;
            slot.refused = None;
            slot.session.take()
        };
        // Only the admitted leases keep the retired line alive.
        drop(session);
        Disconnecting(self.clone())
    }

    /// Replace what the last live listing refused.
    pub(in crate::reads) fn note_listing(&self, connection: Uuid, refused: Vec<String>) {
        lock(&self.slot).refused = Some((connection, refused));
    }

    /// The reviewed tools the last live listing refused for this saved connection.
    pub(in crate::reads) fn refused_tools(&self, connection: Uuid) -> Vec<String> {
        lock(&self.slot)
            .refused
            .as_ref()
            .filter(|(noted, _)| *noted == connection)
            .map(|(_, tools)| tools.clone())
            .unwrap_or_default()
    }

    pub(super) async fn acquire(
        self: &Arc<Self>,
        remote: &RemoteRead,
        pin: &CredentialPin,
        permit: &ReadPermit,
    ) -> Result<HostedLease, Fault> {
        // Only opening the session is serialized. The leases can issue requests
        // concurrently, and replacing the slot never cancels an admitted call.
        let generation = {
            let slot = lock(&self.slot);
            slot.check(slot.generation)?;
            slot.generation
        };
        let _opening = self.opening.lock().await;
        permit.check()?;
        {
            let mut slot = lock(&self.slot);
            slot.check(generation)?;
            if let Some(current) = slot.session.as_ref()
                && current.can_reuse(pin)
            {
                return Ok(current.lease());
            }
            slot.session.take();
        }
        let line = open_hosted(
            remote.adapter.clone(),
            pin.binding.clone(),
            &pin.secret,
            permit,
        )
        .await?;
        let (idle, mut change) = watch::channel(None);
        let session = Arc::new(Session {
            pin: pin.clone(),
            line,
            retired: AtomicBool::new(false),
            leases: Mutex::new(0),
            idle,
        });
        let lease = {
            let mut slot = lock(&self.slot);
            slot.check(generation)?;
            slot.session = Some(session.clone());
            session.lease()
        };
        let sessions = Arc::downgrade(self);
        let session = Arc::downgrade(&session);
        tokio::spawn(async move {
            loop {
                let expiry = *change.borrow_and_update();
                if let Some(expiry) = expiry {
                    tokio::select! {
                        biased;
                        changed = change.changed() => {
                            if changed.is_err() {
                                break;
                            }
                        }
                        () = tokio::time::sleep_until(expiry) => {
                            let Some(sessions) = sessions.upgrade() else { break };
                            let mut slot = lock(&sessions.slot);
                            let Some(current) = slot.session.as_ref() else { break };
                            if !Arc::downgrade(current).ptr_eq(&session) {
                                break;
                            }
                            let current_expiry = *current.idle.borrow();
                            if current_expiry == Some(expiry) {
                                slot.session.take();
                                break;
                            }
                        }
                    }
                } else if change.changed().await.is_err() {
                    break;
                }
            }
        });
        Ok(lease)
    }
}

impl Session {
    fn can_reuse(&self, pin: &CredentialPin) -> bool {
        let idle_until = *self.idle.borrow();
        self.pin.binding.revision() == pin.binding.revision()
            && idle_until.is_none_or(|expires| Instant::now() < expires)
            && self.pin.secret.same_transport_key(&pin.secret)
            && !self.retired.load(Ordering::Acquire)
            && !self.line.is_closed()
            && !self.line.service().0.load(Ordering::Acquire)
    }

    fn lease(self: &Arc<Self>) -> HostedLease {
        *lock(&self.leases) += 1;
        self.idle.send_replace(None);
        HostedLease(self.clone())
    }
}

impl HostedLease {
    pub(super) fn line(&self) -> &RemoteLine {
        &self.0.line
    }

    pub(super) fn retire_on(&self, fault: &Fault) {
        if matches!(fault, Fault::Unauthorized | Fault::SessionEnded) {
            self.0.retired.store(true, Ordering::Release);
        }
    }
}

impl Drop for HostedLease {
    fn drop(&mut self) {
        let mut count = lock(&self.0.leases);
        *count -= 1;
        if *count == 0 {
            self.0.idle.send_replace(Some(Instant::now() + IDLE));
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
