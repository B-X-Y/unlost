use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

/// Runs `work(0..count)` on up to `threads` threads, handing out indices in order.
///
/// `work` returns `false` to stop handing out further indices (used for cancelling).
/// Returns once every started call has finished.
pub(crate) fn for_each_parallel(threads: usize, count: usize, work: impl Fn(usize) -> bool + Sync) {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let worker = || loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let index = next.fetch_add(1, Ordering::Relaxed);
        if index >= count {
            break;
        }
        if !work(index) {
            stop.store(true, Ordering::Relaxed);
        }
    };

    let threads = threads.clamp(1, count.max(1));
    if threads == 1 {
        worker();
        return;
    }
    thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(worker);
        }
        worker();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn visits_every_index_once() {
        for threads in [1, 3, 8] {
            let seen = Mutex::new(Vec::new());
            for_each_parallel(threads, 100, |i| {
                seen.lock().unwrap().push(i);
                true
            });
            let mut seen = seen.into_inner().unwrap();
            seen.sort_unstable();
            assert_eq!(seen, (0..100).collect::<Vec<_>>());
        }
    }

    #[test]
    fn stops_when_work_returns_false() {
        let calls = AtomicUsize::new(0);
        for_each_parallel(1, 100, |i| {
            calls.fetch_add(1, Ordering::Relaxed);
            i < 4
        });
        assert_eq!(calls.load(Ordering::Relaxed), 5);
    }
}
