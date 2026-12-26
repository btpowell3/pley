//! The TV's modes: which one plays a video without judder and in its own colors, switching to it
//! before the video opens, and back once the last one closed.
//!
//! The console shows a video at whatever rate and range its output runs. It lists the modes the TV
//! takes, and an app may ask for one while it is on screen. Dolby Vision and HDR10 only show in a
//! mode asked for as such, and the console's player looks at the mode as it opens a source, so the
//! mode is set first.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use pley_demux::Hdr10;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Display::Core::{
    HdmiDisplayColorSpace, HdmiDisplayHdr2086Metadata, HdmiDisplayHdrOption, HdmiDisplayInformation, HdmiDisplayMode,
};
use windows::UI::Core::{CoreDispatcher, CoreDispatcherPriority, DispatchedHandler};
use windows::core::{Error, IInspectable, Result};

/// How far a mode's rate may be from the video's: 23.976 never matches 24.
const TOLERANCE_HZ: f64 = 0.01;
/// The fastest mode a video plays in: the console plays none in its 120 Hz modes.
const MAX_HZ: f64 = 60.0;

/// How a video's brightness and colors are sent to the TV.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    Sdr,
    Hdr10,
    DolbyVision,
}

/// A mode of the TV's, as the console lists it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: f64,
    pub bits_per_pixel: u16,
    pub bt2020: bool,
    pub hdr10: bool,
    pub dolby_vision: bool,
}

impl Mode {
    fn shows(&self, range: Range) -> bool {
        match range {
            Range::Sdr => true,
            Range::Hdr10 => self.hdr10 && self.bt2020,
            Range::DolbyVision => self.dolby_vision,
        }
    }

    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn plays(&self) -> bool {
        self.hz <= MAX_HZ + TOLERANCE_HZ
    }

    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Which multiple of `fps` it runs at, 1 for the same rate; none when frames would last
    /// unequally long.
    fn multiple_of(&self, fps: f64) -> Option<u32> {
        if fps <= 1.0 || !self.plays() {
            return None;
        }
        let times = (self.hz / fps).round();
        (times >= 1.0 && (self.hz / times - fps).abs() <= TOLERANCE_HZ).then_some(times as u32)
    }
}

/// What a video asks of the display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wanted {
    /// Its frame rate, where the display is to follow it.
    pub fps: Option<f64>,
    pub range: Range,
}

/// Which of `modes` plays the video, by its place; none when the display stays as it is, in the
/// mode `now` sending `showing`. The console's own mode is `own`.
///
/// The resolution stays unless only another one shows the video's range. The rate is the video's
/// or the lowest multiple of it up to 60 Hz; without one it is the console's own, or the nearest
/// to it that videos play in.
pub fn choose(modes: &[Mode], now: &Mode, own: &Mode, showing: Range, wanted: &Wanted) -> Option<usize> {
    let fps = wanted.fps;
    let settled = showing == wanted.range && now.plays() && (wanted.range == Range::Sdr || now.shows(wanted.range));
    if settled && fps.map_or((now.hz - own.hz).abs() <= TOLERANCE_HZ, |fps| now.multiple_of(fps).is_some()) {
        return None;
    }
    let shows = || modes.iter().enumerate().filter(|(_, m)| m.plays() && m.shows(wanted.range));
    let mut fit: Vec<(usize, &Mode)> = shows().filter(|(_, m)| m.size() == now.size()).collect();
    if fit.is_empty() {
        let nearest = shows().map(|(_, m)| m.pixels().abs_diff(now.pixels())).min()?;
        fit = shows().filter(|(_, m)| m.pixels().abs_diff(now.pixels()) == nearest).collect();
    }
    // Among modes of one rate: the colors made for the range, enough bits for HDR, then those in
    // use, so that nothing goes black without need.
    let rank = |m: &Mode| {
        let colors = match wanted.range {
            Range::Sdr => m.bt2020,
            _ => m.bits_per_pixel < 30,
        };
        (colors, m.bits_per_pixel != now.bits_per_pixel || m.bt2020 != now.bt2020)
    };
    let matching = fps.and_then(|fps| {
        fit.iter().filter_map(|(at, m)| Some((m.multiple_of(fps)?, rank(m), *at))).min().map(|(.., at)| at)
    });
    let best = matching.or_else(|| {
        let away = |m: &Mode| ((m.hz - own.hz).abs() * 1000.0) as u64;
        fit.iter().map(|(at, m)| (away(m), rank(m), *at)).min().map(|(.., at)| at)
    })?;
    let as_now = modes[best].size() == now.size() && (modes[best].hz - now.hz).abs() <= TOLERANCE_HZ;
    (!as_now || showing != wanted.range).then_some(best)
}

