//! Turns every "approve all" switch off once no dashboard has been attached
//! for `approve_all::ABSENCE_GRACE` (the person left the desk). A reload or a
//! short reconnect inside the grace keeps the switches.
use crate::{
    application::approval_rules::ApprovalRules,
    approval::approve_all::ABSENCE_GRACE,
    process::Cancellation,
    terminal::session::{SessionEngine, UiPresence},
};
use std::sync::Arc;
use tokio::sync::watch;
pub(super) struct ApproveAllGuard {
    cancel: Cancellation,
    join: Option<tokio::task::JoinHandle<()>>,
}
impl ApproveAllGuard {
    pub fn start(core: Arc<SessionEngine>, rules: Arc<ApprovalRules>) -> Self {
        let cancel = Cancellation::default();
        let join = tokio::spawn(watch_absence(
            core.subscribe_ui_presence(),
            cancel.clone(),
            move || rules.clear_approve_all(),
        ));
        Self {
            cancel,
            join: Some(join),
        }
    }
    pub async fn stop_and_join(mut self) {
        self.cancel.cancel();
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}
impl Drop for ApproveAllGuard {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(join) = self.join.take() {
            join.abort();
        }
    }
}
async fn watch_absence(
    mut presence: watch::Receiver<UiPresence>,
    stop: Cancellation,
    on_absent: impl Fn(),
) {
    // The absence (presence generation) already handled; its deadline is not
    // waited on again until the presence changes.
    let mut handled = None;
    loop {
        let ui = *presence.borrow_and_update();
        let deadline = ui
            .disconnected_at
            .filter(|_| handled != Some(ui.generation))
            .and_then(|at| at.checked_add(ABSENCE_GRACE));
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            changed = presence.changed() => if changed.is_err() { break; },
            _ = async { match deadline { Some(at) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => {
                handled = Some(ui.generation);
                // A dashboard that came back meanwhile changed the generation;
                // only the same absence turns it off.
                let now = *presence.borrow();
                if now.generation == ui.generation && now.count == 0 {
                    on_absent();
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn publish(sender: &watch::Sender<UiPresence>, count: usize) {
        sender.send_modify(|presence| {
            presence.generation = presence.generation.wrapping_add(1);
            presence.count = count;
            presence.disconnected_at = (count == 0).then(tokio::time::Instant::now);
        });
    }
    async fn settle() {
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
    }
    fn start() -> (
        watch::Sender<UiPresence>,
        Arc<AtomicUsize>,
        Cancellation,
        tokio::task::JoinHandle<()>,
    ) {
        let (sender, receiver) = watch::channel(UiPresence::default());
        let cleared = Arc::new(AtomicUsize::new(0));
        let count = cleared.clone();
        let stop = Cancellation::default();
        let join = tokio::spawn(watch_absence(receiver, stop.clone(), move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        (sender, cleared, stop, join)
    }

    #[tokio::test(start_paused = true)]
    async fn the_dashboard_gone_for_the_grace_turns_it_off_once() {
        let (sender, cleared, stop, join) = start();
        publish(&sender, 1);
        settle().await;
        publish(&sender, 0);
        settle().await;
        tokio::time::advance(ABSENCE_GRACE - Duration::from_secs(1)).await;
        settle().await;
        assert_eq!(cleared.load(Ordering::SeqCst), 0);
        tokio::time::advance(Duration::from_secs(2)).await;
        settle().await;
        assert_eq!(cleared.load(Ordering::SeqCst), 1);
        tokio::time::advance(ABSENCE_GRACE * 3).await;
        settle().await;
        assert_eq!(cleared.load(Ordering::SeqCst), 1, "one absence, one clear");
        stop.cancel();
        join.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_reload_inside_the_grace_keeps_it_on() {
        let (sender, cleared, stop, join) = start();
        publish(&sender, 1);
        settle().await;
        publish(&sender, 0);
        settle().await;
        tokio::time::advance(Duration::from_secs(5)).await;
        publish(&sender, 1);
        settle().await;
        tokio::time::advance(ABSENCE_GRACE * 2).await;
        settle().await;
        assert_eq!(cleared.load(Ordering::SeqCst), 0);
        stop.cancel();
        join.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_hub_no_dashboard_ever_opened_has_nothing_to_wait_for() {
        let (_sender, cleared, stop, join) = start();
        tokio::time::advance(ABSENCE_GRACE * 2).await;
        settle().await;
        assert_eq!(cleared.load(Ordering::SeqCst), 0);
        stop.cancel();
        join.await.unwrap();
    }
}
