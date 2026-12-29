//! The player's rules, on a pretend pipeline and a pretend clock. The film is real: a Matroska
//! file of H.264 and AC-3, made here, as long as a test needs it.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use pley_core::http::{NetError, Request, Streamed, Transport};
use pley_core::media::MediaKind;

use super::*;
use crate::starfish::{pictures, read};

/// A film's bytes: a picture every 40 ms, a keyframe every second, and a sound every 32 ms.
pub fn film(seconds: u64, sound: &str) -> Vec<u8> {
    film_of(seconds, sound, seconds, 3)
}

/// The same with sound up to `heard_to` seconds alone, and pictures of `size` bytes.
fn film_of(seconds: u64, sound: &str, heard_to: u64, size: usize) -> Vec<u8> {
    fn number(value: usize) -> Vec<u8> {
        (0x1000_0000 | value as u32).to_be_bytes().to_vec()
    }
    fn part(id: &[u8], body: &[u8]) -> Vec<u8> {
        [id, &number(body.len()), body].concat()
    }
    fn block(track: u8, at: u64, keyframe: bool, data: &[u8]) -> Vec<u8> {
        let head = [0x80 | track, (at >> 8) as u8, at as u8, if keyframe { 0x80 } else { 0 }];
        part(&[0xa3], &[&head[..], data].concat())
    }
    // The parameter sets of a picture 128 wide, which say more of it than the track does.
    let avc = [
        1, 0x64, 0, 0x0a, 0xff, 0xe1, 0, 0x18, 0x67, 0x64, 0, 0x0a, 0xac, 0xd9, 0x42, 0x0b, 0xf9, 0x70, 0x11, 0, 0, 3,
        3, 0xe9, 0, 0, 0xbb, 0x80, 0x0f, 0x12, 0x25, 0x96, 1, 0, 6, 0x68, 0xeb, 0xe0, 0xe4, 0xb2, 0x2c, 0xfd, 0xf8,
        0xf8, 0,
    ];
    let picture = [part(&[0xb0], &[160]), part(&[0xba], &[90])].concat();
    let video = [
        part(&[0xd7], &[1]),
        part(&[0x73, 0xc5], &[1]),
        part(&[0x83], &[1]),
        part(&[0x86], b"V_MPEG4/ISO/AVC"),
        part(&[0x63, 0xa2], &avc),
        part(&[0xe0], &picture),
    ];
    let heard = [part(&[0xb5], &48_000f64.to_be_bytes()), part(&[0x9f], &[2])].concat();
    let audio = [
        part(&[0xd7], &[2]),
        part(&[0x73, 0xc5], &[2]),
        part(&[0x83], &[2]),
        part(&[0x86], sound.as_bytes()),
        part(&[0xe1], &heard),
    ];
    let tracks = [part(&[0xae], &video.concat()), part(&[0xae], &audio.concat())].concat();
    let length = part(&[0x44, 0x89], &((seconds * 1000) as f64).to_be_bytes());
    // 128 bytes: stereo at 48 kHz and 32 kbps.
    let mut ac3 = vec![0; 128];
    ac3[..8].copy_from_slice(&[0x0b, 0x77, 0, 0, 0, 0x40, 0x40, 0]);
    let mut out = part(&[0x1a, 0x45, 0xdf, 0xa3], &part(&[0x42, 0x82], b"matroska"));
    let mut body = [part(&[0x15, 0x49, 0xa9, 0x66], &length), part(&[0x16, 0x54, 0xae, 0x6b], &tracks)].concat();
    let mut heard = 0;
    for second in 0..seconds {
        let start = second * 1000;
        let mut cluster = part(&[0xe7], &start.to_be_bytes());
        for at in (0..1000).step_by(40) {
            let mut nal = (size as u32).to_be_bytes().to_vec();
            nal.extend(if at == 0 { [0x65, 0x88, 0x84] } else { [0x41, 0x9a, 0x02] });
            nal.resize(4 + size, 0x55);
            cluster.extend(block(1, at, at == 0, &nal));
            while heard * 32 < (start + at + 40).min(heard_to * 1000) {
                cluster.extend(block(2, heard * 32 - start, true, &ac3));
                heard += 1;
            }
        }
        body.extend(part(&[0x1f, 0x43, 0xb6, 0x75], &cluster));
    }
    out.extend([&[0x18, 0x53, 0x80, 0x67][..], &number(body.len()), &body].concat());
    out
}

