//! The demuxer's reads over the app's own HTTP client: ranges, redirects, giving up at once when
//! the player goes elsewhere, trying again while the server is out of reach, and how fast it all
//! comes in.

use std::io::{self, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pley_core::Http;
use pley_core::http::{NetError, Request};
use pley_core::task::Cancel;
use pley_demux::{Body, Error, Fetch, Result};

/// How long a connection may say nothing: a transcode's next segment is held back by the server
/// for less.
const SILENCE: Duration = Duration::from_secs(30);
const REDIRECTS: usize = 5;

/// How long reads are tried again while the server is out of reach, as long as it waits for a
/// player it doesn't hear from (as on Android TV), and before anything played, when the player
/// above says so sooner.
const OUT_OF_REACH: Duration = Duration::from_secs(90);
const OPENING: Duration = Duration::from_secs(8);
/// The waits between tries: a server that is back is found within the first.
const FIRST_WAIT: Duration = Duration::from_millis(500);
const MOST_WAIT: Duration = Duration::from_secs(2);
/// How often an answer that is an error is asked again, and the longest wait for that.
const ANSWERS: u32 = 5;
const MOST_ANSWER_WAIT: Duration = Duration::from_secs(8);

/// Answers for an address that isn't the server's (a file on a drive); none for any other.
pub type Files = fn(&str, u64, Option<u64>, &Cancel) -> Option<Result<Body>>;

/// Reads for one source.
pub struct Net {
    http: Http,
    files: Option<Files>,
    /// Stops what is being read now.
    cancel: Mutex<Cancel>,
    speed: Arc<Mutex<Speed>>,
}

impl Net {
    pub fn new(http: Http) -> Net {
        Net { http, files: None, cancel: Mutex::default(), speed: Arc::default() }
    }

    /// Asks `files` first.
    pub fn with_files(self, files: Files) -> Net {
        Net { files: Some(files), ..self }
    }

    fn cancel(&self) -> MutexGuard<'_, Cancel> {
        self.cancel.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends what is being read, and whatever is asked for until [`Net::anew`].
    pub fn stop(&self) {
        let cancel = self.cancel().clone();
        cancel.cancel();
    }

    /// Lets reads go on after [`Net::stop`].
    pub fn anew(&self) {
        *self.cancel() = Cancel::new();
    }

    /// How fast the last downloads came in, in kbps.
    pub fn kbps(&self) -> Option<f64> {
        self.speed.lock().unwrap_or_else(PoisonError::into_inner).kbps
    }
}

impl Fetch for Net {
    fn get(&self, url: &str, from: u64, len: Option<u64>) -> Result<Body> {
        let cancel = self.cancel().clone();
        if let Some(from_disk) = self.files.and_then(|files| files(url, from, len, &cancel)) {
            return from_disk;
        }
        let mut url = url.to_owned();
        for _ in 0..=REDIRECTS {
            let mut request = Request::get(&url)
                .streaming(SILENCE)
                .cancel(Some(cancel.clone()))
                // A range counts the file's own bytes.
                .header("Accept-Encoding", "identity");
            if from > 0 || len.is_some() {
                let last = len.map(|len| (from + len.max(1) - 1).to_string()).unwrap_or_default();
                request = request.header("Range", format!("bytes={from}-{last}"));
            }
            let answer = self.http.open(request).map_err(|e| failed(&e))?;
            if let (301 | 302 | 303 | 307 | 308, Some(to)) = (answer.status, answer.header("Location")) {
                url = absolute(&url, to);
                continue;
            }
            if !answer.ok() {
                return Err(Error::Status(answer.status));
            }
            let length = answer.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok());
            let range = answer.header("Content-Range").and_then(content_range);
            let (from, total) = match (answer.status, range) {
                (206, Some((first, total))) => (first, total),
                (206, None) => (from, None),
                _ => (0, length),
            };
            let content_type = answer.header("Content-Type").map(str::to_owned);
            let read = Counted { body: answer.body, cancel, speed: self.speed.clone() };
            return Ok(Body { read: Box::new(read), from, total, content_type, url });
        }
        Err(Error::Network("redirected too often".into()))
    }

    fn wait(&self, time: Duration) -> Result<()> {
        let cancel = self.cancel().clone();
        if cancel.sleep(time) { Ok(()) } else { Err(Error::Canceled) }
    }
}

