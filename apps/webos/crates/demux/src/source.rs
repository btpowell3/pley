//! Reads a file, or a part of one, front to back over HTTP: one open request that goes on as
//! long as reads go forward, and a new one, from a byte range, for a jump.

use std::io;
use std::sync::Arc;

use memchr::memmem::Finder;

use crate::{Error, Fetch, Result};

/// The most read at once into the buffer. Bigger samples go around it, straight into their own
/// memory.
const BUFFER: usize = 256 << 10;

/// A jump forward this short reads through: asking for a new range costs a round trip and a new
/// start of the connection's speed, more than these bytes do on any network that plays the file.
const READ_THROUGH: u64 = 1 << 20;

/// How far is read through to get anywhere when the server ignores ranges.
const WITHOUT_RANGES: u64 = 4 << 20;

/// The largest sample believed: a 4K keyframe is a few megabytes.
pub(crate) const MAX_SAMPLE: u64 = 64 << 20;

pub(crate) struct Reader {
    fetch: Arc<dyn Fetch>,
    url: String,
    /// Where the part read here starts in the resource, and its length when it is a part.
    base: u64,
    part: Option<u64>,
    /// How far reading through is allowed when the server ignores ranges.
    without_ranges: u64,
    /// Of what never ends: a connection that broke starts anew, wherever the sender is by then.
    endless: bool,
    restarted: bool,
    total: Option<u64>,
    final_url: Option<String>,
    body: Option<Box<dyn io::Read + Send>>,
    /// Whether the open request has given bytes yet: one that broke after some is asked for the
    /// rest at once, one that never gave any is the caller's to try again.
    gave: bool,
    /// The buffer holds the file from `end - (filled - at)`, read up to `at`; `body` stands at `end`.
    buffer: Vec<u8>,
    at: usize,
    filled: usize,
    end: u64,
}

impl Reader {
    pub fn new(fetch: Arc<dyn Fetch>, url: &str, read_ahead: usize) -> Reader {
        Reader {
            fetch,
            url: url.to_owned(),
            base: 0,
            part: None,
            without_ranges: WITHOUT_RANGES,
            endless: false,
            restarted: false,
            total: None,
            final_url: None,
            body: None,
            gave: false,
            buffer: vec![0; read_ahead.clamp(16 << 10, BUFFER)],
            at: 0,
            filled: 0,
            end: 0,
        }
    }

    /// A reader of `len` bytes from `from` on (an HLS segment inside a file), counted from 0.
    pub fn part(fetch: Arc<dyn Fetch>, url: &str, from: u64, len: Option<u64>, read_ahead: usize) -> Reader {
        let mut reader = Reader::new(fetch, url, read_ahead);
        reader.base = from;
        reader.part = len;
        reader
    }

    /// Lets a server that ignores ranges be read through up to any place: for a segment, which is
    /// short, and read again only from where its connection broke.
    pub fn through_anyway(mut self) -> Reader {
        self.without_ranges = u64::MAX;
        self
    }

    /// Reads what is sent as it comes, without places to go back to.
    pub fn endless(mut self) -> Reader {
        self.endless = true;
        self
    }

    /// Whether something is missing since the last call, or since what is held now was read.
    pub fn take_restarted(&mut self) -> bool {
        std::mem::take(&mut self.restarted)
    }

    /// A second reader of the same file, with a request of its own.
    pub fn another(&self) -> Reader {
        let mut other = Reader::new(self.fetch.clone(), &self.url, self.buffer.len());
        other.base = self.base;
        other.part = self.part;
        other.without_ranges = self.without_ranges;
        other.total = self.total;
        other
    }

    pub fn position(&self) -> u64 {
        self.end - (self.filled - self.at) as u64
    }

    /// The length, once an answer said it.
    pub fn len(&self) -> Option<u64> {
        self.part.or_else(|| self.total.map(|t| t.saturating_sub(self.base)))
    }

    /// The address that answered.
    pub fn final_url(&self) -> &str {
        self.final_url.as_deref().unwrap_or(&self.url)
    }

    /// Goes to `to`. Nothing is asked of the server until something is read there.
    pub fn seek(&mut self, to: u64) {
        let start = self.end - self.filled as u64;
        if to >= start && to <= self.end {
            self.at = (to - start) as usize;
            return;
        }
        self.at = 0;
        self.filled = 0;
        if self.body.is_none() || to < self.end || to - self.end > READ_THROUGH {
            self.body = None;
            self.end = to;
            return;
        }
        // What lies between is read through, into the buffer, as part of the next read.
        while self.end < to {
            let most = ((to - self.end) as usize).min(self.buffer.len());
            let mut buffer = std::mem::take(&mut self.buffer);
            let read = self.pull(&mut buffer[..most]);
            self.buffer = buffer;
            match read {
                Ok(n) if n > 0 => {}
                // Asked again from `to` on.
                _ => {
                    self.body = None;
                    self.end = to;
                }
            }
        }
    }

