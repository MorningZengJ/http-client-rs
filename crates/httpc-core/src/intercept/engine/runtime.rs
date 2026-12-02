//! Wall-clock and interrupt-deadline guards shared by every JS phase.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Module loading (bootstrap + imports) budget.
pub(super) const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Budget per `order()` / `onRequest()` / `onResponse()` call.
pub(super) const HOOK_TIMEOUT: Duration = Duration::from_secs(5);
/// Added to the interrupt deadline so the wall-clock timeout produces
/// the friendlier message when both would fire; the interrupt only has
/// to exist as the backstop for synchronous infinite loops.
const INTERRUPT_GRACE: Duration = Duration::from_millis(500);
/// JS heap cap — scripts are trusted but mistakes happen.
pub(super) const MEMORY_LIMIT: usize = 64 * 1024 * 1024;

/// Await `work` under a wall-clock timeout while arming the runtime
/// interrupt deadline slightly beyond it. `Err(budget)` means the wall
/// clock fired (the caller renders file + phase).
pub(super) async fn run_guarded<T>(
    deadline: &Mutex<Option<Instant>>,
    budget: Duration,
    work: impl std::future::Future<Output = T>,
) -> std::result::Result<T, Duration> {
    set_deadline(deadline, Some(Instant::now() + budget + INTERRUPT_GRACE));
    let outcome = tokio::time::timeout(budget, work).await;
    set_deadline(deadline, None);
    outcome.map_err(|_| budget)
}

fn set_deadline(deadline: &Mutex<Option<Instant>>, value: Option<Instant>) {
    let mut guard = deadline.lock().unwrap_or_else(|poison| poison.into_inner());
    *guard = value;
}

pub(super) fn interrupt_handler(
    deadline: Arc<Mutex<Option<Instant>>>,
) -> Box<dyn FnMut() -> bool + Send + 'static> {
    Box::new(
        move || match *deadline.lock().unwrap_or_else(|p| p.into_inner()) {
            Some(at) => Instant::now() >= at,
            None => false,
        },
    )
}
