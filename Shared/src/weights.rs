//! One set of read-only weights per model. Each caller verifies its own
//! resources before asking for a shared instance. No file paths, user input,
//! decoder state or translation results belong here.
use std::{
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

const WARM: Duration = Duration::from_secs(90);

pub(crate) struct Weights<T>(Mutex<Slot<T>>);

struct Slot<T> {
    current: Weak<T>,
    until: Option<Instant>,
}

impl<T: Send + Sync + 'static> Weights<T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(Slot {
            current: Weak::new(),
            until: None,
        }))
    }

    pub(crate) fn get(
        &'static self,
        build: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<Arc<T>, &'static str> {
        // Serialize initialization only within one direction. A failed load
        // leaves the slot empty, and the next attempt can try again.
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let value = if let Some(cached) = slot.current.upgrade() {
            cached
        } else {
            let value = Arc::new(build()?);
            slot.current = Arc::downgrade(&value);
            value
        };
        if slot.until.replace(Instant::now() + WARM).is_none() {
            // One sleeper per active model, independent of the number of
            // callers. Losing it under resource pressure only loses warmth.
            let keep = Arc::clone(&value);
            if thread::Builder::new()
                .name("studio-weights".into())
                .spawn(move || self.hold(keep))
                .is_err()
            {
                slot.until = None;
            }
        }
        Ok(value)
    }

    fn hold(&self, weights: Arc<T>) {
        loop {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            if let Some(until) = slot.until
                && until > now
            {
                drop(slot);
                thread::sleep(until - now);
            } else {
                slot.until = None;
                break;
            }
        }
        // A long recording or an active dictation engine can still own the
        // weights. Keep the weak link so the next job can borrow them.
        drop(weights);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn failed_load_can_retry_and_concurrent_workers_share_one_model() {
        static CACHE: Weights<u32> = Weights::new();
        let count = AtomicUsize::new(0);
        assert_eq!(CACHE.get(|| Err("missing")).unwrap_err(), "missing");
        let results = thread::scope(|s| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        CACHE
                            .get(|| {
                                count.fetch_add(1, Ordering::Relaxed);
                                Ok(42)
                            })
                            .unwrap()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(results.iter().all(|w| Arc::ptr_eq(w, &results[0])));
        drop(results);
        assert_eq!(*CACHE.get(|| Err("unnecessary reload")).unwrap(), 42);
    }
}