/// A server that gives the film up to a place, and keeps the rest until it is let on.
#[derive(Clone)]
pub struct Server {
    film: Arc<Vec<u8>>,
    given: Arc<AtomicUsize>,
    /// It was asked for more than it gives.
    dry: Arc<AtomicBool>,
}

impl Server {
    pub fn new(film: Vec<u8>) -> Server {
        let given = Arc::new(AtomicUsize::new(film.len()));
        Server { film: Arc::new(film), given, dry: Arc::default() }
    }

    pub fn http(&self) -> Http {
        Http::new(Arc::new(self.clone()), "test")
    }
}

struct Body {
    server: Server,
    at: usize,
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.at < self.server.film.len() && self.at >= self.server.given.load(Ordering::SeqCst) {
            self.server.dry.store(true, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(1));
        }
        self.server.dry.store(false, Ordering::SeqCst);
        let end = self.server.given.load(Ordering::SeqCst).min(self.at + out.len()).max(self.at);
        out[..end - self.at].copy_from_slice(&self.server.film[self.at..end]);
        let read = end - self.at;
        self.at = end;
        Ok(read)
    }
}

impl Transport for Server {
    fn open(&self, request: Request) -> Result<Streamed, NetError> {
        let range = request.header_value("Range").and_then(|r| r.strip_prefix("bytes=")?.split_once('-'));
        let from: usize = range.map_or(0, |(from, _)| from.parse().unwrap());
        let len = self.film.len();
        let headers = vec![("Content-Range".into(), format!("bytes {from}-{}/{len}", len - 1))];
        Ok(Streamed { status: 206, headers, body: Box::new(Body { server: self.clone(), at: from }) })
    }
}

/// What the pretend pipeline was told, and how it takes it.
#[derive(Default)]
pub struct Told {
    pub plans: Vec<Plan>,
    pub calls: Vec<String>,
    pub fed: [Vec<Ticks>; 2],
    pub refuses: bool,
    pub silent: bool,
    pub breaks: Option<&'static str>,
    pub gone: usize,
}

struct Pretend(Arc<Mutex<Told>>);

impl Pretend {
    fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().unwrap()
    }

    fn call(&self, call: impl Into<String>) {
        self.told().calls.push(call.into());
    }
}

impl Pipeline for Pretend {
    fn loaded(&mut self) -> Result<(), String> {
        self.call("loaded");
        Ok(())
    }
    fn feed(&mut self, stream: Stream, unit: &Unit) -> Fed {
        let mut told = self.told();
        if told.refuses {
            return Fed::Refused;
        }
        told.fed[stream as usize].push(unit.pts);
        Fed::Taken
    }
    fn play(&mut self) {
        self.call("play");
    }
    fn pause(&mut self) {
        self.call("pause");
    }
    fn seek(&mut self, to: Ticks) -> bool {
        self.call(format!("seek {}", millis(to)));
        self.told().fed = Default::default();
        true
    }
    fn end(&mut self) {
        self.call("end");
    }
    fn ready(&self) -> bool {
        !self.told().silent
    }
    fn tend(&mut self) -> Result<(), String> {
        self.told().breaks.map_or(Ok(()), |why| Err(why.into()))
    }
}

impl Drop for Pretend {
    fn drop(&mut self) {
        self.told().gone += 1;
    }
}

pub fn maker(told: &Arc<Mutex<Told>>) -> Maker {
    let told = told.clone();
    Box::new(move |plan, _| {
        told.lock().unwrap().plans.push(plan.clone());
        Ok(Box::new(Pretend(told.clone())))
    })
}