fn failed(e: &NetError) -> Error {
    match e {
        NetError::Cancelled => Error::Canceled,
        // Never with the address, which carries its key.
        e => Error::Network(format!("{e:?}")),
    }
}

/// First byte and whole length of `bytes 100-199/2000`.
fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    Some((range.split_once('-')?.0.trim().parse().ok()?, total.trim().parse().ok()))
}

/// `to`, as `Location` gives it, from the address that answered with it.
fn absolute(from: &str, to: &str) -> String {
    if to.contains("://") {
        return to.to_owned();
    }
    let host = from.find("://").map_or(0, |at| at + 3);
    let path = from[host..].find('/').map_or(from.len(), |at| host + at);
    if let Some(rest) = to.strip_prefix("//") {
        return format!("{}{rest}", &from[..host]);
    }
    if to.starts_with('/') {
        return format!("{}{to}", &from[..path]);
    }
    let plain = from.find(['?', '#']).unwrap_or(from.len());
    let folder = from[path..plain.max(path)].rfind('/').map_or(path, |at| path + at);
    format!("{}/{to}", &from[..folder])
}

/// A body whose reading is timed, and stops when canceled.
struct Counted {
    body: Box<dyn Read + Send>,
    cancel: Cancel,
    speed: Arc<Mutex<Speed>>,
}

impl Read for Counted {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other(Error::Canceled));
        }
        let asked = Instant::now();
        let read = self.body.read(into);
        match read {
            Ok(n) => {
                let mut speed = self.speed.lock().unwrap_or_else(PoisonError::into_inner);
                speed.came(n, asked, Instant::now());
                Ok(n)
            }
            Err(_) if self.cancel.is_cancelled() => Err(io::Error::other(Error::Canceled)),
            // An address could be in it: only its kind is passed on.
            Err(e) => Err(io::Error::new(e.kind(), format!("{:?}", NetError::from_io(&e)))),
        }
    }
}

/// How fast bytes come in while they are waited for.
///
/// Between two reads the network fills the system's buffers, and the next read gets them at once:
/// what comes right after a pause says nothing of the network.
#[derive(Default)]
struct Speed {
    kbps: Option<f64>,
    last: Option<Instant>,
    /// Bytes still to leave out after a pause.
    leave_out: usize,
    bytes: usize,
    time: Duration,
}

impl Speed {
    /// A pause this long lets the buffers fill.
    const PAUSE: Duration = Duration::from_millis(20);
    const BUFFERED: usize = 1 << 20;
    /// A measure takes this much of either.
    const BYTES: usize = 512 << 10;
    const TIME: Duration = Duration::from_millis(500);

    fn came(&mut self, bytes: usize, asked: Instant, now: Instant) {
        if self.last.replace(now).is_none_or(|last| asked.saturating_duration_since(last) > Speed::PAUSE) {
            self.leave_out = Speed::BUFFERED;
        }
        let waited = now.saturating_duration_since(asked);
        // Having to wait shows the buffers are empty.
        if self.leave_out > 0 && waited < Duration::from_millis(1) {
            self.leave_out = self.leave_out.saturating_sub(bytes);
            return;
        }
        self.leave_out = 0;
        self.bytes += bytes;
        self.time += waited;
        if self.time >= Speed::TIME || self.bytes >= Speed::BYTES && self.time > Duration::from_millis(5) {
            let kbps = self.bytes as f64 * 8.0 / 1000.0 / self.time.as_secs_f64();
            // Half of what it was, half of what it is: a drop shows within a second or two.
            self.kbps = Some(self.kbps.map_or(kbps, |was| (was + kbps) / 2.0));
            (self.bytes, self.time) = (0, Duration::ZERO);
        }
    }
}

