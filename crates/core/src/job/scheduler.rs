use crate::performance::PerformanceLimits;
use anyhow::{Result, ensure};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

thread_local! {
    static IN_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn check_entry() -> Result<()> {
    ensure!(
        !IN_CALLBACK.get(),
        "Ein Stapel-Callback kann auf demselben Thread keine weitere Planung oder Verarbeitung starten"
    );
    Ok(())
}

pub(super) fn call_listener(f: impl FnOnce()) {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            IN_CALLBACK.set(self.0);
        }
    }
    let _restore = Restore(IN_CALLBACK.replace(true));
    f();
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot {
    owner: std::thread::ThreadId,
    bytes: u64,
    threads_limit: usize,
    ram_limit: u64,
}

impl Slot {
    fn fits(self, active: &[Self]) -> bool {
        let threads = active.len() + 1;
        let bytes = active
            .iter()
            .fold(self.bytes, |total, slot| total.saturating_add(slot.bytes));
        std::iter::once(&self)
            .chain(active)
            .all(|s| threads <= s.threads_limit && bytes <= s.ram_limit)
    }
}

static ACTIVE: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
static ROOM: Condvar = Condvar::new();

pub(crate) fn current_reservation() -> Option<u64> {
    let owner = std::thread::current().id();
    ACTIVE
        .lock()
        .unwrap()
        .iter()
        .find(|slot| slot.owner == owner)
        .map(|slot| slot.bytes)
}

#[derive(Default)]
pub(super) struct JobUsage {
    active: AtomicUsize,
    bytes: AtomicU64,
    pub peak_active: AtomicUsize,
    pub peak_bytes: AtomicU64,
}

pub(super) struct Reservation<'a> {
    slot: Slot,
    usage: Option<&'a JobUsage>,
}

impl<'a> Reservation<'a> {
    pub(super) fn acquire(
        limits: &PerformanceLimits,
        bytes: u64,
        cancelled: &AtomicBool,
        usage: Option<&'a JobUsage>,
    ) -> Option<Self> {
        debug_assert!(bytes <= limits.ram_budget_bytes);
        let slot = Slot {
            owner: std::thread::current().id(),
            bytes,
            threads_limit: limits.max_threads,
            ram_limit: limits.ram_budget_bytes,
        };
        let mut active = ACTIVE.lock().unwrap();
        loop {
            if cancelled.load(Ordering::Acquire) {
                return None;
            }
            if slot.fits(&active) {
                active.push(slot);
                if let Some(stats) = usage {
                    let count = stats.active.fetch_add(1, Ordering::Relaxed) + 1;
                    stats.peak_active.fetch_max(count, Ordering::Relaxed);
                    let memory = stats.bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
                    stats.peak_bytes.fetch_max(memory, Ordering::Relaxed);
                }
                return Some(Self { slot, usage });
            }
            // External cancellation is an AtomicBool shared by existing API callers.
            active = ROOM
                .wait_timeout(active, Duration::from_millis(50))
                .unwrap()
                .0;
        }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        let index = active
            .iter()
            .position(|s| *s == self.slot)
            .expect("reserved slot");
        active.swap_remove(index);
        if let Some(usage) = self.usage {
            usage.bytes.fetch_sub(self.slot.bytes, Ordering::Relaxed);
            usage.active.fetch_sub(1, Ordering::Relaxed);
        }
        ROOM.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_jobs_share_both_resource_caps() {
        let small = Slot {
            owner: std::thread::current().id(),
            bytes: 40,
            threads_limit: 2,
            ram_limit: 100,
        };
        let large = Slot {
            owner: std::thread::current().id(),
            bytes: 70,
            threads_limit: 16,
            ram_limit: 800,
        };
        assert!(small.fits(&[small]));
        assert!(!small.fits(&[small, small]));
        assert!(!large.fits(&[small]));
        assert!(!small.fits(&[large]));
        assert!(large.fits(&[large, large]));
    }
}