/// A TV with one player.
struct Tv {
    player: Player,
    view: Arc<Mutex<View>>,
    told: Arc<Mutex<Told>>,
    news: mpsc::Receiver<()>,
    server: Server,
    now: Instant,
    serial: u64,
}

impl Tv {
    fn new(server: &Server, starts: Option<Starts>) -> Tv {
        let (told, view) = (Arc::new(Mutex::new(Told::default())), Arc::new(Mutex::new(View::new())));
        let (tell, news) = mpsc::channel();
        let heard = Arc::new(move |_, _| {
            let _ = tell.send(());
        });
        let (http, make) = (server.http(), maker(&told));
        let player = Player::new(http, make, pictures::two_layers, view.clone(), heard, Arc::new(|| ()), starts);
        Tv { player, view, told, news, server: server.clone(), now: Instant::now(), serial: 0 }
    }

    /// A film that plays, its first picture shown.
    fn playing(server: &Server) -> Tv {
        let mut tv = Tv::new(server, None);
        tv.load(request());
        tv.until(|tv| !tv.told().plans.is_empty());
        tv.say(Said::Loaded);
        tv.until(|tv| tv.called("play"));
        tv.say(Said::Playing);
        tv.say(Said::Shown(1));
        tv.settle();
        tv.events();
        tv
    }

    fn load(&mut self, req: LoadRequest) {
        self.serial += 1;
        self.view().renew(self.serial);
        self.view().stand(ticks(req.start_ms));
        self.player.command(Command::Load { serial: self.serial, req: Box::new(req), window: None }, self.now);
    }

    fn seek(&mut self, ms: u64) {
        let jump = {
            let mut view = self.view();
            view.jump += 1;
            view.stand(ticks(ms));
            view.jump
        };
        self.player.command(Command::Seek { to: ticks(ms), jump }, self.now);
    }

    /// The controller's thread gives the film another window, when one is due.
    fn window(&mut self) -> bool {
        let due = std::mem::take(&mut self.view().window_due);
        if due {
            self.player.command(Command::Window { serial: self.serial, window: Some("another".into()) }, self.now);
        }
        due
    }

    fn say(&mut self, said: Said) {
        self.player.said(self.serial, said, self.now);
    }

    /// The pipeline says it is at `ms`, and the player does what follows.
    fn at(&mut self, ms: u64) {
        self.say(Said::At(ms * 1_000_000));
        self.settle();
    }

    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap()
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap()
    }

    fn called(&self, call: &str) -> bool {
        self.told().calls.iter().any(|c| c == call)
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.told().calls)
    }

    /// All but how much is held, which comes twice a second.
    fn events(&self) -> Vec<EngineEvent> {
        let events = std::mem::take(&mut self.view().events);
        events.into_iter().filter(|e| !matches!(e, EngineEvent::Buffered { .. })).collect()
    }

    /// Lets the film be read until `done`, the clock standing still.
    fn until(&mut self, done: impl Fn(&Tv) -> bool) {
        for _ in 0..5000 {
            self.player.look(self.now);
            if done(self) {
                return;
            }
            let _ = self.news.recv_timeout(Duration::from_millis(1));
        }
        panic!("it never came: {:?}", self.told().calls);
    }

    /// Lets the player do all there is to do now, with all of the film read that the server gives.
    fn settle(&mut self) {
        for _ in 0..5000 {
            let read = self.player.film.as_ref().is_none_or(|film| read::tests::ended(&film.reader));
            while self.player.look(self.now) == Some(Duration::ZERO) {}
            let new = self.news.recv_timeout(Duration::from_millis(if read { 0 } else { 50 })).is_ok();
            if read || !new && self.server.dry.load(Ordering::SeqCst) {
                return;
            }
        }
        panic!("the film was never read");
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        self.settle();
    }

    /// Pipelines opened, and those gone.
    fn opened(&self) -> (usize, usize) {
        let told = self.told();
        (told.plans.len(), told.gone)
    }

    fn position(&self) -> u64 {
        millis(self.view().position())
    }

    /// The last of the pictures the pipeline has, in ms.
    fn fed(&self) -> u64 {
        self.told().fed[0].last().map_or(0, |pts| millis(*pts))
    }
}

