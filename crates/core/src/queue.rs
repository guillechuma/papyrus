//! The reading queue: papers waiting to be read, the one being read, and those finished this
//! session. Shared by the pipeline ([`run`], on a thread of its own), which takes papers from
//! it, and whoever shows it (the window, a server) and can pause it, reorder it, or stop a
//! reading.

use crate::library::{Config, Library};
use crate::model::Status;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How many finished readings are remembered.
const DONE_KEPT: usize = 30;

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Process(i64),
    /// Read again from the saved text, with this model and effort.
    Reread(i64, String, String),
}

impl Job {
    pub fn id(&self) -> i64 {
        match self {
            Job::Process(id) | Job::Reread(id, ..) => *id,
        }
    }
}

/// The paper being read now.
#[derive(Clone, Debug)]
pub struct Running {
    pub id: i64,
    pub started: Instant,
    pub model: String,
    pub effort: String,
}

/// A reading that ended this session.
#[derive(Clone, Debug)]
pub struct Done {
    pub id: i64,
    pub took: Duration,
    pub model: String,
    pub effort: String,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Read,
    Failed,
    Stopped,
}

/// What the window shows of the queue.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub waiting: Vec<i64>,
    pub running: Option<Running>,
    pub paused: bool,
    pub done: Vec<Done>,
}

impl View {
    /// Where a paper stands: 0 being read, 1… waiting, `None` not in the queue.
    pub fn place(&self, id: i64) -> Option<usize> {
        if self.running.as_ref().is_some_and(|r| r.id == id) {
            return Some(0);
        }
        self.waiting.iter().position(|w| *w == id).map(|i| i + 1)
    }
}

#[derive(Default)]
pub struct State {
    pub waiting: VecDeque<Job>,
    pub running: Option<Running>,
    pub paused: bool,
    /// Newest first.
    pub done: VecDeque<Done>,
}

#[derive(Default)]
pub struct Queue {
    state: Mutex<State>,
    ready: Condvar,
    stop: Arc<AtomicBool>,
}

impl Queue {
    pub fn new() -> Arc<Queue> {
        Arc::new(Queue::default())
    }

    /// A look at the queue (hold it only briefly: the pipeline waits on it).
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The flag that stops the reading in progress.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    /// Add a reading at the end, unless the paper is already waiting or being read (a reread
    /// replaces a plain reading that waits, since it says how to read).
    pub fn push(&self, job: Job) {
        let mut s = self.state();
        let id = job.id();
        if s.running.as_ref().is_some_and(|r| r.id == id) {
            return;
        }
        if let Some(i) = s.waiting.iter().position(|j| j.id() == id) {
            if matches!(job, Job::Reread(..)) {
                s.waiting[i] = job;
            }
            return;
        }
        s.waiting.push_back(job);
        self.ready.notify_all();
    }

