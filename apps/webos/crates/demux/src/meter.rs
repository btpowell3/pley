//! Keeps a file that is damaged, or made for it, from being read for ever.

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use crate::{Body, Error, Fetch, Result};

/// The most read without anything to play coming of it: more than a minute of the richest video.
const MAX_READ: u64 = 1 << 30;

/// The app's client, and how much it gave since something came of it.
pub(crate) struct Meter {
    fetch: Arc<dyn Fetch>,
    read: Arc<AtomicU64>,
}

impl Meter {
    pub fn new(fetch: Arc<dyn Fetch>) -> Meter {
        Meter { fetch, read: Arc::default() }
    }

    pub fn read(&self) -> u64 {
        self.read.load(Relaxed)
    }

    /// Something came of what was read, or something else is read from now on.
    pub fn restart(&self) {
        self.read.store(0, Relaxed);
    }

    /// Fails when the caller has given up, which otherwise only requests find out.
    pub fn look(&self) -> Result<()> {
        self.fetch.wait(Duration::ZERO)
    }
}

impl Fetch for Meter {
    fn get(&self, url: &str, from: u64, len: Option<u64>) -> Result<Body> {
        let body = self.fetch.get(url, from, len)?;
        Ok(Body { read: Box::new(Metered { body: body.read, read: self.read.clone() }), ..body })
    }

    fn wait(&self, time: Duration) -> Result<()> {
        self.fetch.wait(time)
    }
}

struct Metered {
    body: Box<dyn Read + Send>,
    read: Arc<AtomicU64>,
}

impl Read for Metered {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.read.load(Relaxed) > MAX_READ {
            return Err(io::Error::other(Error::Format("nothing to play for too long".into())));
        }
        let read = self.body.read(into)?;
        self.read.fetch_add(read as u64, Relaxed);
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Reader;

    /// A file without an end.
    struct Endless;

    impl Fetch for Endless {
        fn get(&self, url: &str, from: u64, _: Option<u64>) -> Result<Body> {
            Ok(Body { read: Box::new(Endless), from, total: None, content_type: None, url: url.to_owned() })
        }
    }

    impl Read for Endless {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            Ok(into.len())
        }
    }

    #[test]
    fn nothing_is_read_for_ever() {
        let meter = Arc::new(Meter::new(Arc::new(Endless)));
        let mut reader = Reader::new(meter.clone(), "a", 256 << 10);
        let mut give_up = || {
            let from = reader.position();
            loop {
                match reader.chunk().map(<[u8]>::len) {
                    Ok(read) => reader.consume(read),
                    Err(e) => return (reader.position() - from, e),
                }
            }
        };
        let gives_up = |(read, e): (u64, Error)| {
            assert!((MAX_READ..MAX_READ + (1 << 20)).contains(&read), "{read}");
            assert!(matches!(e, Error::Format(_)));
        };
        gives_up(give_up());
        assert_eq!(give_up().0, 0);
        meter.restart();
        gives_up(give_up());
    }
}
