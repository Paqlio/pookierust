use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use std::time::Instant;

use tokio::sync::Semaphore;

fn render_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| {
        let permits = crate::config_snapshot().wrapped_max_renders.clamp(1, 8) as usize;
        Semaphore::new(permits)
    })
}

fn max_queued() -> usize {
    static MAX: OnceLock<usize> = OnceLock::new();
    *MAX.get_or_init(|| crate::config_snapshot().wrapped_max_queued.clamp(1, 256) as usize)
}

fn queued() -> &'static AtomicUsize {
    static QUEUED: AtomicUsize = AtomicUsize::new(0);
    &QUEUED
}

struct QueueGuard;

impl Drop for QueueGuard {
    fn drop(&mut self) {
        let remaining = queued().fetch_sub(1, Ordering::SeqCst).saturating_sub(1);
        crate::metrics::metrics()
            .render_pending
            .store(remaining as u64, Ordering::Relaxed);
    }
}

pub async fn render<F, R>(task: F) -> Option<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    let pending = queued().fetch_add(1, Ordering::SeqCst) + 1;
    crate::metrics::metrics()
        .render_pending
        .store(pending as u64, Ordering::Relaxed);
    crate::metrics::metrics()
        .render_pending_max
        .fetch_max(pending as u64, Ordering::Relaxed);
    if pending > max_queued() {
        queued().fetch_sub(1, Ordering::SeqCst);
        crate::metrics::metrics()
            .render_rejected
            .fetch_add(1, Ordering::Relaxed);
        crate::metrics::metrics()
            .render_pending
            .store(pending.saturating_sub(1) as u64, Ordering::Relaxed);
        return None;
    }
    let _guard = QueueGuard;
    let queued_at = Instant::now();
    let _permit = render_semaphore().acquire().await.ok()?;
    crate::metrics::metrics()
        .render_queue
        .record(queued_at.elapsed());
    crate::metrics::metrics()
        .render_total
        .fetch_add(1, Ordering::Relaxed);
    let active = crate::metrics::metrics()
        .render_active
        .fetch_add(1, Ordering::Relaxed)
        + 1;
    let _active = ActiveGuard(active);
    let started = Instant::now();
    let result = tokio::task::spawn_blocking(task).await.ok();
    crate::metrics::metrics().render.record(started.elapsed());
    result
}

struct ActiveGuard(u64);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let _ = self.0;
        crate::metrics::metrics()
            .render_active
            .fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn spawn_blocking<F>(task: F)
where
    F: FnOnce() + Send + 'static,
{
    drop(tokio::task::spawn_blocking(task));
}