fn request() -> LoadRequest {
    let own_player = Some(OwnPlayer::default());
    LoadRequest { own_player, ..LoadRequest::new("http://tv.test/film.mkv", MediaKind::File) }
}

fn error(events: &[EngineEvent]) -> Option<(i32, &str, bool)> {
    events.iter().find_map(|e| match e {
        EngineEvent::Error { code, message, before_first_picture } => Some((*code, &**message, *before_first_picture)),
        _ => None,
    })
}

#[test]
fn a_film_opens_once_its_tracks_are_known_and_is_fed_a_little_ahead() {
    let server = Server::new(film(20, "A_AC3"));
    let mut tv = Tv::new(&server, None);
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    let plan = tv.told().plans[0].clone();
    assert_eq!((plan.video.width, plan.sound.unwrap().codec, plan.start), (128, AudioCodec::Ac3, 0));
    let events = tv.events();
    assert!(matches!(events[0], EngineEvent::Loaded { duration_ms: Some(20_000) }), "{events:?}");
    assert!(matches!(&events[1], EngineEvent::AudioTracks(tracks) if tracks[0].codec.as_deref() == Some("ac3")));
    // Nothing is given before the pipeline is there.
    tv.settle();
    assert!(tv.told().fed[0].is_empty() && tv.calls().is_empty());
    tv.say(Said::Loaded);
    tv.until(|tv| tv.called("play"));
    tv.settle();
    assert_eq!((tv.calls(), tv.fed()), (vec!["loaded".into(), "play".into()], 1600));
    assert_eq!(tv.events(), []);
    tv.say(Said::Playing);
    tv.say(Said::Shown(3));
    assert_eq!(tv.events(), [EngineEvent::FirstPicture, EngineEvent::Playing]);
    tv.at(1500);
    let sound = tv.told().fed[1].last().copied();
    assert_eq!((tv.fed(), sound), (3080, Some(ticks(3072))));
    // Between two words of the pipeline's the clock runs on, but not for long.
    tv.pass(Duration::from_millis(500));
    assert_eq!(tv.fed(), 3600);
    tv.pass(Duration::from_secs(60));
    assert_eq!(tv.fed(), 4080);
}

#[test]
fn pausing_and_going_on_are_said_once_the_pipeline_does() {
    let mut tv = Tv::playing(&Server::new(film(8, "A_AC3")));
    tv.calls();
    tv.player.command(Command::Pause, tv.now);
    tv.settle();
    assert_eq!((tv.calls(), tv.events()), (vec!["pause".into()], vec![]));
    tv.say(Said::Paused);
    assert_eq!(tv.events(), [EngineEvent::Paused]);
    tv.player.command(Command::Play, tv.now);
    tv.settle();
    tv.say(Said::Playing);
    assert_eq!((tv.calls(), tv.events()), (vec!["play".into()], vec![EngineEvent::Playing]));
}

#[test]
fn one_opened_to_stand_shows_its_first_picture_and_stands() {
    let mut tv = Tv::new(&Server::new(film(8, "A_AC3")), None);
    tv.load(LoadRequest { autoplay: false, start_ms: 3000, ..request() });
    tv.until(|tv| !tv.told().plans.is_empty());
    assert_eq!(tv.told().plans[0].start, ticks(3000));
    tv.say(Said::Loaded);
    tv.until(|tv| tv.called("play"));
    tv.say(Said::Playing);
    tv.events();
    tv.say(Said::Shown(1));
    tv.settle();
    tv.say(Said::Paused);
    assert_eq!(tv.events(), [EngineEvent::FirstPicture, EngineEvent::Paused]);
    assert_eq!(tv.calls().last().unwrap(), "pause");
    assert_eq!(tv.position(), 3000);
}

