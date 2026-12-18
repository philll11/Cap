//! One thread for slow work, such as writing files. Jobs run in the order in which they were given.

use std::{
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW};

/// How often a thread that waits for jobs looks at its messages.
const PATIENCE: Duration = Duration::from_millis(10);

type Job = Box<dyn FnOnce() + Send>;

/// A way to give a worker jobs from another thread.
#[derive(Clone)]
pub struct Queue(Sender<Job>);

impl Queue {
    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.0.send(Box::new(job));
    }
}

pub struct Worker {
    jobs: Option<Queue>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn new(name: &str) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
            for job in queue {
                job();
            }
        })?;
        Ok(Self { jobs: Some(Queue(jobs)), thread: Some(thread) })
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            jobs.run(job);
        }
    }

    pub fn queue(&self) -> Queue {
        self.jobs.clone().expect("the queue exists until the worker ends")
    }

    /// Waits until every job so far is done, at most until `end`. Returns whether they are.
    ///
    /// Emptying the clipboard sends a message to the window that filled it, and waits for the answer. So the thread
    /// with that window has to keep answering while it waits here.
    pub fn finish(&self, end: Option<Instant>) -> bool {
        let (done, is_done) = mpsc::channel::<()>();
        self.run(move || drop(done));
        while end.is_none_or(|end| Instant::now() < end) {
            if is_done.recv_timeout(PATIENCE) == Err(RecvTimeoutError::Disconnected) {
                return true;
            }
            let mut message = MSG::default();
            // SAFETY: `message` outlives the call, which only delivers what other threads are waiting for.
            let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE) };
        }
        false
    }
}

/// Finishes every job, so that a screenshot taken just before quitting is still saved.
impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn every_job_runs_in_order_before_the_worker_ends() {
        let done = Arc::new(Mutex::new(Vec::new()));
        let worker = Worker::new("test").unwrap();
        for n in 0..50 {
            let done = done.clone();
            worker.run(move || done.lock().unwrap().push(n));
        }
        drop(worker);
        assert_eq!(*done.lock().unwrap(), (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn waiting_ends_with_the_last_job_or_at_the_limit() {
        let worker = Worker::new("test").unwrap();
        let (release, held) = mpsc::channel::<()>();
        worker.run(move || _ = held.recv());
        assert!(!worker.finish(Some(Instant::now() + Duration::from_millis(30))));
        drop(release);
        assert!(worker.finish(None));
    }
}