/// What the TV takes, and what it shows now.
#[derive(Clone, Debug, Default)]
pub struct Modes {
    pub all: Vec<Mode>,
    pub now: Option<Mode>,
}

/// The console's HDMI port.
struct Hdmi {
    info: HdmiDisplayInformation,
    /// The window's thread, where alone modes are asked for.
    dispatcher: CoreDispatcher,
}

#[derive(Default)]
struct State {
    /// The system's own modes, in the order of [`Modes::all`].
    listed: Vec<HdmiDisplayMode>,
    modes: Modes,
    /// The console's own mode, from before the first video changed it.
    own: Option<Mode>,
    showing: Range,
    /// A video changed it, and it wasn't given back since.
    changed: bool,
    /// The console's own mode was asked for, and isn't known to be back.
    going_back: bool,
    /// The last video that asked: only it gives the display back.
    holder: u64,
}

impl State {
    /// A video changes the mode.
    fn change(&mut self) {
        if !self.changed && !self.going_back {
            self.own = self.modes.now;
        }
        self.changed = true;
    }

    /// The TV shows a video's mode, unless it was given back meanwhile and is on its way to the
    /// console's own.
    fn show(&mut self, mode: Mode, range: Range) {
        if self.changed {
            (self.modes.now, self.showing, self.going_back) = (Some(mode), range, false);
        }
    }

    /// The console's own mode is asked for. A video that comes before it is back chooses by that,
    /// and not by the last video's.
    fn give_back(&mut self) {
        (self.showing, self.changed, self.going_back) = (Range::Sdr, false, true);
        self.modes.now = self.own.or(self.modes.now);
    }

    /// The console didn't go back: it is still in a video's mode.
    fn stay(&mut self) {
        (self.changed, self.going_back) = (true, false);
    }

    /// What the console says of the TV: of its mode, also of one that is on its way out.
    fn read(&mut self, all: Vec<Mode>, now: Option<Mode>) {
        let now = if self.going_back { self.own.or(now) } else { now };
        self.modes = Modes { all, now };
    }

    /// Which mode a video gets, as [`choose`] says.
    fn choose(&self, wanted: &Wanted) -> Option<usize> {
        let now = self.modes.now?;
        let own = self.own.filter(|_| self.changed).unwrap_or(now);
        choose(&self.modes.all, &now, &own, self.showing, wanted)
    }
}

struct Inner {
    hdmi: Option<Hdmi>,
    state: Mutex<State>,
    /// Told when the TV's modes are others than before.
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for the console's own mode, without waiting for it.
    fn go_back(self: &Arc<Inner>, mut state: MutexGuard<'_, State>) {
        let Some(hdmi) = &self.hdmi else { return };
        state.give_back();
        drop(state);
        let (info, weak) = (hdmi.info.clone(), Arc::downgrade(self));
        let handler = DispatchedHandler::new(move || {
            let Some(inner) = weak.upgrade() else { return Ok(()) };
            let weak = weak.clone();
            let asked = info.SetDefaultDisplayModeAsync().and_then(|asked| {
                asked.when(move |done| {
                    let Some(inner) = weak.upgrade() else { return };
                    if let Err(e) = done {
                        return inner.stays(&e);
                    }
                    inner.state().going_back = false;
                    inner.read();
                })
            });
            asked.inspect_err(|e| inner.stays(e))
        });
        // As urgent as a video's own mode, so that the last asked for is the one that stays.
        if let Err(e) = hdmi.dispatcher.RunAsync(CoreDispatcherPriority::High, &handler) {
            self.stays(&e);
        }
    }