#[test]
fn a_jump_forgets_what_was_held_and_what_the_pipeline_says_of_before() {
    let mut tv = Tv::playing(&Server::new(film(30, "A_AC3")));
    tv.at(2000);
    tv.calls();
    tv.seek(20_500);
    assert_eq!(tv.calls(), ["seek 20500"]);
    tv.until(|tv| tv.fed() > 0);
    tv.settle();
    let told = tv.told().fed.clone();
    // The pictures since the keyframe, and the sound from where it plays.
    assert_eq!((told[0][0], millis(told[1][0])), (ticks(20_000), 20_512));
    // It still says where it was.
    tv.at(2200);
    assert_eq!((tv.position(), tv.view().reported), (20_500, None));
    tv.say(Said::SeekDone);
    tv.at(20_600);
    assert_eq!(tv.view().reported.map(millis), Some(20_600));
    // One before the pipeline opened is made once it has.
    tv.load(request());
    tv.until(|tv| tv.told().plans.len() == 2);
    tv.seek(9000);
    assert!(!tv.called("seek 9000"));
    tv.say(Said::Loaded);
    assert!(tv.called("seek 9000"));
}

#[test]
fn a_file_that_comes_too_slowly_holds_the_pipeline_until_there_is_enough() {
    let bytes = film(20, "A_AC3");
    let (half, all) = (bytes.len() / 2, bytes.len());
    let server = Server::new(bytes);
    server.given.store(half, Ordering::SeqCst);
    let mut tv = Tv::playing(&server);
    tv.calls();
    for at in (1000..9500).step_by(500) {
        tv.at(at);
    }
    assert_eq!((tv.events(), tv.calls()), (vec![], Vec::<String>::new()));
    tv.at(9900);
    assert_eq!((tv.events(), tv.calls()), (vec![EngineEvent::Waiting(true)], vec!["pause".into()]));
    // That it stands isn't the person's pause.
    tv.say(Said::Paused);
    assert_eq!(tv.events(), []);
    // One of theirs has nothing more to come from the pipeline.
    tv.player.command(Command::Pause, tv.now);
    assert_eq!(tv.events(), [EngineEvent::Paused]);
    tv.player.command(Command::Play, tv.now);
    assert_eq!(tv.events(), [EngineEvent::Waiting(true)]);
    server.given.store(all, Ordering::SeqCst);
    tv.until(|tv| tv.called("play"));
    tv.say(Said::Playing);
    assert_eq!(tv.events(), [EngineEvent::Waiting(false), EngineEvent::Playing]);
}

#[test]
fn a_sound_that_ends_long_before_the_picture_holds_nothing_up() {
    // More pictures than are held at once come after it: its end isn't known yet.
    let mut tv = Tv::new(&Server::new(film_of(6, "A_AC3", 1, 700_000)), None);
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    tv.say(Said::Loaded);
    tv.until(|tv| tv.called("play"));
    tv.say(Said::Shown(1));
    tv.events();
    tv.calls();
    for at in (500..3000).step_by(100) {
        // The file comes as fast as it plays.
        tv.until(|tv| tv.player.film.as_ref().unwrap().reader.holds(RESTART));
        tv.say(Said::At(at * 1_000_000));
        tv.player.look(tv.now);
    }
    assert_eq!((tv.events(), tv.calls()), (vec![], Vec::<String>::new()));
}

#[test]
fn the_end_is_said_once_with_the_pipelines_word_or_without() {
    for says in [true, false] {
        let mut tv = Tv::playing(&Server::new(film(4, "A_AC3")));
        tv.at(1500);
        tv.at(3000);
        assert!(tv.called("end"));
        tv.at(3960);
        assert_eq!(tv.events(), []);
        if says {
            tv.say(Said::Ended);
        }
        tv.pass(Duration::from_secs(4));
        assert_eq!(tv.events(), [EngineEvent::Ended]);
        tv.say(Said::Ended);
        assert_eq!(tv.events(), []);
        // Going back from there plays again.
        tv.calls();
        tv.seek(1000);
        tv.until(|tv| tv.fed() > 0);
        assert_eq!(tv.calls()[0], "seek 1000");
    }
}

