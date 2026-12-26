//! Questions and comparisons: each runs on a thread of its own, a few at once, and its answer is
//! kept for a while for the device that asked.

use anyhow::{Result, anyhow, ensure};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Readers run at once for these, beside the one that reads papers: a small computer has memory
/// for few.
const AT_ONCE: usize = 2;
/// Jobs not finished yet, past which another is refused.
const MOST: usize = 16;
/// How long an answer waits for its device, which may have gone offline.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
    /// Under way, or waiting for its turn.
    Running,
    Done(String),
    Failed(String),
}

#[derive(Default)]
struct Inner {
    last: u64,
    working: usize,
    /// Each job, and when it finished.
    states: HashMap<u64, (JobState, Option<Instant>)>,
}

#[derive(Default)]
pub struct Jobs {
    inner: Mutex<Inner>,
    turn: Condvar,
}

impl Jobs {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start `work` when its turn comes. Its answer is kept under the id returned.
    pub fn start(self: &Arc<Self>, work: impl FnOnce() -> Result<String> + Send + 'static) -> Result<u64> {
        let id = {
            let mut inner = self.lock();
            inner.states.retain(|_, (_, finished)| finished.is_none_or(|t| t.elapsed() < KEPT));
            let unfinished = inner.states.values().filter(|(_, finished)| finished.is_none()).count();
            ensure!(unfinished < MOST, "The home base has {MOST} questions and comparisons to finish first. Try again later");
            inner.last += 1;
            let id = inner.last;
            inner.states.insert(id, (JobState::Running, None));
            id
        };
        let jobs = self.clone();
        let spawned = std::thread::Builder::new().name("papyrus-job".into()).spawn(move || {
            let mut inner = jobs.turn.wait_while(jobs.lock(), |i| i.working >= AT_ONCE).unwrap_or_else(|e| e.into_inner());
            inner.working += 1;
            drop(inner);
            // A panic must not leave the device waiting, nor its place taken.
            let r = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("Something went wrong on the home base")));
            let state = match r {
                Ok(answer) => JobState::Done(answer),
                Err(e) => JobState::Failed(format!("{e:#}")),
            };
            let mut inner = jobs.lock();
            inner.working -= 1;
            inner.states.insert(id, (state, Some(Instant::now())));
            drop(inner);
            jobs.turn.notify_one();
        });
        if let Err(e) = spawned {
            self.lock().states.remove(&id);
            return Err(e.into());
        }
        Ok(id)
    }

    pub fn state(&self, id: u64) -> Option<JobState> {
        self.lock().states.get(&id).map(|(state, _)| state.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    fn finished(jobs: &Jobs, id: u64) -> JobState {
        let started = Instant::now();
        loop {
            match jobs.state(id).unwrap() {
                JobState::Running => assert!(started.elapsed() < Duration::from_secs(10), "job {id} never finished"),
                state => return state,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_few_jobs_run_at_once_and_too_many_are_refused() {
        let jobs = Arc::new(Jobs::default());
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (go, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let ids: Vec<u64> = (0..MOST)
            .map(|n| {
                let (now, most, wait) = (now.clone(), most.clone(), wait.clone());
                jobs.start(move || {
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    let _ = wait.lock().unwrap().recv();
                    now.fetch_sub(1, Ordering::SeqCst);
                    Ok(n.to_string())
                })
                .unwrap()
            })
            .collect();
        assert!(jobs.start(|| Ok(String::new())).is_err());
        drop(go);
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(finished(&jobs, *id), JobState::Done(n.to_string()));
        }
        assert!(most.load(Ordering::SeqCst) <= AT_ONCE);
        assert!(jobs.start(|| Ok(String::new())).is_ok(), "room again");
    }

    #[test]
    fn a_panic_is_a_failure_and_gives_its_place_back() {
        let jobs = Arc::new(Jobs::default());
        for _ in 0..AT_ONCE + 1 {
            let id = jobs.start(|| panic!("a test's panic")).unwrap();
            assert!(matches!(finished(&jobs, id), JobState::Failed(_)));
        }
        let id = jobs.start(|| Ok("still here".into())).unwrap();
        assert_eq!(finished(&jobs, id), JobState::Done("still here".into()));
    }

    #[test]
    fn an_old_answer_is_forgotten() {
        let jobs = Arc::new(Jobs::default());
        let id = jobs.start(|| Ok("old".into())).unwrap();
        finished(&jobs, id);
        let Some(long_ago) = Instant::now().checked_sub(KEPT) else { return };
        jobs.lock().states.get_mut(&id).unwrap().1 = Some(long_ago);
        jobs.start(|| Ok("new".into())).unwrap();
        assert_eq!(jobs.state(id), None);
    }
}
