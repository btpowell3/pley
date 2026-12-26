//! Wakes the window at a time. Its wait takes no limit of its own, and an idle app must use no
//! processor time, so one thread sleeps until the time the window was last given.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use pley_base::Waker;

struct State {
    at: Option<Instant>,
    over: bool,
}

pub struct Alarm {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Alarm {
    pub fn new(waker: Waker) -> Alarm {
        let shared = Arc::new((Mutex::new(State { at: None, over: false }), Condvar::new()));
        let theirs = shared.clone();
        let started = thread::Builder::new().name("pley-alarm".into()).spawn(move || {
            let (state, changed) = &*theirs;
            let mut s = state.lock().unwrap_or_else(PoisonError::into_inner);
            while !s.over {
                let now = Instant::now();
                s = match s.at {
                    Some(at) if at <= now => {
                        s.at = None;
                        waker.wake();
                        s
                    }
                    Some(at) => changed.wait_timeout(s, at - now).unwrap_or_else(PoisonError::into_inner).0,
                    None => changed.wait(s).unwrap_or_else(PoisonError::into_inner),
                };
            }
        });
        if let Err(e) = started {
            log::error!("no alarm thread: {e}");
        }
        Alarm { shared }
    }

    /// Wakes the window at `at` rather than at the time set before; never, for none.
    pub fn set(&self, at: Option<Instant>) {
        let (state, changed) = &*self.shared;
        let mut s = state.lock().unwrap_or_else(PoisonError::into_inner);
        // An earlier time needs the thread's attention; a later one it finds when it wakes.
        let sooner = at.is_some_and(|at| s.at.is_none_or(|was| at < was));
        s.at = at;
        drop(s);
        if sooner {
            changed.notify_one();
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        let (state, changed) = &*self.shared;
        state.lock().unwrap_or_else(PoisonError::into_inner).over = true;
        changed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn rings_at_the_last_time_set_and_not_at_one_taken_back() {
        let (tx, rx) = mpsc::channel();
        let alarm = Alarm::new(Waker::new(move || tx.send(Instant::now()).unwrap()));
        let start = Instant::now();
        alarm.set(Some(start + Duration::from_secs(60)));
        alarm.set(Some(start + Duration::from_millis(30)));
        let rang = rx.recv_timeout(Duration::from_secs(10)).expect("it rings");
        assert!(rang >= start + Duration::from_millis(30));
        alarm.set(Some(Instant::now() + Duration::from_millis(80)));
        alarm.set(None);
        assert!(rx.recv_timeout(Duration::from_millis(250)).is_err(), "nothing rings");
    }
}
