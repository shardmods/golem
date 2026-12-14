//! A small worker pool for work that blocks (HTTP to Mojang's session and services servers,
//! resource-pack downloads, DNS). The client state machine never blocks: it states what it needs,
//! the driver runs it here and delivers the result back on the bot's own shard thread
//! (`ShardHandle::blocking`).

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

type Job = Box<dyn FnOnce() + Send>;

pub struct Pool {
    tx: Mutex<Sender<Job>>,
}

impl Pool {
    pub fn new(threads: usize) -> Arc<Pool> {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..threads.max(1) {
            let rx = rx.clone();
            std::thread::Builder::new()
                .name(format!("golem-blocking-{i}"))
                .spawn(move || loop {
                    let job = match rx.lock().unwrap().recv() {
                        Ok(j) => j,
                        Err(_) => return,
                    };
                    // A panicking job must not take the worker with it.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                })
                .expect("spawn worker");
        }
        Arc::new(Pool { tx: Mutex::new(tx) })
    }
    pub fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.tx.lock().unwrap().send(Box::new(job));
    }
}
