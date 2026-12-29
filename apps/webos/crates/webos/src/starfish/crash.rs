//! Watches over an experiment: the pipeline runs inside the app, so what goes wrong in it can take
//! the app down. Each time it may (a film's start, a jump, its end) is written down, and struck
//! out once it went well. A TV where the app went down twice so plays with its own player from then
//! on, until the setting is turned off and on again or the app or the firmware is updated.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use crate::data::write_atomic;

const FILE: &str = "own-player.json";
/// The starts that may go wrong.
const MOST: u64 = 2;

/// The starts not known to have gone well yet, of this run of the app: a film that is left may
/// still be going as the next one starts.
pub type Open = Arc<Mutex<u64>>;

/// The starts that went wrong, on this firmware and with this app.
#[derive(Clone, Debug)]
pub struct Starts {
    file: PathBuf,
    /// The firmware and the app.
    on: String,
    open: Open,
}

impl Starts {
    pub fn new(data: &Path, firmware: &str, app: &str, open: Open) -> Starts {
        Starts { file: data.join(FILE), on: format!("{firmware} {app}"), open }
    }

    fn count(&self) -> u64 {
        let text = std::fs::read_to_string(&self.file).unwrap_or_default();
        let kept: Value = serde_json::from_str(&text).unwrap_or_default();
        let ours = kept.get("on").and_then(Value::as_str) == Some(&self.on);
        kept.get("starts").and_then(Value::as_u64).filter(|_| ours).unwrap_or(0)
    }

    /// Whether the player may start here.
    pub fn allowed(&self) -> bool {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        self.count().saturating_sub(*open) < MOST
    }

    /// The app may go down from here.
    pub fn begin(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        *open += 1;
        self.keep(self.count() + 1);
    }

    /// What began went well: nothing went wrong but what may still.
    pub fn done(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        *open = open.saturating_sub(1);
        if *open == 0 { self.clear() } else { self.keep(*open) }
    }

    fn keep(&self, starts: u64) {
        let kept = json!({ "on": self.on, "starts": starts });
        if let Err(e) = write_atomic(&self.file, kept.to_string().as_bytes()) {
            crate::log::line(&format!("starfish: a start wasn't written down: {e}"));
        }
    }

    /// The setting is off: nothing went wrong so far.
    pub fn clear(&self) {
        if self.file.exists()
            && let Err(e) = std::fs::remove_file(&self.file)
        {
            crate::log::line(&format!("starfish: a start wasn't struck out: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_starts_that_never_ended_are_the_last() {
        let folder = pley_core::device::scratch_dir("own-player-starts");
        std::fs::create_dir_all(&folder).unwrap();
        // Each run of the app has begun nothing yet.
        let run = |firmware, app| Starts::new(&folder, firmware, app, Open::default());
        let starts = run("33.22.11", "0.1.29");
        starts.begin();
        assert!(run("33.22.11", "0.1.29").allowed());
        // This one played.
        starts.done();
        run("33.22.11", "0.1.29").begin();
        run("33.22.11", "0.1.29").begin();
        let starts = run("33.22.11", "0.1.29");
        assert!(!starts.allowed());
        // An update may have mended it.
        assert!(run("33.22.12", "0.1.29").allowed());
        assert!(run("33.22.11", "0.1.30").allowed());
        starts.clear();
        assert!(starts.allowed());
        std::fs::write(folder.join(FILE), "not JSON").unwrap();
        assert!(starts.allowed());
    }

    #[test]
    fn a_film_that_went_well_strikes_out_only_its_own_start() {
        let folder = pley_core::device::scratch_dir("own-player-two");
        std::fs::create_dir_all(&folder).unwrap();
        let open = Open::default();
        let film = || Starts::new(&folder, "33.22.11", "0.1.29", open.clone());
        // One is left as the next starts.
        film().begin();
        film().begin();
        assert!(film().allowed());
        film().done();
        assert_eq!(film().count(), 1);
        film().done();
        assert!(!folder.join(FILE).exists());
    }
}