    /// The console didn't go back to its own mode.
    fn stays(&self, e: &Error) {
        log::warn!("the display keeps the video's mode: {e}");
        self.state().stay();
        self.read();
    }

    /// Reads the modes anew.
    fn read(&self) {
        let Some(hdmi) = &self.hdmi else { return };
        let listed = match hdmi.info.GetSupportedDisplayModes() {
            Ok(list) => list.into_iter().filter(|m| m.StereoEnabled() != Ok(true)).collect::<Vec<_>>(),
            Err(e) => return log::warn!("the TV's modes aren't known: {e}"),
        };
        let (listed, all) = listed.into_iter().filter_map(|m| mode(&m).ok().map(|as_read| (m, as_read))).unzip();
        let now = hdmi.info.GetCurrentDisplayMode().and_then(|m| mode(&m)).ok();
        let mut state = self.state();
        state.listed = listed;
        let others = state.modes.all != all;
        state.read(all, now);
        drop(state);
        if let Some(tell) = self.changed.get().filter(|_| others) {
            tell();
        }
    }
}

/// The display, shared by the players. Without the console's HDMI port (on a computer) it has no
/// modes, and nothing changes.
#[derive(Clone)]
pub struct Display {
    inner: Arc<Inner>,
}

/// What became of a video's wish.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matched {
    /// The TV changes modes, and shows nothing for a moment.
    pub switched: bool,
    /// The range the TV is sent now.
    pub range: Range,
}

impl Display {
    /// The display of the calling thread's window.
    pub fn new(dispatcher: CoreDispatcher) -> Display {
        let hdmi = HdmiDisplayInformation::GetForCurrentView().ok().map(|info| Hdmi { info, dispatcher });
        let display = Display { inner: Arc::new(Inner { hdmi, state: Mutex::default(), changed: OnceLock::new() }) };
        display.inner.read();
        if let Some(hdmi) = &display.inner.hdmi {
            let weak = Arc::downgrade(&display.inner);
            let changed = TypedEventHandler::<HdmiDisplayInformation, IInspectable>::new(move |_, _| {
                if let Some(inner) = weak.upgrade() {
                    inner.read();
                }
                Ok(())
            });
            if let Err(e) = hdmi.info.DisplayModesChanged(&changed) {
                log::warn!("another TV's modes won't be known: {e}");
            }
        }
        display
    }

    /// Calls `tell` when the TV takes other modes than before: another TV, or its own settings
    /// changed.
    pub fn on_change(&self, tell: impl Fn() + Send + Sync + 'static) {
        let _ = self.inner.changed.set(Box::new(tell));
    }

    /// The app is on screen again, after others that had modes of their own.
    pub fn shown(&self) {
        let state = self.inner.state();
        // Asked for while the app was hidden, the console may not have gone back.
        if state.changed || state.going_back {
            self.inner.go_back(state);
        } else {
            drop(state);
        }
        self.inner.read();
    }

    /// A display without modes, for a player outside a window.
    pub fn none() -> Display {
        Display { inner: Arc::new(Inner { hdmi: None, state: Mutex::default(), changed: OnceLock::new() }) }
    }

    /// Whether there are modes to choose from.
    pub fn can_switch(&self) -> bool {
        self.inner.state().modes.all.len() > 1
    }

    pub fn modes(&self) -> Modes {
        self.inner.state().modes.clone()
    }

