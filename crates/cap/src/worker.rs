//! One thread for slow work, such as writing files. Jobs run in the order in which they were given.

use std::{
    sync::mpsc::{self, Sender},
    thread::JoinHandle,
};

type Job = Box<dyn FnOnce() + Send>;

pub struct Worker {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn new() -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new().name("worker".into()).spawn(move || {
            for job in queue {
                job();
            }
        })?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread) })
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Box::new(job));
        }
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
        let worker = Worker::new().unwrap();
        for n in 0..50 {
            let done = done.clone();
            worker.run(move || done.lock().unwrap().push(n));
        }
        drop(worker);
        assert_eq!(*done.lock().unwrap(), (0..50).collect::<Vec<_>>());
    }
}
