//! One set of read-only weights per model. Each caller verifies its own
//! resources before asking for a shared instance. No file paths, user input,
//! decoder state or translation results belong here.
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

const WARM: Duration = Duration::from_secs(90);

/// Verify even a warm request against the caller's model directory. Retain
/// the exact verified bytes only on a cold load. Streaming the check avoids
/// allocating tens of MiB for every short clip, especially in batch imports.
pub(crate) fn verified_file(
    path: &Path,
    expected: &str,
    retain: bool,
    missing: &'static str,
    corrupt: &'static str,
) -> Result<Vec<u8>, &'static str> {
    let mut file = File::open(path).map_err(|_| missing)?;
    let metadata = file.metadata().map_err(|_| corrupt)?;
    let size = metadata.len();
    if !metadata.is_file() || !(1..=48 * 1024 * 1024).contains(&size) {
        return Err(corrupt);
    }
    let mut data = Vec::new();
    let mut digest = Sha256::new();
    let mut input = (&mut file).take(size + 1);
    let length = if retain {
        data.reserve_exact(size as usize);
        input.read_to_end(&mut data).map_err(|_| corrupt)?;
        digest.update(&data);
        data.len() as u64
    } else {
        std::io::copy(&mut input, &mut digest).map_err(|_| corrupt)?
    };
    if length != size || format!("{:x}", digest.finalize()) != expected {
        return Err(corrupt);
    }
    Ok(data)
}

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

    /// Hold a strong reference while checking the files. Even if the idle
    /// interval elapses during I/O a cold load won't be needed for this call.
    pub(crate) fn current(&'static self) -> Option<Arc<T>> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let value = slot.current.upgrade()?;
        self.renew(&mut slot, &value);
        Some(value)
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
        self.renew(&mut slot, &value);
        Ok(value)
    }

    fn renew(&'static self, slot: &mut Slot<T>, value: &Arc<T>) {
        if slot.until.replace(Instant::now() + WARM).is_none() {
            // One sleeper per active model, independent of the number of
            // callers. Losing it under resource pressure only loses warmth.
            let keep = Arc::clone(value);
            if thread::Builder::new()
                .name("studio-weights".into())
                .spawn(move || self.hold(keep))
                .is_err()
            {
                slot.until = None;
            }
        }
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
    fn warm_and_cold_reads_check_the_same_contents() {
        let path = std::env::temp_dir().join(format!("dicktator-weights-{}", std::process::id()));
        let sample = vec![123; 200_003];
        let hash = format!("{:x}", Sha256::digest(&sample));
        let read = |keep| verified_file(&path, &hash, keep, "missing", "changed");
        std::fs::write(&path, &sample).unwrap();
        assert_eq!(read(true).unwrap(), sample);
        assert!(read(false).unwrap().is_empty());
        let mut changed = sample;
        changed[100_000] ^= 1;
        std::fs::write(&path, &changed).unwrap();
        assert_eq!(read(false), Err("changed"));
        assert_eq!(read(true), Err("changed"));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read(false), Err("missing"));
    }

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