    /// Sets the display up for a video, and says to `done` once it is: at once when it stays as it
    /// is, else from another thread. The video has the display until [`Display::release`] with the
    /// number this answers.
    pub fn match_to(&self, wanted: &Wanted, hdr10: Option<&Hdr10>, done: impl FnOnce(Matched) + Send + 'static) -> u64 {
        let mut state = self.inner.state();
        state.holder += 1;
        let holder = state.holder;
        let as_it_is = Matched { switched: false, range: state.showing };
        let found = self.inner.hdmi.as_ref().and_then(|hdmi| {
            let at = state.choose(wanted)?;
            Some((hdmi, state.modes.all[at], state.listed[at].clone()))
        });
        let Some((hdmi, mode, listed)) = found else {
            drop(state);
            done(as_it_is);
            return holder;
        };
        // Even a change refused may go part of the way.
        state.change();
        drop(state);
        log::info!("the display goes to {}×{} at {:.3} Hz, {:?}", mode.width, mode.height, mode.hz, wanted.range);
        let range = wanted.range;
        let option = match range {
            Range::Sdr => HdmiDisplayHdrOption::None,
            Range::Hdr10 => HdmiDisplayHdrOption::Eotf2084,
            Range::DolbyVision => HdmiDisplayHdrOption::DolbyVisionLowLatency,
        };
        let light = hdr10.filter(|_| range == Range::Hdr10).map(light);
        let inner = self.inner.clone();
        // Told once, by whichever comes: the console's answer, or that it couldn't be asked.
        let done = Arc::new(Mutex::new(Some(move |made: Result<bool>| {
            let switched = matches!(made, Ok(true));
            if switched {
                inner.state().show(mode, range);
            } else {
                log::warn!("the display stays as it was: {made:?}");
            }
            done(if switched { Matched { switched, range } } else { as_it_is });
        })));
        let tell = move |made| {
            let done = done.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(done) = done {
                done(made);
            }
        };
        let (info, answered) = (hdmi.info.clone(), tell.clone());
        let ask = DispatchedHandler::new(move || {
            let asked = match light {
                Some(light) => info.RequestSetCurrentDisplayModeWithHdrAndMetadataAsync(&listed, option, light),
                None => info.RequestSetCurrentDisplayModeWithHdrAsync(&listed, option),
            };
            let answered = answered.clone();
            if let Err(e) = asked.and_then(|asked| asked.when(answered.clone())) {
                answered(Err(e));
            }
            Ok(())
        });
        if let Err(e) = hdmi.dispatcher.RunAsync(CoreDispatcherPriority::High, &ask) {
            tell(Err(e));
        }
        holder
    }

    /// Gives the display back to the console, unless another video has it since `holder` did.
    /// Doesn't wait.
    pub fn release(&self, holder: u64) {
        let state = self.inner.state();
        if state.holder == holder && state.changed {
            self.inner.go_back(state);
        }
    }
}

fn mode(m: &HdmiDisplayMode) -> Result<Mode> {
    Ok(Mode {
        width: m.ResolutionWidthInRawPixels()?,
        height: m.ResolutionHeightInRawPixels()?,
        hz: m.RefreshRate()?,
        bits_per_pixel: m.BitsPerPixel()?,
        bt2020: m.ColorSpace()? == HdmiDisplayColorSpace::BT2020,
        hdr10: m.IsSmpte2084Supported()?,
        dolby_vision: m.IsDolbyVisionLowLatencySupported()?,
    })
}

