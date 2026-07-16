use std::{
    error::Error,
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};

use tokio::sync::{Mutex, MutexGuard, watch};

#[derive(Default)]
pub struct TransitionCoordinator {
    next_id: AtomicU64,
    active: Mutex<Option<ActiveTransition>>,
}

struct ActiveTransition {
    id: u64,
    cancel_tx: watch::Sender<bool>,
}

pub struct TransitionTicket {
    id: u64,
    cancel_rx: watch::Receiver<bool>,
}

pub struct CurrentTransitionGuard<'a> {
    active: MutexGuard<'a, Option<ActiveTransition>>,
    id: u64,
}

#[derive(Debug)]
pub struct TransitionCancelled {
    id: u64,
}

impl TransitionCoordinator {
    pub async fn begin(
        &self,
        preempt: bool,
    ) -> Option<(TransitionTicket, CurrentTransitionGuard<'_>)> {
        let mut active = self.active.lock().await;
        if !preempt && active.is_some() {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let previous = active.replace(ActiveTransition { id, cancel_tx });
        if let Some(previous) = previous {
            let _ = previous.cancel_tx.send(true);
        }
        Some((
            TransitionTicket { id, cancel_rx },
            CurrentTransitionGuard { active, id },
        ))
    }

    #[cfg(test)]
    pub async fn is_current(&self, id: u64) -> bool {
        self.active
            .lock()
            .await
            .as_ref()
            .is_some_and(|active| active.id == id)
    }

    #[cfg(test)]
    pub async fn finish(&self, id: u64) -> bool {
        let mut active = self.active.lock().await;
        if active.as_ref().is_some_and(|item| item.id == id) {
            active.take();
            true
        } else {
            false
        }
    }

    pub async fn guard_current(&self, id: u64) -> Option<CurrentTransitionGuard<'_>> {
        let active = self.active.lock().await;
        if active.as_ref().is_some_and(|item| item.id == id) {
            Some(CurrentTransitionGuard { active, id })
        } else {
            None
        }
    }
}

impl CurrentTransitionGuard<'_> {
    pub fn finish(&mut self) {
        if self.active.as_ref().is_some_and(|item| item.id == self.id) {
            self.active.take();
        }
    }
}

impl TransitionTicket {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancel_rx.borrow()
    }

    pub async fn cancelled(&mut self) {
        if self.is_cancelled() {
            return;
        }
        let _ = self.cancel_rx.changed().await;
    }

    pub fn cancellation_error(&self) -> anyhow::Error {
        TransitionCancelled { id: self.id }.into()
    }
}

impl fmt::Display for TransitionCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "connection request {} was superseded", self.id)
    }
}

impl Error for TransitionCancelled {}

pub fn is_cancelled(err: &anyhow::Error) -> bool {
    err.downcast_ref::<TransitionCancelled>().is_some()
}

#[cfg(test)]
mod tests {
    use super::TransitionCoordinator;

    #[tokio::test]
    async fn a_new_transition_cancels_the_previous_ticket() {
        let coordinator = TransitionCoordinator::default();
        let (first, first_guard) = coordinator.begin(true).await.unwrap();
        drop(first_guard);
        let (second, second_guard) = coordinator.begin(true).await.unwrap();
        drop(second_guard);

        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
        assert!(!coordinator.is_current(first.id()).await);
        assert!(coordinator.is_current(second.id()).await);
    }

    #[tokio::test]
    async fn a_stale_transition_cannot_finish_the_current_one() {
        let coordinator = TransitionCoordinator::default();
        let (first, first_guard) = coordinator.begin(true).await.unwrap();
        drop(first_guard);
        let (second, second_guard) = coordinator.begin(true).await.unwrap();
        drop(second_guard);

        assert!(!coordinator.finish(first.id()).await);
        assert!(coordinator.is_current(second.id()).await);
        assert!(coordinator.finish(second.id()).await);
        assert!(!coordinator.is_current(second.id()).await);
    }

    #[tokio::test]
    async fn a_background_transition_never_preempts_a_user_transition() {
        let coordinator = TransitionCoordinator::default();
        let (user, user_guard) = coordinator.begin(true).await.unwrap();
        drop(user_guard);

        assert!(coordinator.begin(false).await.is_none());
        assert!(!user.is_cancelled());
        assert!(coordinator.is_current(user.id()).await);
    }
}
