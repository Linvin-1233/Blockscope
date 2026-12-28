use super::{
    GpuPageMesher,
    ram::{HostGeometry, build_pages},
};
use crate::{RenderError, RenderOptions};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const MAX_PENDING_PAGES: usize = 256;

// The producer owns all meshing state and only locks while handing off records.
// A separate error slot ensures a failure is never stuck behind a full queue.
struct State<T> {
    queue: VecDeque<(T, u64)>,
    bytes: u64,
    cancelled: bool,
    error: Option<RenderError>,
}

struct Mailbox<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    max_bytes: u64,
}

impl<T> Mailbox<T> {
    fn new(max_bytes: u64) -> Self {
        Self {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                bytes: 0,
                cancelled: false,
                error: None,
            }),
            changed: Condvar::new(),
            max_bytes,
        }
    }

    fn push(&self, value: T, bytes: u64) -> Result<bool, RenderError> {
        if bytes > self.max_bytes {
            return Err(RenderError::too_large(
                "one page exceeds the pending geometry budget",
            ));
        }
        let mut state = self.state.lock().unwrap();
        while !state.cancelled
            && (state.queue.len() >= MAX_PENDING_PAGES || bytes > self.max_bytes - state.bytes)
        {
            state = self.changed.wait(state).unwrap();
        }
        if state.cancelled {
            return Ok(false);
        }
        state.bytes += bytes;
        state.queue.push_back((value, bytes));
        Ok(true)
    }

    fn poll(&self) -> Result<Option<T>, RenderError> {
        let mut state = self.state.lock().unwrap();
        if let Some(error) = &state.error {
            return Err(error.clone());
        }
        let result = state.queue.pop_front().map(|(value, bytes)| {
            state.bytes -= bytes;
            value
        });
        self.changed.notify_one();
        Ok(result)
    }

    fn cancel(&self) {
        self.state.lock().unwrap().cancelled = true;
        self.changed.notify_all();
    }
}

pub(super) struct GeometryWorker {
    mailbox: Arc<Mailbox<HostGeometry>>,
    bytes: Arc<AtomicU64>,
}

pub(super) struct PreparationBudget {
    pub(super) initial_bytes: u64,
    pub(super) total_limit: u64,
    pub(super) pending_limit: u64,
}

impl GeometryWorker {
    pub(super) fn start(
        mut mesher: GpuPageMesher<'static>,
        origins: Arc<Vec<[i32; 3]>>,
        start: usize,
        options: RenderOptions,
        frame_origin: [i32; 3],
        budget: PreparationBudget,
        wakeup: Box<dyn Fn() + Send>,
    ) -> Result<Self, RenderError> {
        let mailbox = Arc::new(Mailbox::new(budget.pending_limit));
        let bytes = Arc::new(AtomicU64::new(budget.initial_bytes));
        let producer = Arc::clone(&mailbox);
        let charged = Arc::clone(&bytes);
        std::thread::Builder::new()
            .name("blockscope geometry".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<(), RenderError> {
                        // Only scratch meshes may be in flight in other lanes.
                        // Encode one completed page at a time under this budget.
                        build_pages(
                            &mut mesher,
                            &origins[start..],
                            options.threads,
                            std::convert::identity,
                            |page| {
                                if producer.state.lock().unwrap().cancelled {
                                    return Ok(false);
                                }
                                let geometry = HostGeometry::encode(page, &options, frame_origin);
                                let charge = geometry.bytes();
                                let current = charged.load(Ordering::Relaxed);
                                if charge > budget.total_limit - current {
                                    return Err(RenderError::too_large(format!(
                                        "RAM geometry exceeds {} MiB",
                                        budget.total_limit >> 20
                                    )));
                                }
                                // The consumer may release bytes while we mesh.
                                charged.fetch_add(charge, Ordering::Relaxed);
                                if !producer.push(geometry, charge)? {
                                    return Ok(false);
                                }
                                wakeup();
                                Ok(true)
                            },
                        )
                    },
                ));
                let error = match result {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error),
                    Err(_) => Some(RenderError::invalid("background geometry worker panicked")),
                };
                if let Some(error) = error {
                    producer
                        .state
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .error = Some(error);
                    wakeup();
                }
            })
            .map_err(|e| RenderError::unavailable(format!("cannot start geometry worker: {e}")))?;
        Ok(Self { mailbox, bytes })
    }

    pub(super) fn poll(&self) -> Result<Option<HostGeometry>, RenderError> {
        self.mailbox.poll()
    }
    pub(super) fn release_bytes(&self, saved: u64) {
        self.bytes.fetch_sub(saved, Ordering::Relaxed);
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
}

impl Drop for GeometryWorker {
    fn drop(&mut self) {
        self.mailbox.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn queued_bytes_and_page_count_apply_backpressure_until_consumed() {
        for (limit, count, bytes) in [(8, 2, 4), (1024, MAX_PENDING_PAGES, 1)] {
            let mailbox = Arc::new(Mailbox::new(limit));
            for page in 0..count {
                mailbox.push(page, bytes).unwrap();
            }
            let producer = Arc::clone(&mailbox);
            let (done, result) = mpsc::channel();
            let worker = std::thread::spawn(move || done.send(producer.push(count, 1)).unwrap());
            assert!(result.recv_timeout(Duration::from_millis(20)).is_err());
            assert_eq!(mailbox.poll().unwrap(), Some(0));
            assert!(
                result
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap()
            );
            worker.join().unwrap();
            for page in 1..=count {
                assert_eq!(mailbox.poll().unwrap(), Some(page));
            }
            assert_eq!(mailbox.poll().unwrap(), None);
        }
    }

    #[test]
    fn cancelling_a_full_queue_wakes_the_producer_without_a_consumer() {
        let mailbox = Arc::new(Mailbox::new(1));
        mailbox.push(1, 1).unwrap();
        let producer = Arc::clone(&mailbox);
        let (done, result) = mpsc::channel();
        let worker = std::thread::spawn(move || done.send(producer.push(2, 1)).unwrap());
        mailbox.cancel();
        assert!(
            !result
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap()
        );
        worker.join().unwrap();
        assert!(
            mailbox.push(3, 2).is_err(),
            "oversized pages fail without waiting"
        );
    }
}