    pub fn skip(&mut self, n: u64) {
        self.seek(self.position().saturating_add(n));
    }

    /// How far reading would go on without a new request: whether `to` lies just ahead.
    pub fn near(&self, to: u64) -> bool {
        let start = self.end - self.filled as u64;
        to >= start && (to <= self.end || self.body.is_some() && to - self.end <= READ_THROUGH)
    }

    /// The next `n` bytes without passing them, fewer at the end. `n` is at most a header's.
    pub fn peek(&mut self, n: usize) -> Result<&[u8]> {
        debug_assert!(n <= self.buffer.len());
        while self.filled - self.at < n {
            if self.at + n > self.buffer.len() {
                self.buffer.copy_within(self.at..self.filled, 0);
                self.filled -= self.at;
                self.at = 0;
            }
            if self.fill()? == 0 {
                break;
            }
        }
        let held = self.filled - self.at;
        Ok(&self.buffer[self.at..self.at + held.min(n)])
    }

    /// The same for more than a header, without rearranging what is held for every byte passed: as
    /// much of it as half the buffer.
    pub fn peek_far(&mut self, n: usize) -> Result<&[u8]> {
        self.peek(n.min(self.buffer.len() / 2))
    }

    /// What is held of the file from here on, at least a byte unless it ended.
    pub fn chunk(&mut self) -> Result<&[u8]> {
        if self.at == self.filled {
            self.at = 0;
            self.filled = 0;
            self.fill()?;
        }
        Ok(&self.buffer[self.at..self.filled])
    }

    /// Passes `n` bytes of what [`Reader::peek`] or [`Reader::chunk`] gave.
    pub fn consume(&mut self, n: usize) {
        self.at = (self.at + n).min(self.filled);
    }

    /// Adds the next `n` bytes to `out`.
    pub fn read_to(&mut self, out: &mut Vec<u8>, n: usize) -> Result<()> {
        if self.len().is_some_and(|len| n as u64 > len.saturating_sub(self.position())) {
            return Err(cut_short());
        }
        let held = (self.filled - self.at).min(n);
        out.reserve(n);
        out.extend_from_slice(&self.buffer[self.at..self.at + held]);
        self.at += held;
        let mut at = out.len();
        out.resize(at + n - held, 0);
        while at < out.len() {
            // A sample's last bytes come with what follows it: one read for both.
            if out.len() - at < self.buffer.len() / 4 {
                self.at = 0;
                self.filled = 0;
                let got = self.fill()?.min(out.len() - at);
                if got == 0 {
                    return Err(cut_short());
                }
                out[at..at + got].copy_from_slice(&self.buffer[..got]);
                self.at = got;
                at += got;
                continue;
            }
            self.at = 0;
            self.filled = 0;
            match self.pull(&mut out[at..])? {
                0 => return Err(cut_short()),
                got => at += got,
            }
        }
        Ok(())
    }

    /// The next `n` bytes.
    pub fn read(&mut self, n: u64, most: u64) -> Result<Vec<u8>> {
        if n > most {
            return Err(Error::Format(format!("{n} bytes at once")));
        }
        let mut out = Vec::new();
        self.read_to(&mut out, n as usize)?;
        Ok(out)
    }

    /// The first place from here on, within `most` bytes, that holds `needle`; the reader is then
    /// there. None at the end, or past `most`.
    pub fn find(&mut self, needle: &[u8], most: u64) -> Result<Option<u64>> {
        let finder = Finder::new(needle);
        let from = self.position();
        loop {
            let held = self.peek_more(needle.len())?;
            if held.len() < needle.len() {
                return Ok(None);
            }
            if let Some(at) = finder.find(held) {
                self.consume(at);
                return Ok(Some(self.position()));
            }
            let passed = held.len() + 1 - needle.len();
            self.consume(passed);
            if self.position() - from > most {
                return Ok(None);
            }
        }
    }

    /// At least `n` bytes when there are, and all that is held.
    pub fn peek_more(&mut self, n: usize) -> Result<&[u8]> {
        self.peek(n)?;
        Ok(&self.buffer[self.at..self.filled])
    }