/// When to ask again after a read failed, as on Android TV.
#[derive(Debug, Default)]
pub struct Retries {
    since: Option<Instant>,
    tries: u32,
    answers: u32,
}

impl Retries {
    /// Something was read: the next failure is a new one.
    pub fn read(&mut self) {
        *self = Retries::default();
    }

    /// How long to wait before the next try, none to give up. Before the source is `open`, the
    /// player above is told sooner.
    pub fn after(&mut self, error: &Error, open: bool, now: Instant) -> Option<Duration> {
        let doubled = |tries: u32, most: Duration| (FIRST_WAIT * (1 << tries.min(5))).min(most);
        let since = *self.since.get_or_insert(now);
        self.tries += 1;
        match error {
            Error::Network(_) | Error::Status(502..=504) => {
                let limit = if open { OUT_OF_REACH } else { OPENING };
                (now - since < limit).then(|| doubled(self.tries - 1, MOST_WAIT))
            }
            // Asking again won't change these: no session, no access.
            Error::Status(401 | 403 | 404 | 410) => None,
            Error::Status(_) => {
                self.answers += 1;
                (self.answers <= ANSWERS).then(|| doubled(self.answers - 1, MOST_ANSWER_WAIT))
            }
            Error::Format(_) | Error::Unsupported(_) | Error::Canceled => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use pley_core::http::{Streamed, Transport};

    use super::*;

    /// Answers with each response in turn, keeping what was asked.
    struct Scripted(Mutex<(Vec<Streamed>, Vec<Request>)>);

    impl Transport for Scripted {
        fn open(&self, request: Request) -> std::result::Result<Streamed, NetError> {
            let mut this = self.0.lock().unwrap();
            this.1.push(request);
            Ok(this.0.remove(0))
        }
    }

    fn answer(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Streamed {
        let headers = headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        Streamed { status, headers, body: Box::new(io::Cursor::new(body.to_vec())) }
    }

    fn net(answers: Vec<Streamed>) -> (Net, Arc<Scripted>) {
        let scripted = Arc::new(Scripted(Mutex::new((answers, Vec::new()))));
        (Net::new(Http::new(scripted.clone(), "test")), scripted)
    }

    fn all(mut body: Body) -> Vec<u8> {
        let mut out = Vec::new();
        body.read.read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn a_range_is_asked_for_as_the_file_counts_it() {
        let headers = [("Content-Range", "bytes 100-103/2000"), ("Content-Type", "video/x-matroska")];
        let (net, asked) = net(vec![answer(206, &headers, b"abcd"), answer(200, &[("Content-Length", "2")], b"xy")]);
        let body = net.get("http://tv.test/a", 100, Some(4)).unwrap();
        assert_eq!((body.from, body.total), (100, Some(2000)));
        assert_eq!(body.content_type.as_deref(), Some("video/x-matroska"));
        assert_eq!(all(body), b"abcd");
        let whole = net.get("http://tv.test/a", 100, None).unwrap();
        assert_eq!((whole.from, whole.total), (0, Some(2)), "the server ignored the range");
        let asked = &asked.0.lock().unwrap().1;
        assert_eq!(asked[0].header_value("Range"), Some("bytes=100-103"));
        assert_eq!(asked[0].header_value("Accept-Encoding"), Some("identity"));
        assert_eq!(asked[1].header_value("Range"), Some("bytes=100-"));
    }

    #[test]
    fn redirects_are_followed_and_refusals_told() {
        let to = |to| answer(302, &[("Location", to)], b"");
        let (net, asked) = net(vec![to("/b?k=1"), to("c"), answer(200, &[], b"z"), answer(404, &[], b"")]);
        assert_eq!(net.get("http://tv.test/a", 0, None).unwrap().url, "http://tv.test/c");
        assert_eq!(asked.0.lock().unwrap().1[1].url, "http://tv.test/b?k=1");
        assert_eq!(net.get("http://tv.test/a", 0, None).err(), Some(Error::Status(404)));
    }

    #[test]
    fn addresses_are_made_whole() {
        let from = "http://tv.test:7539/api/media/key/master.m3u8?a=1/2";
        assert_eq!(absolute(from, "https://other.test/x"), "https://other.test/x");
        assert_eq!(absolute(from, "//other.test/x"), "http://other.test/x");
        assert_eq!(absolute(from, "/x"), "http://tv.test:7539/x");
        assert_eq!(absolute(from, "x.ts"), "http://tv.test:7539/api/media/key/x.ts");
        assert_eq!(absolute("http://tv.test", "x"), "http://tv.test/x");
    }

    #[test]
    fn a_stopped_read_says_so_until_reading_goes_on() {
        let (net, _) = net(vec![answer(200, &[], b"abcd"), answer(200, &[], b"abcd")]);
        let mut body = net.get("http://tv.test/a", 0, None).unwrap();
        net.stop();
        let error = body.read.read(&mut [0; 4]).unwrap_err();
        assert_eq!(error.get_ref().and_then(|e| e.downcast_ref::<Error>()), Some(&Error::Canceled));
        assert_eq!(net.wait(Duration::from_secs(60)), Err(Error::Canceled));
        net.anew();
        assert_eq!(all(net.get("http://tv.test/a", 0, None).unwrap()), b"abcd");
    }

    #[test]
    fn a_server_out_of_reach_is_asked_again_for_a_while() {
        let start = Instant::now();
        let network = Error::Network(String::new());
        let ms = |r: Option<Duration>| r.map(|d| d.as_millis());
        let mut retries = Retries::default();
        let waits: Vec<_> = (0..4).map(|_| ms(retries.after(&network, true, start))).collect();
        assert_eq!(waits, [Some(500), Some(1000), Some(2000), Some(2000)]);
        assert_eq!(ms(retries.after(&Error::Status(503), true, start + Duration::from_secs(89))), Some(2000));
        assert_eq!(retries.after(&network, true, start + Duration::from_secs(90)), None);
        retries.read();
        assert_eq!(ms(retries.after(&network, true, start + Duration::from_secs(90))), Some(500));
        assert_eq!(retries.after(&network, false, start + Duration::from_secs(99)), None, "nothing played yet");
    }

    #[test]
    fn some_answers_are_final() {
        let now = Instant::now();
        let mut retries = Retries::default();
        assert_eq!(retries.after(&Error::Status(404), true, now), None);
        assert_eq!(retries.after(&Error::Format(String::new()), true, now), None);
        let mut retries = Retries::default();
        let tried = (0..10).take_while(|_| retries.after(&Error::Status(500), true, now).is_some()).count();
        assert_eq!(tried, 5);
    }

    #[test]
    fn the_speed_is_the_networks_not_the_buffers() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut speed = Speed::default();
        // A megabyte that was there already.
        (0..16).for_each(|_| speed.came(64 << 10, at(0), at(0)));
        assert_eq!(speed.kbps, None);
        // Then 64 KB every 10 ms: about 52 Mbps.
        (0..50).for_each(|n| speed.came(64 << 10, at(n * 10), at(n * 10 + 10)));
        let kbps = speed.kbps.unwrap();
        assert!((52_000.0..53_000.0).contains(&kbps), "{kbps}");
        // After a pause, what gathered comes at once.
        (0..16).for_each(|_| speed.came(64 << 10, at(9_000), at(9_000)));
        assert_eq!(speed.kbps, Some(kbps));
    }
}