    /// Take the next reading, waiting while the queue is empty or paused. Marks it running.
    pub fn take(&self, model: impl Fn(&Job) -> (String, String)) -> Job {
        let mut s = self.state();
        loop {
            if !s.paused
                && let Some(job) = s.waiting.pop_front()
            {
                let (m, e) = model(&job);
                s.running = Some(Running { id: job.id(), started: Instant::now(), model: m, effort: e });
                self.stop.store(false, Ordering::Relaxed);
                return job;
            }
            s = self.ready.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The running reading ended.
    pub fn finish(&self, outcome: Outcome) {
        let mut s = self.state();
        if let Some(r) = s.running.take() {
            s.done.push_front(Done { id: r.id, took: r.started.elapsed(), model: r.model, effort: r.effort, outcome });
            s.done.truncate(DONE_KEPT);
        }
        self.stop.store(false, Ordering::Relaxed);
    }

    /// Whether the reading in progress was asked to stop.
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Stop the reading in progress, if it is this paper's.
    pub fn stop(&self, id: i64) -> bool {
        let s = self.state();
        let hit = s.running.as_ref().is_some_and(|r| r.id == id);
        if hit {
            self.stop.store(true, Ordering::Relaxed);
        }
        hit
    }

    /// Take papers out of the waiting line. Returns those that were waiting.
    pub fn remove(&self, ids: &[i64]) -> Vec<i64> {
        let mut s = self.state();
        let mut gone = Vec::new();
        s.waiting.retain(|j| {
            let hit = ids.contains(&j.id());
            if hit {
                gone.push(j.id());
            }
            !hit
        });
        gone
    }

    /// Move a waiting paper to the front.
    pub fn next(&self, id: i64) {
        let mut s = self.state();
        if let Some(i) = s.waiting.iter().position(|j| j.id() == id)
            && let Some(job) = s.waiting.remove(i)
        {
            s.waiting.push_front(job);
        }
    }

    /// A copy for drawing the window.
    pub fn view(&self) -> View {
        let s = self.state();
        View { waiting: s.waiting.iter().map(Job::id).collect(), running: s.running.clone(), paused: s.paused, done: s.done.iter().cloned().collect() }
    }

    pub fn set_paused(&self, paused: bool) {
        self.state().paused = paused;
        self.ready.notify_all();
    }
}

/// What the pipeline reports as it reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A paper's status changed, with a line on what is happening.
    Progress(i64, Status, String),
    /// A paper's reading ended.
    Finished(i64, Outcome),
    /// Something went wrong outside any one paper (the library didn't open).
    Error(String),
}

/// Put a paper whose reading was stopped, or that was taken out of the queue, back as it was:
/// read if it has a reading, otherwise not read yet.
pub fn settle(lib: &Library, id: i64) -> Status {
    let status = match lib.db.paper(id) {
        Ok(p) if p.summary.is_some() => Status::Ready,
        _ => Status::Unread,
    };
    let _ = lib.db.set_status(id, status, None);
    status
}

/// The model and effort a job is read with, as the queue shows them. Settings are read per
/// paper, so a change applies to the next one.
fn reading_with(job: &Job) -> (String, String) {
    let c = Config::load();
    let pick = |chosen: &str, setting: String| if chosen.trim().is_empty() { setting } else { chosen.trim().to_string() };
    match job {
        Job::Reread(_, m, e) => (pick(m, c.reading_model()), pick(e, c.reading_effort())),
        Job::Process(_) => (c.reading_model(), c.reading_effort()),
    }
}

/// Read papers from `queue` one at a time, for ever: call it on a thread of its own. Each
/// reading opens the library at `root` afresh, so settings and edits made meanwhile apply.
pub fn run(root: &Path, queue: &Queue, on: &mut dyn FnMut(Event)) -> ! {
    crate::agent::stop_with(queue.stop_flag());
    loop {
        let job = queue.take(reading_with);
        let id = job.id();
        let lib = match Library::open(root) {
            Ok(l) => l,
            Err(e) => {
                queue.finish(Outcome::Failed);
                on(Event::Error(format!("{e:#}")));
                on(Event::Finished(id, Outcome::Failed));
                continue;
            }
        };
        // A malformed PDF must not take the queue down with it.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut progress = |status: Status, msg: &str| on(Event::Progress(id, status, msg.to_string()));
            match &job {
                Job::Process(_) => lib.process(id, &mut progress),
                Job::Reread(_, model, effort) => lib.reread(id, Some(model), Some(effort), &mut progress),
            }
        }));
        if r.is_err() {
            let msg = "Papyrus crashed while reading this paper (the PDF may be malformed). Try another copy of the PDF.";
            let _ = lib.db.set_status(id, Status::Failed, Some(msg));
            on(Event::Progress(id, Status::Failed, msg.into()));
        }
        let status = lib.db.paper(id).map(|p| p.status).unwrap_or(Status::Failed);
        let outcome = if queue.stopping() && status != Status::Ready {
            // Put it back as it was before the reading started.
            let back = settle(&lib, id);
            on(Event::Progress(id, back, crate::agent::STOPPED.into()));
            Outcome::Stopped
        } else if status == Status::Ready {
            Outcome::Read
        } else {
            Outcome::Failed
        };
        queue.finish(outcome);
        on(Event::Finished(id, outcome));
    }
}

/// "45 s", "3 min 12 s", "1 h 4 min".
pub fn duration(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(_: &Job) -> (String, String) {
        ("opus".into(), "medium".into())
    }

    #[test]
    fn the_pipeline_reports_a_reading_that_fails_and_goes_on() {
        let root = std::env::temp_dir().join(format!("papyrus-queue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let q = Queue::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let (q2, r2) = (q.clone(), root.clone());
        std::thread::spawn(move || run(&r2, &q2, &mut |e| tx.send(e).unwrap()));
        q.push(Job::Process(999));
        q.push(Job::Process(998));
        let finished: Vec<Event> = rx.iter().filter(|e| matches!(e, Event::Finished(..))).take(2).collect();
        assert_eq!(finished, vec![Event::Finished(999, Outcome::Failed), Event::Finished(998, Outcome::Failed)], "no such papers: both fail, in order");
        assert!(q.view().running.is_none() && q.view().done.len() == 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn queue_orders_dedupes_and_pauses() {
        let q = Queue::new();
        q.push(Job::Process(1));
        q.push(Job::Process(2));
        q.push(Job::Process(1));
        q.push(Job::Reread(2, "sonnet".into(), "high".into()));
        q.push(Job::Process(3));
        assert_eq!(q.view().waiting, vec![1, 2, 3]);
        q.next(3);
        assert_eq!(q.view().waiting, vec![3, 1, 2]);
        assert_eq!(q.take(model), Job::Process(3));
        q.push(Job::Process(3));
        assert_eq!(q.view().waiting, vec![1, 2], "a paper being read isn't queued again");
        assert!(q.stop(3) && q.stopping() && !q.stop(1));
        q.finish(Outcome::Stopped);
        assert!(!q.stopping());
        assert_eq!(q.state().done[0].outcome, Outcome::Stopped);
        assert_eq!(q.remove(&[1, 9]), vec![1]);

        q.set_paused(true);
        let q2 = q.clone();
        let t = std::thread::spawn(move || q2.take(model));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished(), "paused: nothing is taken");
        q.set_paused(false);
        assert_eq!(t.join().unwrap(), Job::Reread(2, "sonnet".into(), "high".into()));
    }

    #[test]
    fn durations_read_well() {
        assert_eq!(duration(Duration::from_secs(45)), "45 s");
        assert_eq!(duration(Duration::from_secs(192)), "3 min 12 s");
        assert_eq!(duration(Duration::from_secs(3840)), "1 h 4 min");
    }
}