    /// Reads once into the buffer's free end.
    fn fill(&mut self) -> Result<usize> {
        let mut buffer = std::mem::take(&mut self.buffer);
        let from = self.filled;
        let read = self.pull(&mut buffer[from..]);
        self.buffer = buffer;
        let n = read?;
        self.filled += n;
        Ok(n)
    }

    /// Reads once from the request, opening it when there is none; 0 at the end.
    fn pull(&mut self, into: &mut [u8]) -> Result<usize> {
        loop {
            let left = self.len().map(|len| len.saturating_sub(self.end));
            if left == Some(0) || into.is_empty() {
                return Ok(0);
            }
            if self.body.is_none() {
                self.open()?;
                continue;
            }
            let most = left.map_or(into.len(), |left| left.min(into.len() as u64) as usize);
            let Some(body) = &mut self.body else { continue };
            let why = match body.read(&mut into[..most]) {
                Ok(0) if left.is_none() => return Ok(0),
                Ok(0) => Error::Network("the answer was cut short".into()),
                Ok(n) => {
                    self.gave = true;
                    self.end += n as u64;
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => read_error(&e),
            };
            self.body = None;
            if !self.gave || !matches!(why, Error::Network(_)) {
                return Err(why);
            }
        }
    }

    fn open(&mut self) -> Result<()> {
        if self.endless {
            let body = self.fetch.get(&self.url, 0, None)?;
            self.restarted = self.end > 0;
            (self.body, self.gave) = (Some(body.read), false);
            self.final_url = Some(body.url);
            return Ok(());
        }
        let from = self.base.saturating_add(self.end);
        let len = self.part.map(|part| part.saturating_sub(self.end));
        let body = match self.fetch.get(&self.url, from, len) {
            // Past the end of a file whose length nobody said.
            Err(Error::Status(416)) if self.total.is_none() && self.end > 0 => {
                self.total = Some(from);
                return Ok(());
            }
            other => other?,
        };
        self.gave = false;
        self.total = body.total.or(self.total);
        self.final_url = Some(body.url);
        let mut read = body.read;
        if body.from != from {
            let Some(mut through) = from.checked_sub(body.from).filter(|t| *t <= self.without_ranges) else {
                return Err(Error::Unsupported("the server doesn't serve parts of files".into()));
            };
            let mut passed = vec![0; 64 << 10];
            while through > 0 {
                let most = through.min(passed.len() as u64) as usize;
                match read.read(&mut passed[..most]) {
                    Ok(0) => return Err(Error::Network("the answer was cut short".into())),
                    Ok(n) => through -= n as u64,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(read_error(&e)),
                }
            }
        }
        self.body = Some(read);
        Ok(())
    }
}

/// The readers of a file whose tracks may lie apart in it: one goes through it from front to back,
/// and up to two more read what is elsewhere.
pub(crate) struct Readers {
    pub first: Reader,
    others: Vec<Reader>,
    /// Which of them each track reads from, the first being 0.
    of: Vec<Option<usize>>,
}

impl Readers {
    pub fn new(first: Reader) -> Readers {
        Readers { first, others: Vec::new(), of: Vec::new() }
    }

    /// Back to the one, for a jump.
    pub fn together(&mut self) {
        self.others.clear();
        self.of.clear();
    }

    /// The reader for a track that goes on at `offset`, standing there: one that is near, else one
    /// of the track's own.
    pub fn at(&mut self, track: usize, offset: u64) -> &mut Reader {
        if self.of.len() <= track {
            self.of.resize(track + 1, None);
        }
        let count = 1 + self.others.len();
        let near = |n: &usize| n.checked_sub(1).map_or(&self.first, |other| &self.others[other]).near(offset);
        let own = self.of[track];
        let near = own.filter(near).or_else(|| (0..count).find(near));
        let taken = |n: usize| self.of.iter().enumerate().any(|(other, reads)| other != track && *reads == Some(n));
        let which = near.or(own.filter(|n| !taken(*n))).or_else(|| (0..count).find(|n| !taken(*n)));
        let which = which.unwrap_or_else(|| {
            if self.others.len() < 2 {
                self.others.push(self.first.another());
            }
            self.others.len()
        });
        self.of[track] = Some(which);
        let reader = match which.checked_sub(1) {
            Some(other) => &mut self.others[other],
            None => &mut self.first,
        };
        reader.seek(offset);
        reader
    }
}

fn cut_short() -> Error {
    Error::Format("the file is cut short".into())
}

/// A stream's error: the client's own when it made it of [`Error`], else the network's.
fn read_error(e: &io::Error) -> Error {
    match e.get_ref().and_then(|inner| inner.downcast_ref::<Error>()) {
        Some(own) => own.clone(),
        None => Error::Network(e.to_string()),
    }
}