#[test]
fn a_decoder_that_isnt_free_yet_is_asked_for_again() {
    let mut tv = Tv::new(&Server::new(film(8, "A_AC3")), None);
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    let busy = || Said::Failed { code: NO_RESOURCES, text: "Resource Allocation Error".into() };
    for tries in 1..TRIES as usize {
        tv.say(busy());
        // The one that goes says so.
        tv.say(Said::Unloaded);
        tv.pass(TRY_AGAIN);
        assert_eq!(tv.opened(), (tries, tries));
        // It waits for a window of its own.
        assert!(tv.window());
        tv.settle();
        assert_eq!(tv.opened(), (tries + 1, tries));
        assert_eq!(tv.told().plans[tries].window.as_deref(), Some("another"));
    }
    tv.events();
    tv.say(busy());
    assert_eq!(error(&tv.events()), Some((DECODE, "video pipeline 601: Resource Allocation Error", true)));
    assert_eq!(tv.view().released, [1]);
}

#[test]
fn a_decoder_the_tv_takes_back_parks_the_film_where_it_was() {
    let taken = Said::Failed { code: TAKEN, text: "taken".into() };
    for said in [Said::Unloaded, taken] {
        let mut tv = Tv::playing(&Server::new(film(8, "A_AC3")));
        tv.at(1500);
        tv.say(said);
        assert_eq!(tv.events(), [EngineEvent::Paused]);
        assert_eq!((tv.view().parked.map(millis), tv.told().gone), (Some(1500), 1));
        assert_eq!(tv.view().released, [1]);
    }
    // What was asked of it meanwhile isn't lost.
    let mut tv = Tv::playing(&Server::new(film(8, "A_AC3")));
    tv.at(1500);
    let jump = {
        let mut view = tv.view();
        view.jump += 1;
        view.stand(ticks(6000));
        view.jump
    };
    tv.say(Said::Unloaded);
    assert_eq!(tv.view().parked.map(millis), Some(6000));
    tv.player.command(Command::Seek { to: ticks(6000), jump }, tv.now);
    assert_eq!(tv.view().asked, Some(false));
    tv.player.command(Command::Play, tv.now);
    assert_eq!(tv.view().asked, Some(true));
    tv.player.command(Command::Pause, tv.now);
    assert_eq!(tv.view().asked, None);
    // Before a picture shows there is nothing to go back to.
    let mut tv = Tv::new(&Server::new(film(8, "A_AC3")), None);
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    tv.events();
    tv.say(Said::Unloaded);
    assert_eq!(error(&tv.events()), Some((DECODE, "pipeline: the TV closed it", true)));
}

#[test]
fn whatever_goes_wrong_is_said_once_with_its_kind() {
    let server = Server::new(film(8, "A_AC3"));
    let mut tv = Tv::playing(&server);
    tv.told().refuses = true;
    tv.say(Said::At(1_000_000_000));
    for _ in 0..MOST_REFUSED {
        tv.player.look(tv.now);
    }
    assert_eq!(error(&tv.events()), Some((DECODE, "audio output: nothing more is taken", false)));
    let mut tv = Tv::playing(&server);
    tv.told().breaks = Some("the TV doesn't pass the sound on as it is");
    tv.settle();
    let events = tv.events();
    assert_eq!(error(&events), Some((DECODE, "audio output: the TV doesn't pass the sound on as it is", false)));
    // What a pipeline that is gone still says is nobody's news.
    tv.say(Said::Failed { code: 200, text: "late".into() });
    assert_eq!(tv.events(), []);
    // A picture that never comes.
    let mut tv = Tv::new(&server, None);
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    tv.say(Said::Loaded);
    tv.events();
    tv.pass(BUDGET + Duration::from_secs(1));
    assert_eq!(error(&tv.events()), Some((DECODE, "no picture in time", true)));
}

