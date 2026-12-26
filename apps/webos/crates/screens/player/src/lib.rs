//! Pley for LG TV's video player: the controls, the timeline and its previews, the
//! panels, Skip and Up Next, and the subtitles over the picture.
//!
//! The screen ([`PlayerScreen`]) owns one [`pley_player::PlaybackController`] on the TV's engine
//! and draws over a transparent frame, so the picture the TV's media pipeline shows under the
//! interface is seen everywhere the player draws nothing. What the screen shows and how it
//! answers keys lives in [`PlayerView`], which drives the playback through the [`Playback`]
//! trait so it can be tested against a stand-in.
//!
//! A video on the USB drive ([`PlayRequest::file`]) plays the same way, with no server behind
//! it: pley-local answers for it, and finding subtitles isn't offered.

mod chapters;
mod clock;
mod controls;
mod overlays;
mod panels;
mod playback;
mod previews;
mod subtitles;
mod text;
mod view;

use std::sync::Arc;

use pley_base::{Product, product};
use pley_core::{Announced, Device, Place};
use pley_i18n::t;
use pley_player::controller::Phase;
use pley_player::{PlaybackController, SavedPlayback};
use pley_shell::{AppCx, AppEvent, Chrome, PlayQueue, PlayRequest, Route, Screen};
use pley_ui::Ui;

pub use controls::{Btn, RowOptions, method_badge};
pub use overlays::readout;
pub use panels::{Panel, Pick, info as info_panel, live_info_sections, live_readout_lines};
pub use playback::Playback;
pub use previews::{KEEP_SHEET_S, Previews, Tile, Want};
pub use view::{CONFIRM_MS, FrameEnv, HIDE_AFTER_MS, Out, PlayerView, STOPPED_LEAVE_MS, Style, Target, keeps_awake};

/// What the player says when a drive's video is opened and the drive is gone.
pub fn no_drive() -> &'static str {
    t!("player.errors.noDrive")
}

/// The screen of `route` when it is one of this crate's pages: the video player.
pub fn screen(route: &Route, _cx: &mut AppCx) -> Option<Box<dyn Screen>> {
    match route {
        Route::Player(request) => Some(Box::new(PlayerScreen::new(request.clone()))),
        _ => None,
    }
}

/// Whether a video the system's Home interrupted waits paused as the app shows again. Always on an
/// LG TV, as in the Samsung app; elsewhere it plays on unless it was paused, as on Android TV.
fn comes_back_paused(saved: &SavedPlayback) -> bool {
    !saved.playing || product() == Product::Lg
}

/// The player's request in pley-player's terms.
pub fn player_request(r: &PlayRequest) -> pley_player::PlayRequest {
    pley_player::PlayRequest {
        item_id: r.item_id,
        file_id: r.file_id,
        start_ms: r.start_ms.map(|ms| ms.min(i64::MAX as u64) as i64),
        from_start: r.from_start,
        audio_index: r.audio_index,
        subtitle_index: r.subtitle_index,
        queue: r.queue.as_ref().map(|q| match q {
            PlayQueue::Playlist(id) => pley_player::Queue::Playlist(*id),
            PlayQueue::Collection(id) => pley_player::Queue::Collection(*id),
            PlayQueue::Collections(ids) => pley_player::Queue::Collections(ids.clone()),
        }),
    }
}

/// The video player page (`TvPlayerScreen.kt`; the TV app's `ui/player/player.tsx`): one
/// playback, made on the first frame (a factory may be asked for a screen it then drops), let go
/// while the TV hides the app and made again where it was when it shows.
pub struct PlayerScreen {
    request: PlayRequest,
    playback: Option<PlaybackController>,
    view: PlayerView,
    /// Where it was when the TV hid the app.
    saved: Option<SavedPlayback>,
    started: bool,
    device: Option<Arc<dyn Device>>,
    /// The TV's screen saver is kept away (while the video plays).
    awake: bool,
    /// What plays, for the system's media controls.
    announced: Announced,
}

impl PlayerScreen {
    /// The player for `request`; nothing plays before its first frame.
    pub fn new(request: PlayRequest) -> PlayerScreen {
        PlayerScreen {
            request,
            playback: None,
            view: PlayerView::new(),
            saved: None,
            started: false,
            device: None,
            awake: false,
            announced: Announced::default(),
        }
    }

    /// Makes the playback: the music gives way (one thing plays at a time), and the controller
    /// starts on the TV's engine, its seek previews fetched with the pictures' fetcher. A video on
    /// the drive plays from the file, the drive's own; anything else through the server. False
    /// without a server, or for a file whose drive isn't plugged in.
    fn begin(&mut self, request: pley_player::PlayRequest, pressed_at: f64, cx: &mut AppCx) -> bool {
        let env = match &self.request.file {
            Some(file) => {
                let drive = cx.device().drive().filter(|d| d.readable() && file.starts_with(&d.root));
                let Some(drive) = drive else { return false };
                self.view.set_can_find(false);
                cx.local_player_env(file.clone(), drive.root)
            }
            None => match cx.player_env() {
                Some(env) => env,
                None => return false,
            },
        };
        if let Some(music) = cx.state.music.as_mut() {
            music.pause();
        }
        self.view.set_previews(Previews::new(cx.state.picture_fetch(), cx.tasks().clone()));
        let device = cx.device().clone();
        let now = (pressed_at * 1000.0) as i64;
        let mut p = PlaybackController::new(request, env, device.engine(), now);
        p.start();
        self.device = Some(device);
        self.playback = Some(p);
        true
    }

