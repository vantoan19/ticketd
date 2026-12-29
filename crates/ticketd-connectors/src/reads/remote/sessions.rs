//! A registered Connector keeps one hosted MCP session available for reuse.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::{sync::watch, time::Instant};

use super::{CredentialPin, Fault, ReadPermit, RemoteLine, RemoteRead, open_hosted};

const IDLE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

#[derive(Default)]
pub(in crate::reads) struct HostedSessions {
    slot: Arc<Mutex<Option<Arc<Session>>>>,
    opening: tokio::sync::Mutex<()>,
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
    pub(super) async fn acquire(
        &self,
        remote: &RemoteRead,
        pin: &CredentialPin,
        permit: &ReadPermit,
    ) -> Result<HostedLease, Fault> {
        // Only opening the session is serialized. The leases can issue requests
        // concurrently, and replacing the slot never cancels an admitted call.
        let _opening = self.opening.lock().await;
        permit.check()?;
        {
            let mut slot = lock(&self.slot);
            if let Some(current) = slot.as_ref()
                && current.can_reuse(pin)
            {
                return Ok(current.lease());
            }
            slot.take();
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
        let lease = session.lease();
        *lock(&self.slot) = Some(session.clone());
        let slot = Arc::downgrade(&self.slot);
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
                            let Some(slot) = slot.upgrade() else { break };
                            let mut slot = lock(&slot);
                            let Some(current) = slot.as_ref() else { break };
                            if !Arc::downgrade(current).ptr_eq(&session) {
                                break;
                            }
                            let current_expiry = *current.idle.borrow();
                            if current_expiry == Some(expiry) {
                                slot.take();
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
