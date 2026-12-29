//! The thread that does the long work of one plugin instance: analysing a take, computing the
//! corrected notes, restoring a saved take.
//!
//! The plugin owns it and ends it when the host destroys the instance. The host's own background
//! executor is not handed to the interface: it holds the instance itself, so an interface that
//! keeps it keeps the instance alive for ever, and its threads still run when the host unloads the
//! library.

use crate::capture::Shared;
use crate::persist::SavedTake;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;

/// How many tasks may wait. One more is turned down rather than waited for.
const WAITING: usize = 256;

pub enum Task {
    Analyze,
    /// Recomputes the playback after a note was moved.
    Render,
    /// Prepares the note the user wants to hear alone.
    Audition,
    /// Restores the take the host handed over, unless a later one arrived meanwhile.
    Restore(Box<SavedTake>, u64),
}

enum Message {
    Task(Task),
    Stop,
}

pub struct Worker {
    queue: SyncSender<Message>,
    thread: Option<JoinHandle<()>>,
}

/// What the interface and the saved state hold to give the worker something to do.
#[derive(Clone)]
pub struct Hand(SyncSender<Message>);

impl Worker {
    pub fn new(shared: Arc<Shared>) -> Self {
        let (queue, tasks) = sync_channel(WAITING);
        let thread = std::thread::Builder::new()
            .name("tessiture".to_owned())
            .spawn(move || work(&shared, &tasks))
            .ok();
        Self { queue, thread }
    }

    pub fn hand(&self) -> Hand {
        Hand(self.queue.clone())
    }
}

impl Drop for Worker {
    /// Waits for the task in progress: the thread must be gone before the library can be.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            if self.queue.send(Message::Stop).is_ok() {
                let _ = thread.join();
            }
        }
    }
}

impl Hand {
    /// Hands a task over without waiting. `false` if too many are waiting already, or if the
    /// plugin is gone.
    pub fn run(&self, task: Task) -> bool {
        self.0.try_send(Message::Task(task)).is_ok()
    }

    /// Hands a task over, waiting for room if need be. Not for the audio thread.
    pub fn must_run(&self, task: Task) -> bool {
        self.0.send(Message::Task(task)).is_ok()
    }
}

fn work(shared: &Shared, tasks: &Receiver<Message>) {
    while let Ok(Message::Task(task)) = tasks.recv() {
        match task {
            Task::Analyze => shared.analyze_capture(),
            Task::Render => shared.render(),
            Task::Audition => shared.audition(),
            Task::Restore(saved, number) => shared.restore_if_latest(&saved, number),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin that goes away takes its thread with it, and what is still held by the interface
    /// no longer reaches anything.
    #[test]
    fn the_thread_ends_with_the_worker() {
        let shared = Arc::new(Shared::new());
        let worker = Worker::new(shared.clone());
        let hand = worker.hand();
        assert!(hand.run(Task::Render));
        drop(worker);
        assert_eq!(Arc::strong_count(&shared), 1, "the thread still holds the shared state");
        assert!(!hand.run(Task::Render));
        assert!(!hand.must_run(Task::Render));
    }
}