/// The video's light as HDMI sends it (CTA-861.3), whose brightest is in whole cd/m².
fn light(h: &Hdr10) -> HdmiDisplayHdr2086Metadata {
    let short = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
    HdmiDisplayHdr2086Metadata {
        RedPrimaryX: h.red.0,
        RedPrimaryY: h.red.1,
        GreenPrimaryX: h.green.0,
        GreenPrimaryY: h.green.1,
        BluePrimaryX: h.blue.0,
        BluePrimaryY: h.blue.1,
        WhitePointX: h.white.0,
        WhitePointY: h.white.1,
        MaxMasteringLuminance: short(h.max_luminance / 10_000),
        MinMasteringLuminance: short(h.min_luminance),
        MaxContentLightLevel: h.max_cll,
        MaxFrameAverageLightLevel: h.max_fall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: f64 = 24_000.0 / 1001.0;

    fn mode(size: (u32, u32), hz: f64, bits_per_pixel: u16, bt2020: bool) -> Mode {
        Mode { width: size.0, height: size.1, hz, bits_per_pixel, bt2020, hdr10: bt2020, dolby_vision: false }
    }

    /// A 4K HDR TV on the console: each rate in 4K and Full HD, in SDR and, in 4K, HDR10 and
    /// Dolby Vision.
    fn tv() -> Vec<Mode> {
        let mut modes = Vec::new();
        for hz in [23.976, 24.0, 50.0, 59.94, 60.0, 119.88, 120.0] {
            modes.push(mode((1920, 1080), hz, 24, false));
            modes.push(mode((3840, 2160), hz, 24, false));
            if hz <= 60.0 {
                modes.push(mode((3840, 2160), hz, 24, true));
                modes.push(Mode { dolby_vision: true, ..mode((3840, 2160), hz, 30, true) });
            }
        }
        modes
    }

    fn at(modes: &[Mode], size: (u32, u32), hz: f64) -> Mode {
        *modes.iter().find(|m| m.size() == size && m.hz == hz).unwrap()
    }

    fn uhd(hz: f64) -> Mode {
        at(&tv(), (3840, 2160), hz)
    }

    fn wanted(fps: f64, range: Range) -> Wanted {
        Wanted { fps: Some(fps), range }
    }

    fn chosen(now: Mode, showing: Range, wanted: &Wanted) -> Option<Mode> {
        let modes = tv();
        choose(&modes, &now, &now, showing, wanted).map(|at| modes[at])
    }

    #[test]
    fn a_video_gets_its_own_rate_or_a_multiple_of_it() {
        let rate = |fps| chosen(uhd(60.0), Range::Sdr, &wanted(fps, Range::Sdr)).map(|m| m.hz);
        assert_eq!(rate(FILM), Some(23.976), "never 24");
        assert_eq!(rate(24.0), Some(24.0), "never 23.976");
        assert_eq!(rate(25.0), Some(50.0));
        assert_eq!(rate(50.0), Some(50.0));
        assert_eq!(rate(30_000.0 / 1001.0), Some(59.94));
        assert_eq!(rate(60_000.0 / 1001.0), Some(59.94));
        assert_eq!(rate(30.0), None, "60 shows each twice already");
        assert_eq!(rate(17.0), None, "no mode shows it evenly");
        // A mode past 60 Hz isn't one to play in, though 24 goes into 120.
        assert_eq!(chosen(uhd(120.0), Range::Sdr, &wanted(24.0, Range::Sdr)).map(|m| m.hz), Some(24.0));
    }

    #[test]
    fn the_rate_stays_when_it_isnt_to_be_matched() {
        let unmatched = |range| Wanted { fps: None, range };
        assert_eq!(chosen(uhd(60.0), Range::Sdr, &unmatched(Range::Sdr)), None);
        // HDR needs its own mode all the same, at the rate in use.
        let hdr = chosen(uhd(59.94), Range::Sdr, &unmatched(Range::Hdr10)).unwrap();
        assert_eq!((hdr.hz, hdr.bt2020, hdr.bits_per_pixel), (59.94, true, 30));
    }

    #[test]
    fn no_video_plays_in_a_120_hz_mode() {
        let unmatched = Wanted { fps: None, range: Range::Sdr };
        for asked in [unmatched, wanted(17.0, Range::Sdr)] {
            assert_eq!(chosen(uhd(120.0), Range::Sdr, &asked).map(|m| m.hz), Some(60.0));
        }
        let only = [uhd(120.0)];
        assert_eq!(choose(&only, &only[0], &only[0], Range::Sdr, &unmatched), None, "a TV with no other mode");
        // It is in 60 already, for a video, and stays.
        assert_eq!(choose(&tv(), &uhd(60.0), &uhd(120.0), Range::Sdr, &unmatched), None);
    }

    #[test]
    fn hdr_gets_a_mode_that_shows_it_with_enough_bits() {
        let hdr = chosen(uhd(60.0), Range::Sdr, &wanted(FILM, Range::Hdr10)).unwrap();
        assert_eq!((hdr.hz, hdr.hdr10, hdr.bt2020, hdr.bits_per_pixel), (23.976, true, true, 30));
        let dolby = chosen(uhd(60.0), Range::Sdr, &wanted(24.0, Range::DolbyVision)).unwrap();
        assert!(dolby.dolby_vision && dolby.hz == 24.0);
        // 24 bits are better than no HDR.
        let few = [uhd(60.0), mode((3840, 2160), 60.0, 24, true)];
        assert_eq!(choose(&few, &few[0], &few[0], Range::Sdr, &wanted(FILM, Range::Hdr10)), Some(1));
        // The TV shows none: it stays.
        assert_eq!(choose(&few, &few[0], &few[0], Range::Sdr, &wanted(60.0, Range::DolbyVision)), None);
    }

    #[test]
    fn the_resolution_changes_only_for_hdr() {
        let hd = at(&tv(), (1920, 1080), 60.0);
        assert_eq!(chosen(hd, Range::Sdr, &wanted(FILM, Range::Sdr)).map(|m| m.size()), Some((1920, 1080)));
        assert_eq!(chosen(hd, Range::Sdr, &wanted(FILM, Range::Hdr10)).map(|m| m.size()), Some((3840, 2160)));
    }

    #[test]
    fn the_next_episode_changes_nothing_and_an_sdr_one_leaves_hdr() {
        let modes = tv();
        let first = choose(&modes, &uhd(60.0), &uhd(60.0), Range::Sdr, &wanted(FILM, Range::Hdr10)).unwrap();
        assert_eq!(choose(&modes, &modes[first], &uhd(60.0), Range::Hdr10, &wanted(FILM, Range::Hdr10)), None);
        let sdr = chosen(modes[first], Range::Hdr10, &wanted(FILM, Range::Sdr)).unwrap();
        assert_eq!((sdr.hz, sdr.bt2020), (23.976, false));
    }

    /// A TV at 60 Hz that a film has changed to its own rate.
    fn with_a_film() -> State {
        let mut state = State::default();
        state.read(tv(), Some(uhd(60.0)));
        state.change();
        state.show(uhd(23.976), Range::Sdr);
        state
    }

    #[test]
    fn a_video_right_after_another_chooses_by_the_mode_that_is_coming_back() {
        let mut state = with_a_film();
        assert_eq!(state.choose(&wanted(FILM, Range::Sdr)), None, "it is in the film's rate");
        state.give_back();
        // The console says yet what it was.
        state.read(tv(), Some(uhd(23.976)));
        let again = state.choose(&wanted(FILM, Range::Sdr)).map(|at| state.modes.all[at].hz);
        assert_eq!(again, Some(23.976), "the console is leaving it");
        state.change();
        state.show(uhd(23.976), Range::Sdr);
        assert_eq!((state.own, state.modes.now), (Some(uhd(60.0)), Some(uhd(23.976))));
    }

    #[test]
    fn a_video_after_one_whose_mode_stayed_chooses_by_that() {
        let mut state = with_a_film();
        state.give_back();
        state.stay();
        state.read(tv(), Some(uhd(23.976)));
        let next = state.choose(&wanted(60.0, Range::Sdr)).map(|at| state.modes.all[at].hz);
        assert_eq!(next, Some(60.0));
        assert_eq!((state.own, state.changed), (Some(uhd(60.0)), true), "it is given back later");
    }

    #[test]
    fn a_video_of_no_known_rate_after_a_film_gets_the_consoles_own() {
        let state = with_a_film();
        let unmatched = Wanted { fps: None, range: Range::Sdr };
        assert_eq!(state.choose(&unmatched).map(|at| state.modes.all[at].hz), Some(60.0));
    }

    #[test]
    fn the_videos_light_goes_to_the_tv_in_hdmis_units() {
        let h = Hdr10 {
            red: (34_000, 16_000),
            max_luminance: 10_000_000,
            min_luminance: 50,
            max_cll: 1000,
            max_fall: 400,
            ..Hdr10::default()
        };
        let sent = light(&h);
        assert_eq!((sent.RedPrimaryX, sent.RedPrimaryY), (34_000, 16_000));
        assert_eq!((sent.MaxMasteringLuminance, sent.MinMasteringLuminance), (1000, 50));
        assert_eq!((sent.MaxContentLightLevel, sent.MaxFrameAverageLightLevel), (1000, 400));
    }
}