#[test]
fn a_film_that_cant_have_both_layers_never_opens_the_pipeline_for_them() {
    let request = || LoadRequest { own_player: Some(OwnPlayer { fel: true, truehd: false }), ..request() };
    let mut tv = Tv::new(&Server::new(film(4, "A_AC3")), None);
    tv.load(request());
    tv.until(|tv| tv.view().events.iter().any(|e| matches!(e, EngineEvent::Error { .. })));
    assert_eq!(error(&tv.events()), Some((SOURCE, "format: no full enhancement layer", true)));
    assert!(tv.told().plans.is_empty());
    // One that can.
    tv.player.layers = |_, first| {
        assert_eq!((first.len(), first[0].keyframe), (FIRST, true));
        Ok(Box::new(AsTheyAre))
    };
    tv.load(request());
    tv.until(|tv| !tv.told().plans.is_empty());
    assert_eq!(tv.told().plans[0].own, OwnPlayer { fel: true, truehd: false });
}

#[test]
fn a_sound_the_pipeline_doesnt_know_is_never_left_out() {
    let mut tv = Tv::new(&Server::new(film(4, "A_MPEG/L3")), None);
    tv.load(request());
    tv.until(|tv| tv.view().events.iter().any(|e| matches!(e, EngineEvent::Error { .. })));
    assert_eq!(error(&tv.events()), Some((SOURCE, "container: a sound this player doesn't take", true)));
    assert!(tv.told().plans.is_empty());
}

#[test]
fn the_picture_waits_for_its_sound_but_not_for_long() {
    let server = Server::new(film(8, "A_AC3"));
    for comes in [true, false] {
        let mut tv = Tv::new(&server, None);
        tv.told().silent = true;
        tv.load(request());
        tv.until(|tv| !tv.told().plans.is_empty());
        tv.say(Said::Loaded);
        tv.until(|tv| tv.fed() > 0);
        tv.settle();
        assert!(!tv.called("play"));
        if comes {
            tv.told().silent = false;
            tv.settle();
        } else {
            tv.pass(SOUND);
        }
        assert!(tv.called("play"));
    }
}

#[test]
fn a_start_is_struck_out_once_the_film_played_or_ended_well() {
    let folder = pley_core::device::scratch_dir("own-player-film");
    std::fs::create_dir_all(&folder).unwrap();
    let starts = Starts::new(&folder, "33.22.11", "0.1.29", Default::default());
    let server = Server::new(film(8, "A_AC3"));
    let written = || folder.join("own-player.json").exists();
    let mut tv = Tv::new(&server, Some(starts));
    tv.load(request());
    tv.settle();
    assert!(written());
    tv.player.command(Command::Unload, tv.now);
    assert!(!written());
    tv.load(request());
    tv.until(|tv| tv.told().plans.len() == 2);
    tv.say(Said::Loaded);
    tv.until(|tv| tv.called("play"));
    tv.say(Said::Shown(1));
    tv.settle();
    assert!(written());
    tv.pass(STEADY + Duration::from_secs(1));
    assert!(!written());
    // A jump may go wrong as a start may.
    tv.seek(5000);
    assert!(written());
    tv.pass(STEADY + Duration::from_secs(1));
    assert!(!written());
}

#[test]
fn a_film_left_before_it_opened_strikes_nothing_out() {
    let folder = pley_core::device::scratch_dir("own-player-left");
    std::fs::create_dir_all(&folder).unwrap();
    let starts = || Starts::new(&folder, "33.22.11", "0.1.29", Default::default());
    // The app went down once.
    starts().begin();
    let server = Server::new(film(8, "A_AC3"));
    server.given.store(0, Ordering::SeqCst);
    let mut tv = Tv::new(&server, Some(starts()));
    tv.load(request());
    tv.player.look(tv.now);
    tv.player.command(Command::Unload, tv.now);
    starts().begin();
    assert!(!starts().allowed());
}