    /// Ends the playback (its session on the server, the TV's engine) and lets the screen sleep.
    fn end(&mut self) {
        if let Some(mut p) = self.playback.take() {
            p.close();
        }
        self.announced.end();
        self.keep_awake(false);
    }

    /// Keeps the TV's screen saver away, or lets it come, when that changes.
    fn keep_awake(&mut self, on: bool) {
        if on != self.awake
            && let Some(d) = &self.device
        {
            d.keep_awake(on);
            self.awake = on;
        }
    }

    /// The playback made again where it was, playing on or `paused`, the controls then showing as
    /// a pause shows them.
    fn back_again(&mut self, paused: bool) {
        if let Some(p) = self.playback.as_mut().filter(|_| paused) {
            p.pause();
        }
        self.view.reopened(paused);
    }

    /// The page as it is opened again after the system ended the app; none once the video ended or failed.
    fn left(&self, saved: &SavedPlayback) -> Option<Route> {
        let phase = &self.playback.as_ref()?.state().phase;
        if matches!(phase, Phase::Ended | Phase::Error { .. }) {
            return None;
        }
        let r = &saved.request;
        Some(Route::Player(PlayRequest {
            file_id: r.file_id,
            start_ms: r.start_ms.map(|ms| ms.max(0) as u64),
            audio_index: r.audio_index,
            subtitle_index: r.subtitle_index,
            queue: r.queue.as_ref().map(|q| match q {
                pley_player::Queue::Playlist(id) => PlayQueue::Playlist(*id),
                pley_player::Queue::Collection(id) => PlayQueue::Collection(*id),
                pley_player::Queue::Collections(ids) => PlayQueue::Collections(ids.clone()),
            }),
            file: self.request.file.clone(),
            paused: comes_back_paused(saved),
            ..PlayRequest::item(r.item_id)
        }))
    }

    fn leave(&mut self, cx: &mut AppCx) {
        self.end();
        cx.pop();
    }

    /// The playback couldn't be made: says why and leaves, rather than showing an empty page.
    fn cant_begin(&mut self, cx: &mut AppCx) {
        if self.request.file.is_some() {
            log::warn!("the player opened on a drive that isn't there");
            cx.toast_error(no_drive());
        } else {
            log::warn!("the player opened without a server");
            cx.toast_error(t!("player.errors.noServer"));
        }
        self.leave(cx);
    }
}

impl Drop for PlayerScreen {
    fn drop(&mut self) {
        self.end();
    }
}

impl Screen for PlayerScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        ui.set_clear(pley_base::Color::TRANSPARENT);
        if !self.started {
            self.started = true;
            let pressed = if self.request.pressed_at > 0.0 { self.request.pressed_at } else { cx.now };
            if !self.begin(player_request(&self.request), pressed, cx) {
                self.cant_begin(cx);
                return;
            }
            if self.request.paused {
                self.back_again(true);
            }
        }
        let Some(p) = self.playback.as_mut() else { return };
        let hours24 = cx.clock_24h();
        let out = {
            let env = FrameEnv { settings: cx.settings(), hours24, unix_now: clock::unix_now_f64() };
            self.view.frame(ui, p, &env)
        };
        let s = p.state();
        let awake = keeps_awake(&s.phase, p.wants_to_play());
        if matches!(s.phase, Phase::Error { .. } | Phase::Ended) {
            self.announced.end();
        } else if !s.title.is_empty() {
            // Previous leads at least to the start.
            let subtitle = s.subtitle.as_deref().unwrap_or_default();
            self.announced.video(cx.device(), &s.title, subtitle, !p.wants_to_play(), p.leads_on(), true);
            self.announced.at(Place { at_ms: p.live_position_ms(), of_ms: p.clock().duration_ms });
        }
        self.keep_awake(awake);
        if let Some(style) = out.style {
            cx.update_settings(|s| style.apply(s));
        }
        if out.leave {
            self.leave(cx);
        }
    }

    fn back(&mut self, _cx: &mut AppCx) -> bool {
        if let Some(p) = self.playback.as_mut()
            && self.view.back(p)
        {
            return true;
        }
        // Leaving: the session ends now rather than when the shell drops the page.
        self.end();
        false
    }

    fn event(&mut self, event: &AppEvent, cx: &mut AppCx) {
        match event {
            AppEvent::Server(e) => {
                if let Some(p) = self.playback.as_mut() {
                    p.server_event(e);
                }
            }
            // The TV hid the app (Home, another app, standby): the session ends and the engine
            // lets go, remembering the place (`player.tsx`'s `saveState` then `close`).
            AppEvent::Visible(false) => {
                if let Some(p) = self.playback.as_ref() {
                    let saved = p.save_state();
                    log::info!("the player lets go while hidden, at {:?} ms", saved.request.start_ms);
                    if let Some(left) = self.left(&saved) {
                        cx.state.keep_left_playing(&left);
                    }
                    self.saved = Some(saved);
                }
                self.end();
            }
            // Shown again: a new playback where it was. A drive's video starts again from the same file; the drive pulled out meanwhile,
            // the player says so and leaves, as it does when it opens.
            AppEvent::Visible(true) => {
                cx.state.forget_left_playing();
                // Told again, or for the first time: the video was never let go.
                let Some(saved) = self.saved.take() else { return };
                let paused = comes_back_paused(&saved);
                if !self.begin(saved.request, cx.now, cx) {
                    self.cant_begin(cx);
                    return;
                }
                self.back_again(paused);
            }
            _ => {}
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::Video
    }

    fn modal(&self) -> bool {
        self.view.modal()
    }
}
