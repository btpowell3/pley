//! The player screen's keys, focus and overlays against a stand-in playback, headless
//! (`TvPlayerScreen.kt`, `TvPlayerKeys.kt`, `TvSeeker.kt`; the TV app's `player.tsx`).

mod common;

use common::{Call, Fake, chapter};
use pley_base::product::with_product;
use pley_base::{Cmd, Icon, Key, Point, Product, Rect};
use pley_core::Settings;
use pley_core::model::{MediaStream, PlaybackMethod, StreamKind, SubtitleResult};
use pley_core::store::SubtitleSize;
use pley_player::Phase;
use pley_player::controller::{SubtitleSearch, UpNextCard};
use pley_player::details::{DetailRow, PlaybackDetails, SubtitleDelivery, reconnecting};
use pley_player_ui::{Btn, Out, Panel, Playback, PlayerView, Style, Target, keeps_awake};
use pley_ui::testing::{Frame, Harness, Step};

/// The view, the stand-in and the harness that runs their frames.
struct Player {
    h: Harness,
    view: PlayerView,
    p: Fake,
    settings: Settings,
    outs: Vec<Out>,
}

impl Player {
    fn new(p: Fake) -> Player {
        Player::with(p, Settings::default())
    }

    fn with(p: Fake, settings: Settings) -> Player {
        let mut player = Player { h: Harness::new(), view: PlayerView::new(), p, settings, outs: Vec::new() };
        player.idle();
        player
    }

    fn run(&mut self, steps: &[Step]) -> Vec<Frame> {
        let Player { h, view, p, settings, outs } = self;
        let env = pley_player_ui::FrameEnv { settings, hours24: true, unix_now: 1_700_000_000.0 };
        h.run(steps, &mut |ui| outs.push(view.frame(ui, p, &env)))
    }

    fn idle(&mut self) -> Frame {
        let Player { h, view, p, settings, outs } = self;
        let env = pley_player_ui::FrameEnv { settings, hours24: true, unix_now: 1_700_000_000.0 };
        h.idle(&mut |ui| outs.push(view.frame(ui, p, &env)))
    }

    fn press(&mut self, key: Key) {
        self.run(&[Step::Press(key)]);
    }

    fn wait(&mut self, secs: f64) {
        self.run(&[Step::Wait(secs)]);
    }

    /// What has focus, as the last frames settled it.
    fn focus(&mut self) -> Option<Target> {
        let Player { h, view, p, settings, outs } = self;
        let env = pley_player_ui::FrameEnv { settings, hours24: true, unix_now: 1_700_000_000.0 };
        let mut focus = None;
        h.idle(&mut |ui| {
            focus = view.focus(ui);
            outs.push(view.frame(ui, p, &env));
        });
        focus
    }

    /// Shows the controls on Play/Pause (Down, with them hidden) and moves along the row to `btn`.
    fn open_row_at(&mut self, btn: Btn) {
        self.press(Key::Down);
        for _ in 0..12 {
            if self.focus() == Some(Target::Button(btn)) {
                return;
            }
            self.press(Key::Right);
        }
        panic!("{btn:?} never took focus");
    }

    fn back(&mut self) -> bool {
        let closed = self.view.back(&mut self.p);
        self.idle();
        closed
    }

    fn left(&self) -> bool {
        self.outs.iter().any(|o| o.leave)
    }

    fn texts(&mut self) -> Vec<String> {
        self.idle().list.texts().map(str::to_string).collect()
    }

    /// Skip offered as `label`: on its own (its first 8 s, `skip_alone`), or only with the
    /// controls.
    fn offer_skip(&mut self, label: &str, alone: bool) {
        self.p.state.skip_label = Some(label.into());
        self.p.state.skip_alone = alone;
    }

    fn shows(&mut self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }
}

#[test]
fn opens_with_the_controls_hidden_and_ok_shows_them_then_pauses_and_plays() {
    let mut pl = Player::new(Fake::movie());
    assert!(!pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Video));
    // OK with the controls hidden shows them on the scrubber, as Up does; it never pauses there.
    pl.press(Key::Ok);
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    // OK on the scrubber pauses and plays.
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Pause]);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Pause, Call::Play]);
}

#[test]
fn up_and_down_bring_the_controls_and_back_hides_them() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Up);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    // Down from the scrubber goes to Play/Pause.
    pl.press(Key::Down);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::PlayPause)));
    assert!(pl.back());
    assert!(!pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Video));
    // Down with the controls hidden: Play/Pause, with subtitle tracks or without.
    pl.press(Key::Down);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::PlayPause)));
    let mut movie = Player::new(Fake::movie());
    movie.press(Key::Down);
    assert_eq!(movie.focus(), Some(Target::Button(Btn::PlayPause)));
    // Nothing of its own open: Back leaves the player.
    assert!(movie.back());
    assert!(!movie.back());
}

#[test]
fn the_controls_hide_five_seconds_after_the_last_key_unless_paused() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Up);
    pl.wait(4.9);
    assert!(pl.view.controls());
    pl.wait(0.2);
    assert!(!pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Video));
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Pause]);
    assert!(pl.view.controls());
    pl.wait(8.0);
    assert!(pl.view.controls(), "paused, the controls stay");
}

#[test]
fn ok_after_a_while_untouched_shows_the_controls_for_5_s() {
    let mut pl = Player::new(Fake::movie());
    pl.wait(10.0);
    pl.press(Key::Ok);
    assert!(pl.view.controls(), "the controls OK showed hid at once");
    pl.wait(4.9);
    assert!(pl.view.controls());
    pl.wait(0.2);
    assert!(!pl.view.controls());
}

#[test]
fn what_the_remote_does_shows_for_2_s_at_the_top_right_and_never_the_controls() {
    let mut pl = Player::new(Fake::movie());
    pl.p.remote("Paused");
    pl.idle();
    assert!(!pl.view.controls(), "the remote's pause showed the controls");
    assert_eq!(pl.view.toast_text(), Some("Paused"));
    assert_eq!(pl.focus(), Some(Target::Video));
    pl.wait(1.9);
    assert_eq!(pl.view.toast_text(), Some("Paused"));
    pl.wait(0.2);
    pl.idle();
    assert_eq!(pl.view.toast_text(), None);
    pl.p.remote("Jumped to 12:34");
    pl.wait(5.0);
    assert!(!pl.view.controls(), "the remote's seek showed the controls");
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
    // A key here shows them as it does, and from then on the pause keeps them.
    pl.press(Key::Ok);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.wait(8.0);
    assert!(pl.view.controls(), "paused, the controls stay once a key showed them");
}

#[test]
fn controls_up_as_the_remote_pauses_hide_as_they_would_while_it_plays() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Up);
    pl.wait(1.0);
    pl.p.remote("Paused");
    pl.idle();
    assert!(pl.view.controls(), "the remote's pause hid the controls");
    assert_eq!(pl.view.toast_text(), Some("Paused"));
    // 5 s after the last key, as while it plays.
    pl.wait(3.8);
    assert!(pl.view.controls());
    pl.wait(0.3);
    assert!(!pl.view.controls(), "the remote's pause kept the controls");
    assert_eq!(pl.focus(), Some(Target::Video));

    // Playing again, by the remote, the remote's pause is over: a pause here keeps them again.
    pl.p.play();
    pl.p.remote("Playing");
    pl.idle();
    assert_eq!(pl.view.toast_text(), Some("Playing"));
    pl.press(Key::PlayPause);
    assert!(pl.view.controls());
    pl.wait(8.0);
    assert!(pl.view.controls(), "the pause here didn't keep the controls");
}

#[test]
fn left_and_right_seek_400_ms_after_the_last_is_let_go_and_ok_plays_on() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Right);
    // With the controls hidden, Left and Right show them on the scrubber, and its preview.
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Right);
    assert!(pl.texts().contains(&"1:20".to_string()), "the scrubber's time isn't the target's");
    pl.wait(0.3);
    assert!(pl.p.calls.is_empty(), "the presses didn't add up into one seek");
    pl.wait(0.2);
    assert_eq!(pl.p.calls, [Call::Seek(80_000)]);
    // Made, the seek leaves the controls on the scrubber; within 2 s of it, OK there confirms it:
    // no pause.
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Seek(80_000)]);
    // The next OK pauses.
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Seek(80_000), Call::Pause]);
}

#[test]
fn the_play_pause_key_leaves_a_coming_seek_on_its_way() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Right);
    // The key pauses; only OK makes the seek at once.
    pl.press(Key::PlayPause);
    assert_eq!(pl.p.calls, [Call::Pause]);
    // The seek lands by itself 400 ms after the arrow was let go: the Play/Pause press doesn't
    // put it off.
    pl.wait(0.4);
    assert_eq!(pl.p.calls, [Call::Pause, Call::Seek(70_000)]);
}

#[test]
fn ok_while_a_seek_is_coming_makes_it_at_once() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Left);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Seek(50_000)]);
    pl.wait(6.0);
    assert_eq!(pl.p.calls, [Call::Seek(50_000)], "the seek isn't made twice");
}

#[test]
fn back_lets_a_coming_seek_go_and_it_plays_on_where_it_was() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Right);
    pl.press(Key::Right);
    assert!(pl.back());
    assert!(pl.view.controls(), "the first Back only lets the seek go");
    pl.wait(6.0);
    assert!(pl.p.calls.is_empty(), "the seek was made: {:?}", pl.p.calls);
    // With the controls showing and nothing coming, Back hides them.
    pl.press(Key::Up);
    assert!(pl.back());
    assert!(!pl.view.controls());
}

#[test]
fn held_left_scrubs_with_the_controls_and_seeks_on_release() {
    let mut pl = Player::new(Fake::movie());
    pl.run(&[Step::Down(Key::Left), Step::Wait(0.1), Step::Repeat(Key::Left)]);
    assert!(pl.view.controls(), "a held key shows the controls");
    for _ in 0..10 {
        pl.run(&[Step::Wait(0.1), Step::Repeat(Key::Left)]);
    }
    assert!(pl.p.calls.is_empty(), "nothing seeks while the key is held");
    pl.run(&[Step::Up(Key::Left)]);
    // Let go, it seeks where it got to by the next frame.
    pl.wait(0.1);
    let Some(Call::Seek(to)) = pl.p.calls.first().cloned() else { panic!("{:?}", pl.p.calls) };
    assert!(to < 50_000, "{to}");
    // The controls hide as usual then.
    pl.wait(5.5);
    assert!(!pl.view.controls());
}

#[test]
fn on_xbox_left_and_right_wait_for_ok_with_the_preview_and_the_controls() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::movie());
        pl.press(Key::Right);
        assert!(pl.view.controls());
        assert_eq!(pl.focus(), Some(Target::Scrubber));
        pl.wait(3.0);
        pl.press(Key::Right);
        // As long as it waits, the time it goes to stays over the scrubber.
        for _ in 0..4 {
            pl.wait(1.2);
            assert!(pl.p.calls.is_empty(), "it went without OK: {:?}", pl.p.calls);
            assert!(pl.view.controls(), "the controls hid under a waiting seek");
            assert!(pl.shows("1:20"), "the preview went before the seek did");
        }
        // 5 s after the last key it goes by itself, and the controls with it.
        pl.wait(0.4);
        assert_eq!(pl.p.calls, [Call::Seek(80_000)]);
        pl.wait(0.2);
        assert!(!pl.view.controls(), "the controls stayed after the seek");
    });
}

#[test]
fn on_xbox_ok_makes_a_waiting_seek_and_the_next_pauses() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::movie());
        pl.press(Key::Left);
        pl.wait(2.0);
        pl.press(Key::Ok);
        assert_eq!(pl.p.calls, [Call::Seek(50_000)]);
        pl.wait(4.0);
        pl.press(Key::Ok);
        assert_eq!(pl.p.calls, [Call::Seek(50_000), Call::Pause], "the seek was made twice, or OK didn't pause");

        // One made while paused plays on from there.
        let mut paused = Player::new(Fake::movie());
        paused.press(Key::PlayPause);
        paused.press(Key::Right);
        paused.wait(1.0);
        paused.press(Key::Ok);
        assert_eq!(paused.p.calls, [Call::Pause, Call::Seek(70_000), Call::Play]);
    });
}

#[test]
fn on_xbox_a_scrub_let_go_waits_for_ok_where_it_got_to() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::movie());
        let hold = |pl: &mut Player| {
            pl.run(&[Step::Down(Key::Right)]);
            for _ in 0..15 {
                pl.run(&[Step::Wait(0.1), Step::Repeat(Key::Right)]);
            }
            pl.run(&[Step::Up(Key::Right)]);
        };
        hold(&mut pl);
        pl.wait(4.8);
        assert!(pl.p.calls.is_empty(), "it seeked on release: {:?}", pl.p.calls);
        assert!(pl.view.controls());
        pl.wait(0.4);
        let Some(Call::Seek(to)) = pl.p.calls.first().cloned() else { panic!("{:?}", pl.p.calls) };
        assert!(to > 90_000, "{to}");
        // OK takes one sooner.
        pl.p.calls.clear();
        hold(&mut pl);
        pl.press(Key::Ok);
        assert!(matches!(pl.p.calls[..], [Call::Seek(on)] if on > to), "{:?}", pl.p.calls);
    });
}

#[test]
fn on_xbox_back_lets_a_waiting_seek_go_and_the_controls_stay_as_after_any_key() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::movie());
        pl.press(Key::Right);
        pl.wait(4.5);
        assert!(pl.back());
        assert!(pl.view.controls(), "the first Back only lets the seek go");
        assert!(!pl.shows("1:10"), "the preview stayed");
        pl.wait(4.0);
        assert!(pl.view.controls(), "the controls went soon after Back");
        pl.wait(1.5);
        assert!(!pl.view.controls());
        assert!(pl.p.calls.is_empty(), "the seek was made: {:?}", pl.p.calls);
    });
}

#[test]
fn on_xbox_up_opens_the_chapters_where_a_waiting_seek_was_going() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::episode());
        // From 3:50 to 4:10, past the start of Part 1 at 4:00.
        pl.p.clock.position_ms = 230_000;
        pl.press(Key::Right);
        pl.press(Key::Right);
        pl.wait(3.0);
        pl.press(Key::Up);
        assert_eq!(pl.focus(), Some(Target::Chapters));
        pl.press(Key::Ok);
        assert_eq!(pl.p.calls, [Call::Seek(240_000)], "the cards didn't open on the chapter it was going to");
    });
}

#[test]
fn on_xbox_play_pause_leaves_a_waiting_seek_on_its_way() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::movie());
        pl.press(Key::Right);
        pl.press(Key::PlayPause);
        assert_eq!(pl.p.calls, [Call::Pause]);
        // The button does as the key.
        pl.press(Key::Down);
        assert_eq!(pl.focus(), Some(Target::Button(Btn::PlayPause)));
        pl.press(Key::Ok);
        assert_eq!(pl.p.calls, [Call::Pause, Call::Play]);
        pl.wait(5.0);
        assert_eq!(pl.p.calls, [Call::Pause, Call::Play, Call::Seek(70_000)]);
        // Right after a seek it pauses, too.
        pl.wait(0.3);
        pl.press(Key::Down);
        assert_eq!(pl.focus(), Some(Target::Button(Btn::PlayPause)));
        pl.press(Key::Ok);
        assert_eq!(pl.p.calls.last(), Some(&Call::Pause));
    });
}

#[test]
fn on_xbox_the_jumps_of_30_s_and_the_bumpers_dont_wait() {
    with_product(Product::Xbox, || {
        let mut pl = Player::new(Fake::episode());
        pl.press(Key::Right);
        pl.press(Key::FastForward);
        pl.wait(0.5);
        assert_eq!(pl.p.calls, [Call::Seek(100_000)], "the jump waited for OK");
        // Previous takes the waiting seek's place, from where that was going.
        pl.p.clock.position_ms = 230_000;
        pl.press(Key::Right);
        pl.press(Key::Right);
        pl.press(Key::Previous);
        assert_eq!(pl.p.calls.last(), Some(&Call::Seek(240_000)));
        pl.wait(6.0);
        assert_eq!(pl.p.calls.len(), 2, "the waiting seek went too: {:?}", pl.p.calls);
    });
}

#[test]
fn media_keys_seek_skip_chapters_and_leave() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::FastForward);
    pl.wait(0.5);
    assert_eq!(pl.p.calls, [Call::Seek(90_000)]);
    // Previous, more than 3 s into a chapter, restarts it.
    pl.p.clock.position_ms = 300_000;
    pl.press(Key::Previous);
    assert_eq!(pl.p.calls.last(), Some(&Call::Seek(240_000)));
    // Next on an episode plays the next one.
    pl.press(Key::Next);
    assert_eq!(pl.p.calls.last(), Some(&Call::PlayNext));
    // A movie goes to the next chapter instead.
    let mut movie = Player::new(Fake::movie());
    movie.p.state.chapters = vec![chapter(0, 100_000, None), chapter(100_000, 1_200_000, None)];
    movie.press(Key::Next);
    assert_eq!(movie.p.calls, [Call::Seek(100_000)]);
    movie.press(Key::Stop);
    assert!(movie.left());
}

#[test]
fn the_subtitles_key_turns_them_off_and_back_on() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Subtitles);
    assert_eq!(pl.p.calls, [Call::Subtitle(None)]);
    assert_eq!(pl.view.toast_text(), Some("Subtitles off"));
    pl.press(Key::Subtitles);
    assert_eq!(pl.p.calls.last(), Some(&Call::Subtitle(Some(3))));
    assert_eq!(pl.view.toast_text(), Some("Subtitles: English (SRT)"));
    // The toast goes after 2 s.
    pl.wait(2.1);
    pl.idle();
    assert_eq!(pl.view.toast_text(), None);
}

#[test]
fn the_audio_key_opens_audio_and_back_returns_to_its_button() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Audio);
    assert_eq!(pl.view.panel(), Some(Panel::Audio));
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Panel));
    assert!(pl.view.modal());
    assert!(pl.back());
    assert_eq!(pl.view.panel(), None);
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Audio)));
    // With one track, it opens nothing.
    let mut movie = Player::new(Fake::movie());
    movie.p.state.audio = vec![common::track(Some(1), "English", true)];
    movie.press(Key::Audio);
    assert_eq!(movie.view.panel(), None);
}

#[test]
fn choosing_a_subtitle_track_closes_the_panel_and_the_look_keeps_it_open() {
    let mut pl = Player::new(Fake::episode());
    pl.open_row_at(Btn::Subtitles);
    pl.press(Key::Ok);
    pl.wait(0.3);
    assert_eq!(pl.view.panel(), Some(Panel::Subtitles));
    // Focus starts on English, the track playing; French is the next row.
    pl.press(Key::Down);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Subtitle(Some(4))]);
    assert_eq!(pl.view.panel(), None);
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Subtitles)));

    // The look's choices keep the panel open and go to the settings. Focus starts on French now;
    // then Find subtitles…, past the size heading, Small, Normal and Large.
    pl.press(Key::Ok);
    pl.wait(0.3);
    for _ in 0..4 {
        pl.press(Key::Down);
    }
    pl.press(Key::Ok);
    assert_eq!(pl.outs.iter().rev().find_map(|o| o.style), Some(Style::Size(SubtitleSize::Large)));
    assert_eq!(pl.view.panel(), Some(Panel::Subtitles));
}

#[test]
fn skip_takes_focus_while_the_controls_are_hidden_and_ok_skips() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.2);
    assert_eq!(pl.focus(), Some(Target::Skip));
    assert!(pl.texts().contains(&"Skip Intro".to_string()));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Skip], "OK skips rather than pausing");
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Video));
}

#[test]
fn skip_hides_after_its_8_s_alone_and_focus_goes_back_to_the_video() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.2);
    assert_eq!(pl.focus(), Some(Target::Skip));
    // Its 8 s are over (the playback says so): it fades out, and the keys are the video's again.
    pl.p.state.skip_alone = false;
    pl.wait(0.3);
    assert!(!pl.shows("Skip Intro"));
    assert_eq!(pl.focus(), Some(Target::Video));
    assert!(!pl.view.controls(), "nothing else changes by itself");
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
    // OK now shows the controls on the scrubber, not on Skip, which comes with them.
    pl.press(Key::Ok);
    assert!(pl.p.calls.is_empty(), "OK doesn't skip: {:?}", pl.p.calls);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(pl.shows("Skip Intro"));
    // Up from the scrubber reaches it, and OK there skips.
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Skip));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Skip]);
}

#[test]
fn after_its_8_s_skip_hides_with_the_controls_and_focus_goes_to_the_video() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Credits", false);
    pl.wait(0.2);
    assert!(!pl.shows("Skip Credits"), "past its 8 s, not on its own");
    assert_eq!(pl.focus(), Some(Target::Video));
    // Info opens the controls on the scrubber, Skip with them.
    pl.press(Key::Info);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(pl.shows("Skip Credits"));
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Skip));
    // Back hides both, and focus goes to the video rather than staying on Skip.
    assert!(pl.back());
    pl.wait(0.3);
    assert!(!pl.view.controls());
    assert!(!pl.shows("Skip Credits"));
    assert_eq!(pl.focus(), Some(Target::Video));
    // The controls hiding by themselves take it too.
    pl.press(Key::Up);
    assert!(pl.shows("Skip Credits"));
    pl.wait(5.5);
    assert!(!pl.view.controls());
    assert!(!pl.shows("Skip Credits"));
    assert_eq!(pl.focus(), Some(Target::Video));
}

#[test]
fn within_its_8_s_skip_keeps_focus_as_the_controls_hide() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.2);
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(pl.back());
    pl.wait(0.2);
    assert_eq!(pl.focus(), Some(Target::Skip));
    // A fresh 8 s (the next marker) brings it on its own again, focused.
    pl.p.state.skip_alone = false;
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Video));
    pl.offer_skip("Skip Credits", true);
    pl.wait(0.3);
    assert!(pl.shows("Skip Credits"));
    assert_eq!(pl.focus(), Some(Target::Skip));
}

#[test]
fn skip_and_a_click_on_the_bar_drop_a_seek_still_waiting_for_ok() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.2);
    pl.press(Key::FastForward);
    pl.press(Key::Ok);
    pl.wait(6.0);
    assert_eq!(pl.p.calls, [Call::Skip], "the waiting seek undid the skip");

    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Right);
    pl.run(&[Step::Point(Point::new(480.0, 425.0)), Step::Click]);
    pl.wait(6.0);
    let seeks = pl.p.calls.iter().filter(|c| matches!(c, Call::Seek(_))).count();
    assert_eq!(seeks, 1, "the waiting seek undid the click: {:?}", pl.p.calls);
}

#[test]
fn up_from_the_scrubber_goes_to_skip() {
    let mut pl = Player::new(Fake::episode());
    pl.offer_skip("Skip Credits", true);
    pl.wait(0.2);
    pl.press(Key::Up);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Skip));
    pl.press(Key::Down);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
}

#[test]
fn up_next_takes_the_screen_and_play_now_has_focus() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Up);
    pl.p.state.up_next = Some(Fake::card(7));
    pl.wait(0.3);
    assert!(!pl.view.controls(), "the controls make way");
    assert_eq!(pl.focus(), Some(Target::PlayNow));
    let texts = pl.texts();
    assert!(texts.contains(&"Up next · S1 · E3".to_string()), "{texts:?}");
    assert!(texts.contains(&"Cancel".to_string()));
    // Up and Down go nowhere; Right goes to Cancel.
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::PlayNow));
    pl.press(Key::Right);
    assert_eq!(pl.focus(), Some(Target::Cancel));
    pl.press(Key::Left);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::PlayNext]);

    // Back cancels it.
    pl.p.state.up_next = Some(Fake::card(5));
    pl.wait(0.3);
    assert!(pl.back());
    assert_eq!(pl.p.calls.last(), Some(&Call::CancelUpNext));
}

#[test]
fn an_error_offers_try_again_and_back_leaves() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::Up);
    pl.p.state.phase =
        Phase::Error { message: "The server couldn't read this file.".into(), can_retry: true, title: None };
    pl.wait(0.3);
    assert!(!pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Error));
    let texts = pl.texts();
    assert!(texts.contains(&"Can't play this item".to_string()), "{texts:?}");
    assert!(texts.contains(&"Try again".to_string()));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Retry]);
    pl.p.state.phase = Phase::Error { message: "Gone.".into(), can_retry: false, title: None };
    pl.idle();
    assert!(!pl.back(), "Back leaves");
}

#[test]
fn an_error_lets_only_stop_of_the_media_keys_act() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.phase =
        Phase::Error { message: "The server couldn't read this file.".into(), can_retry: true, title: None };
    pl.idle();
    for key in [
        Key::PlayPause,
        Key::Play,
        Key::Pause,
        Key::FastForward,
        Key::Rewind,
        Key::Next,
        Key::Previous,
        Key::Subtitles,
        Key::Audio,
    ] {
        pl.press(key);
    }
    pl.wait(0.5);
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
    assert_eq!(pl.view.toast_text(), None);
    assert_eq!(pl.focus(), Some(Target::Error));
    assert!(!pl.left());
    pl.press(Key::Stop);
    assert!(pl.left(), "Stop didn't leave");
}

#[test]
fn the_end_and_a_stop_by_the_server_leave() {
    let mut pl = Player::new(Fake::movie());
    pl.p.state.phase = Phase::Ended;
    pl.idle();
    assert!(pl.left());

    let mut stopped = Player::new(Fake::movie());
    stopped.p.state.stopped_by_server = true;
    stopped.p.state.phase =
        Phase::Error { message: "An administrator stopped this.".into(), can_retry: false, title: None };
    stopped.idle();
    assert!(stopped.texts().contains(&"Playback stopped".to_string()));
    stopped.wait(19.0);
    assert!(!stopped.left());
    stopped.wait(1.5);
    assert!(stopped.left(), "it leaves 20 s after the stop");
}

#[test]
fn the_pointer_brings_the_controls_and_a_click_on_the_bar_seeks_there() {
    let mut pl = Player::new(Fake::movie());
    pl.run(&[Step::Point(Point::new(480.0, 300.0))]);
    assert!(pl.view.controls());
    pl.run(&[Step::Point(Point::new(480.0, 425.0)), Step::Click]);
    let to = (1_200_000.0 * (480.0 - 48.0) / 864.0) as i64;
    let seeks: Vec<_> = pl.p.calls.iter().filter_map(|c| if let Call::Seek(t) = c { Some(*t) } else { None }).collect();
    assert_eq!(seeks.len(), 1, "{:?}", pl.p.calls);
    assert!((seeks[0] - to).abs() <= 1, "{} {to}", seeks[0]);
}

#[test]
fn the_details_are_asked_for_while_info_or_the_readout_shows() {
    let mut pl = Player::new(Fake::movie());
    pl.settings.playback_details = true;
    pl.idle();
    assert!(pl.p.asked(&Call::Details(true)));
    let texts = pl.texts();
    assert!(!texts.iter().any(|t| t == "Playback details"), "the compact readout has no title");
    // The controls hide the readout: the details are let go.
    pl.press(Key::Up);
    assert_eq!(pl.p.calls.last(), Some(&Call::Details(false)));
}

#[test]
fn the_top_bar_says_what_plays() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Pause]);
    pl.wait(0.3);
    let texts = pl.texts();
    for want in ["Fixture Show", "S1 · E2 · The Second", "Direct play", "1:00", "−19:00"] {
        assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
    }
}

#[test]
fn coming_back_after_the_tv_hid_the_app_starts_clean_with_the_controls() {
    let mut pl = Player::new(Fake::episode());
    pl.wait(4.5);
    pl.press(Key::Audio);
    assert!(pl.view.panel().is_some());
    pl.view.reopened(true);
    pl.wait(0.3);
    assert_eq!(pl.view.panel(), None);
    // It comes back paused: the controls show on the scrubber, as a pause shows them.
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    // The title banner shown as the item began doesn't come again.
    pl.p.state.phase = pley_player::Phase::Paused;
    assert!(pl.back());
    pl.wait(0.5);
    assert!(!pl.texts().iter().any(|t| t == "Fixture Show"), "the banner came again");
    // One that plays on shows the picture alone.
    pl.p.state.phase = pley_player::Phase::Playing;
    pl.view.reopened(false);
    pl.wait(0.3);
    assert!(!pl.view.controls());
}

#[test]
fn the_request_keeps_what_the_page_asked_for() {
    let r = pley_shell::PlayRequest {
        item_id: 7,
        file_id: Some(70),
        start_ms: Some(12_000),
        from_start: false,
        audio_index: Some(2),
        subtitle_index: Some(-1),
        queue: Some(pley_shell::PlayQueue::Playlist(3)),
        file: None,
        paused: false,
        pressed_at: 1.5,
    };
    let p = pley_player_ui::player_request(&r);
    assert_eq!((p.item_id, p.file_id, p.start_ms), (7, Some(70), Some(12_000)));
    assert_eq!((p.audio_index, p.subtitle_index), (Some(2), Some(-1)));
    assert_eq!(p.queue, Some(pley_player::Queue::Playlist(3)));
}

#[test]
fn find_subtitles_searches_adds_and_back_returns_to_subtitles() {
    let mut pl = Player::new(Fake::episode());
    let found =
        SubtitleResult { id: "a".into(), name: "Release.One".into(), downloads: 3, ..SubtitleResult::default() };
    pl.p.finds = Some(vec![found]);
    pl.open_row_at(Btn::Subtitles);
    pl.press(Key::Ok);
    pl.wait(0.3);
    // From English, the track playing: French, then Find subtitles….
    pl.press(Key::Down);
    pl.press(Key::Down);
    pl.press(Key::Ok);
    assert_eq!(pl.view.panel(), Some(Panel::Find));
    assert!(pl.p.asked(&Call::Find));
    pl.wait(0.3);
    assert!(pl.texts().contains(&"Release.One".to_string()));
    // Back goes to Subtitles, on Find subtitles… again.
    assert!(pl.back());
    assert_eq!(pl.view.panel(), Some(Panel::Subtitles));
    pl.wait(0.3);
    pl.press(Key::Ok);
    assert_eq!(pl.view.panel(), Some(Panel::Find));
    pl.wait(0.3);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls.last(), Some(&Call::Add("a".into())));
    assert_eq!(pl.view.panel(), Some(Panel::Find), "the search stays while it adds");
    // Added: the panel closes, sliding out as it was (never "Searching…"), and focus goes back
    // to Subtitles.
    pl.p.state.search = SubtitleSearch::Idle;
    let frames = pl.run(&[Step::Wait(0.3)]);
    assert!(frames.iter().any(|f| f.list.texts().any(|t| t == "Release.One")), "it slides out");
    assert!(frames.iter().all(|f| !f.list.texts().any(|t| t == "Searching…")));
    assert_eq!(pl.view.panel(), None);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Subtitles)));
}

#[test]
fn while_it_prepares_left_right_and_ok_wait_but_media_keys_act() {
    let mut pl = Player::new(Fake::movie());
    pl.p.state.phase = Phase::Preparing;
    pl.idle();
    pl.press(Key::Right);
    pl.press(Key::Ok);
    pl.wait(0.5);
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
    pl.press(Key::PlayPause);
    assert_eq!(pl.p.calls, [Call::Pause]);
}

#[test]
fn fast_forward_and_rewind_step_thirty_seconds_with_the_badge() {
    let mut pl = Player::new(Fake::movie());
    pl.press(Key::FastForward);
    assert!(pl.texts().contains(&"+30 s".to_string()));
    pl.press(Key::Rewind);
    pl.press(Key::Rewind);
    assert!(pl.texts().contains(&"−30 s".to_string()));
    pl.wait(0.5);
    assert_eq!(pl.p.calls, [Call::Seek(30_000)]);
}

#[test]
fn info_and_menu_bring_the_controls_on_skip_when_it_shows() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Info);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(pl.back());
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.2);
    assert_eq!(pl.focus(), Some(Target::Skip));
    pl.press(Key::Menu);
    assert!(pl.view.controls());
    assert_eq!(pl.focus(), Some(Target::Skip));
}

/// Where the first text drawn as `text` is.
fn text_at(frame: &Frame, text: &str) -> Option<Point> {
    frame.list.cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if &*layout.text == text => Some(*origin),
        _ => None,
    })
}

#[test]
fn info_scrolls_with_up_and_down_and_back_returns_to_its_button() {
    let mut pl = Player::new(Fake::movie());
    let rows = (1..=24).map(|n| DetailRow { label: format!("Row {n}"), value: "A value".into() }).collect();
    pl.p.state.details = Some(PlaybackDetails {
        method: "Transcoding".into(),
        why: None,
        pipeline: None,
        rows,
        playback_method: PlaybackMethod::Transcode,
        file: None,
        video: None,
        audio: None,
        subtitle: None,
        subtitle_delivery: None,
        transcode: None,
    });
    pl.open_row_at(Btn::Info);
    pl.press(Key::Ok);
    assert_eq!(pl.view.panel(), Some(Panel::Info));
    pl.wait(0.4);
    assert!(pl.p.asked(&Call::Details(true)));
    let top = text_at(&pl.idle(), "How it plays").expect("the first section");
    pl.press(Key::Down);
    pl.wait(0.4);
    let moved = text_at(&pl.idle(), "How it plays").expect("the first section");
    assert!((top.y - moved.y - 96.0).abs() < 0.01, "{top:?} {moved:?}");
    pl.press(Key::Up);
    pl.press(Key::Up);
    pl.wait(0.4);
    assert_eq!(text_at(&pl.idle(), "How it plays"), Some(top), "never above the top");
    assert!(pl.back());
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Info)));
    assert_eq!(pl.p.calls.last(), Some(&Call::Details(false)));
}

#[test]
fn sync_steps_a_tenth_of_a_second_and_ok_puts_it_back() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.subtitle_sync = true;
    pl.open_row_at(Btn::Subtitles);
    pl.press(Key::Ok);
    pl.wait(0.3);
    // From English: Off, then Sync.
    pl.press(Key::Up);
    pl.press(Key::Up);
    pl.press(Key::Right);
    assert_eq!(pl.p.calls.last(), Some(&Call::Offset(100)));
    pl.press(Key::Right);
    pl.press(Key::Left);
    assert_eq!(pl.p.calls.last(), Some(&Call::Offset(100)));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls.last(), Some(&Call::Offset(0)));
    assert_eq!(pl.view.panel(), Some(Panel::Subtitles), "Sync keeps the panel open");
}

#[test]
fn audio_delay_steps_50_ms_and_ok_puts_it_back() {
    let mut f = Fake::episode();
    f.state.audio.truncate(1);
    let mut pl = Player::new(f);
    // One track and a sound the TV can't move: the audio key has nothing to open.
    pl.press(Key::Audio);
    assert_eq!(pl.view.panel(), None);
    pl.p.state.audio_delay_ms = Some(0);
    pl.press(Key::Audio);
    pl.wait(0.3);
    assert_eq!(pl.view.panel(), Some(Panel::Audio));
    assert!(text_at(&pl.idle(), "Audio delay").is_some());
    // From the track playing up to the delay.
    pl.press(Key::Up);
    pl.press(Key::Right);
    pl.press(Key::Right);
    assert_eq!(pl.p.calls.last(), Some(&Call::Delay(100)));
    assert!(text_at(&pl.idle(), "+0.1 s").is_some());
    pl.press(Key::Left);
    assert_eq!(pl.p.calls.last(), Some(&Call::Delay(50)));
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls.last(), Some(&Call::Delay(0)));
    assert_eq!(pl.view.panel(), Some(Panel::Audio), "the delay keeps the panel open");
}

#[test]
fn notices_and_quality_notes_become_toasts() {
    let mut pl = Player::new(Fake::movie());
    pl.p.state.notice = Some("Subtitles added".into());
    pl.p.state.notice_id = 1;
    pl.idle();
    assert_eq!(pl.view.toast_text(), Some("Subtitles added"));
    assert_eq!(pl.p.state.notice, None, "a notice is said once");
    pl.p.state.note = Some("The original didn't play smoothly on this device.".into());
    pl.p.state.can_play_original = true;
    pl.idle();
    assert_eq!(
        pl.view.toast_text(),
        Some("The original didn't play smoothly on this device. Play original is in Quality.")
    );
}

/// Playback details with `rows` and nothing else known.
fn details(rows: Vec<DetailRow>) -> PlaybackDetails {
    PlaybackDetails {
        method: "Transcoding".into(),
        why: None,
        pipeline: None,
        rows,
        playback_method: PlaybackMethod::Transcode,
        file: None,
        video: None,
        audio: None,
        subtitle: None,
        subtitle_delivery: None,
        transcode: None,
    }
}

#[test]
fn the_screen_saver_is_kept_away_only_while_it_plays() {
    assert!(keeps_awake(&Phase::Playing, true));
    assert!(keeps_awake(&Phase::Buffering, true));
    assert!(keeps_awake(&Phase::Preparing, true));
    assert!(!keeps_awake(&Phase::Paused, false));
    assert!(!keeps_awake(&Phase::Buffering, false), "paused while it buffers");
    assert!(!keeps_awake(&Phase::Ended, true));
    assert!(!keeps_awake(&Phase::Error { message: "Gone.".into(), can_retry: true, title: None }, true));
}

/// Play now on Up Next's card: its rectangle, and how far across it the countdown's sweep reaches
/// (0 to 1), which is drawn as the button's own shape cut at that width.
fn play_now(pl: &mut Player) -> (Rect, Option<f32>) {
    let f = pl.idle();
    let cmds = &f.list.cmds;
    let icon = cmds.iter().position(|c| matches!(c, Cmd::Icon { icon: Icon::Play, rect, .. } if rect.w == 22.0));
    let icon = icon.expect("Play now shows");
    let fill = |c: &Cmd| match c {
        Cmd::Fill { rect, .. } if rect.h == 48.0 => Some(*rect),
        _ => None,
    };
    let button = cmds[..icon].iter().rev().find_map(fill).expect("Play now's fill");
    let sweep = cmds[..icon].windows(2).find_map(|pair| match pair {
        [Cmd::PushClip { rect: cut }, Cmd::Fill { rect, .. }] if *rect == button => {
            assert_eq!((cut.x, cut.y, cut.h), (button.x, button.y, button.h), "it starts at the button's left edge");
            Some(cut.w / button.w)
        }
        _ => None,
    });
    (button, sweep)
}

/// See [`play_now`].
fn sweep(pl: &mut Player) -> Option<f32> {
    play_now(pl).1
}

/// Where Cancel's label is drawn, which moves if Play now beside it changes width.
fn cancel_x(pl: &mut Player) -> f32 {
    let f = pl.idle();
    let x = f.list.cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if &*layout.text == "Cancel" => Some(origin.x),
        _ => None,
    });
    x.expect("Cancel shows")
}

#[test]
fn play_now_holds_the_countdown_s_seconds_and_keeps_its_width() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(10));
    pl.wait(0.3);
    let texts = pl.texts();
    assert!(texts.contains(&"Play now (10)".to_string()), "{texts:?}");
    assert!(!texts.contains(&"Play now".to_string()), "{texts:?}");
    let (first, cancel) = (play_now(&mut pl).0, cancel_x(&mut pl));

    pl.p.state.up_next = Some(Fake::card(9));
    pl.wait(0.3);
    let texts = pl.texts();
    assert!(texts.contains(&"Play now (9)".to_string()), "{texts:?}");
    assert!(!texts.contains(&"Play now (10)".to_string()), "{texts:?}");
    assert_eq!(play_now(&mut pl).0, first, "the button keeps the width of the countdown's first second");
    assert_eq!(cancel_x(&mut pl), cancel, "Cancel stays where it is");
}

#[test]
fn play_now_without_a_countdown_says_play_now_alone() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(UpNextCard { seconds_left: None, ..Fake::card(7) });
    pl.wait(0.3);
    let texts = pl.texts();
    assert!(texts.contains(&"Play now".to_string()), "{texts:?}");
    assert_eq!(sweep(&mut pl), None, "nothing counts down");
}

#[test]
fn up_next_with_reduce_motion_says_next_in_and_its_sweep_steps() {
    let mut pl = Player::new(Fake::episode());
    pl.h.state.set_reduced_motion(true);
    pl.p.state.up_next = Some(Fake::card(7));
    pl.idle();
    let texts = pl.texts();
    assert!(texts.contains(&"Next in 7".to_string()), "{texts:?}");
    assert!(!texts.iter().any(|t| t.starts_with("Play now")), "{texts:?}");
    let at = |pl: &mut Player| sweep(pl).expect("the sweep shows");
    assert!((at(&mut pl) - 0.3).abs() < 1e-4, "three seconds of ten have gone");
    pl.wait(0.6);
    assert!((at(&mut pl) - 0.3).abs() < 1e-4, "it stays there through the second");
    pl.p.state.up_next = Some(Fake::card(6));
    assert!((at(&mut pl) - 0.4).abs() < 1e-4, "and steps with the next");
    assert!(pl.texts().contains(&"Next in 6".to_string()));
}

#[test]
fn up_next_shows_no_still() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(7));
    pl.wait(0.3);
    let f = pl.idle();
    assert!(!f.list.cmds.iter().any(|c| matches!(c, Cmd::Quad { rect, .. } if rect.w == 300.0)));
}

#[test]
fn play_now_s_sweep_glides_through_each_second_then_rests() {
    let at = |pl: &mut Player| sweep(pl).expect("the sweep shows");
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(7));
    pl.idle();
    pl.wait(0.3);
    let early = at(&mut pl);
    pl.wait(0.4);
    let later = at(&mut pl);
    assert!(0.3 < early && early < later && later < 0.4, "it moves within the second: {early} then {later}");
    pl.wait(1.0);
    let rested = at(&mut pl);
    assert!((rested - 0.4).abs() < 1e-4, "where the countdown stands at the second's end: {rested}");
    pl.wait(0.5);
    assert_eq!(at(&mut pl), rested, "there it waits for the next");
    // The next second carries on from there.
    pl.p.state.up_next = Some(Fake::card(6));
    pl.idle();
    pl.wait(0.5);
    let next = at(&mut pl);
    assert!(0.4 < next && next < 0.5, "{next}");
}

#[test]
fn play_now_s_sweep_glides_on_while_a_direction_key_is_held() {
    let at = |pl: &mut Player| sweep(pl).expect("the sweep shows");
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(7));
    pl.run(&[Step::Down(Key::Left), Step::Wait(0.1)]);
    for _ in 0..3 {
        pl.run(&[Step::Repeat(Key::Left), Step::Wait(0.1)]);
    }
    let early = at(&mut pl);
    for _ in 0..3 {
        pl.run(&[Step::Repeat(Key::Left), Step::Wait(0.1)]);
    }
    let later = at(&mut pl);
    pl.run(&[Step::Up(Key::Left)]);
    assert!(
        early < later && later < 0.4,
        "held, it still moves within the second rather than jumping to its end: {early} then {later}"
    );
}

#[test]
fn a_countdown_that_starts_again_takes_play_now_s_sweep_back_at_once() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(4));
    pl.idle();
    pl.wait(0.5);
    let before = sweep(&mut pl).expect("the sweep shows");
    assert!(0.6 < before && before < 0.7, "{before}");
    // The same card counts from 10 again: the sweep is back at the start in that frame, not on
    // its way there.
    pl.p.state.up_next = Some(Fake::card(10));
    assert_eq!(sweep(&mut pl), None, "nothing has gone of the new countdown");
    pl.wait(0.5);
    let after = sweep(&mut pl).expect("the sweep shows");
    assert!(0.0 < after && after < 0.1, "it glides on from the start: {after}");
}

#[test]
fn seconds_the_countdown_missed_take_play_now_s_sweep_forward_at_once() {
    let mut pl = Player::new(Fake::episode());
    pl.p.state.up_next = Some(Fake::card(10));
    pl.idle();
    pl.wait(1.0);
    pl.p.state.up_next = Some(Fake::card(5));
    let at = sweep(&mut pl).expect("the sweep shows");
    assert!((at - 0.5).abs() < 1e-4, "where the countdown is: {at}");
}

#[test]
fn reconnecting_shows_under_the_ring_only() {
    let mut pl = Player::new(Fake::movie());
    pl.p.state.reconnecting = true;
    pl.wait(1.0);
    assert!(!pl.texts().iter().any(|t| t == reconnecting()), "playing on from what it holds");
    pl.p.state.phase = Phase::Buffering;
    pl.wait(0.2);
    assert!(!pl.texts().iter().any(|t| t == reconnecting()), "not before the ring's delay");
    pl.wait(0.5);
    assert!(pl.texts().iter().any(|t| t == reconnecting()));
}

#[test]
fn info_slides_out_as_it_was() {
    let mut pl = Player::new(Fake::movie());
    pl.p.state.details = Some(details(vec![DetailRow { label: "Video".into(), value: "HEVC → H.264".into() }]));
    pl.open_row_at(Btn::Info);
    pl.press(Key::Ok);
    pl.wait(0.4);
    assert!(pl.texts().contains(&"How it plays".to_string()));
    assert!(pl.back());
    // Closed, the details are let go, but the panel slides out with what it showed.
    assert!(pl.p.state.details.is_none());
    let frames = pl.run(&[Step::Wait(0.4)]);
    let shown: Vec<_> = frames.iter().filter(|f| f.list.texts().any(|t| t == "Playback details")).collect();
    assert!(!shown.is_empty(), "it slides out");
    assert!(shown.iter().all(|f| f.list.texts().any(|t| t == "How it plays")));
    assert!(shown.iter().all(|f| !f.list.texts().any(|t| t == "Asking the server…")));
    assert!(!pl.texts().iter().any(|t| t == "Playback details"), "and is gone");
}

#[test]
fn info_says_the_tvs_network_speed_beside_the_servers() {
    let mut pl = Player::new(Fake::movie());
    let speed = DetailRow { label: "Speed".into(), value: "2.5× real time · 36 s ready".into() };
    pl.p.state.details = Some(details(vec![speed]));
    pl.p.stats.network_bps = Some(120_000_000);
    pl.open_row_at(Btn::Info);
    pl.press(Key::Ok);
    pl.wait(0.4);
    let texts = pl.texts();
    let at = |t: &str| texts.iter().position(|x| x == t);
    assert!(at("Speed") < at("TV network speed") && at("TV network speed") < at("Quality"), "{texts:?}");
    assert!(texts.contains(&"120 Mbps".to_string()));
    // Not known (no /proc/net/dev in the TV's jail, the simulator): no row.
    pl.p.stats.network_bps = None;
    pl.wait(0.1);
    assert!(!pl.texts().contains(&"TV network speed".to_string()));
}

#[test]
fn the_readout_has_one_bitrate_line() {
    let mut pl = Player::new(Fake::movie());
    let rows = vec![
        DetailRow { label: "Video".into(), value: "HEVC → H.264".into() },
        DetailRow { label: "Bitrate".into(), value: "40 Mbps → 8 Mbps".into() },
    ];
    pl.p.state.details = Some(details(rows));
    pl.p.stats.bitrate_kbps = Some(8_000);
    pl.settings.playback_details = true;
    pl.idle();
    let texts = pl.texts();
    assert_eq!(texts.iter().filter(|t| *t == "Bitrate").count(), 1, "{texts:?}");
    assert!(texts.contains(&"Video".to_string()), "{texts:?}");
}

#[test]
fn info_names_the_subtitle_language_with_its_title_and_flags() {
    let mut pl = Player::new(Fake::movie());
    let sub = MediaStream {
        kind: StreamKind::Subtitle,
        codec: "subrip".into(),
        language: Some("eng".into()),
        title: Some("SDH".into()),
        forced: true,
        text_based: Some(true),
        ..MediaStream::default()
    };
    let mut d = details(Vec::new());
    d.subtitle = Some(sub);
    d.subtitle_delivery = Some(SubtitleDelivery::ServerText);
    pl.p.state.details = Some(d);
    pl.open_row_at(Btn::Info);
    pl.press(Key::Ok);
    pl.wait(0.4);
    let texts = pl.texts();
    for want in ["English", "SDH", "Forced", "Shown"] {
        assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "eng"), "{texts:?}");
}

#[test]
fn the_title_shows_for_4_s_as_each_item_begins_unless_the_controls_show() {
    let mut pl = Player::new(Fake::episode());
    let texts = pl.texts();
    assert!(texts.iter().any(|t| t == "Fixture Show"), "no banner: {texts:?}");
    assert!(texts.iter().any(|t| t == "S1 · E2 · The Second"));
    pl.wait(4.5);
    assert!(!pl.texts().iter().any(|t| t == "Fixture Show"), "the banner stays past 4 s");
    // The next item, playing by itself: the banner again; the controls coming take its place.
    pl.p.state.item_id = 2;
    pl.p.state.title = "Next Show".into();
    pl.idle();
    pl.wait(0.5);
    assert!(pl.texts().iter().any(|t| t == "Next Show"), "no banner for the next item");
    pl.press(Key::Up);
    pl.wait(0.5);
    assert!(pl.back());
    pl.wait(0.5);
    assert!(!pl.view.controls());
    assert!(!pl.texts().iter().any(|t| t == "Next Show"), "the banner came back after the controls");
}

/// How opaque the black over the video is, if any.
fn black(frame: &Frame) -> Option<u8> {
    frame.list.cmds.iter().find_map(|c| match c {
        Cmd::Fill { rect, color, .. }
            if rect.w >= 960.0 && rect.h >= 540.0 && (color.r, color.g, color.b) == (0, 0, 0) =>
        {
            Some(color.a)
        }
        _ => None,
    })
}

#[test]
fn the_first_picture_fades_in_from_black_at_once_with_reduce_motion() {
    let mut pl = Player::new(Fake::movie());
    assert_eq!(black(&pl.idle()), Some(255), "the video wasn't covered in black before its first picture");
    pl.p.state.first_frame_ms = Some(900);
    pl.idle();
    pl.wait(0.1);
    let half = black(&pl.idle()).expect("the picture was there at once");
    assert!(half > 0 && half < 255, "{half}");
    pl.wait(0.2);
    assert_eq!(black(&pl.idle()), None, "still black after 200 ms");
    // A new stream: black until its picture, which fades in again.
    pl.p.state.first_frame_ms = None;
    assert_eq!(black(&pl.idle()), Some(255));
    pl.p.state.first_frame_ms = Some(400);
    assert!(black(&pl.idle()).is_some_and(|a| a > 0));

    // Not where the last stream's picture stays until the next one's: neither black nor a fade.
    pl.wait(0.3);
    pl.p.state.first_frame_ms = None;
    (pl.p.state.switching, pl.p.state.picture_kept) = (true, true);
    assert_eq!(black(&pl.idle()), None);
    pl.p.state.first_frame_ms = Some(500);
    (pl.p.state.switching, pl.p.state.picture_kept) = (false, false);
    assert_eq!(black(&pl.idle()), None);

    let mut reduced = Player::new(Fake::movie());
    reduced.h.state.set_reduced_motion(true);
    reduced.p.state.first_frame_ms = Some(900);
    assert_eq!(black(&reduced.idle()), None, "Reduce motion: the picture at once");
}

#[test]
fn the_title_makes_way_for_playback_details() {
    let settings = Settings { playback_details: true, ..Settings::default() };
    let mut pl = Player::with(Fake::episode(), settings);
    pl.wait(0.5);
    let texts = pl.texts();
    assert!(!texts.iter().any(|t| t == "Fixture Show"), "the banner shows over the details: {texts:?}");
}

#[test]
fn up_while_a_seek_waits_opens_the_chapters_as_cards_and_ok_goes_to_one() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Right);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    let texts = pl.texts();
    for want in ["Intro", "Part 1", "Credits", "4:00"] {
        assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
    }
    // The seek gave way to the cards; Right goes to the next chapter, the scrubber showing its start.
    pl.wait(6.0);
    assert!(pl.p.calls.is_empty(), "the seek went on: {:?}", pl.p.calls);
    assert!(pl.view.controls(), "the controls hid under the cards");
    pl.press(Key::Right);
    assert!(pl.texts().contains(&"16:00".to_string()), "the scrubber isn't at Credits' start");
    pl.press(Key::Right);
    pl.press(Key::Ok);
    assert_eq!(pl.p.calls, [Call::Seek(960_000)]);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(!pl.texts().contains(&"Part 1".to_string()), "the cards stayed");
}

#[test]
fn skip_makes_way_for_the_chapter_cards() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Up);
    pl.offer_skip("Skip Intro", true);
    pl.wait(0.3);
    assert!(pl.texts().contains(&"Skip Intro".to_string()));
    pl.press(Key::Right);
    pl.press(Key::Up);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    pl.wait(0.3);
    assert!(!pl.texts().contains(&"Skip Intro".to_string()));
    pl.press(Key::Down);
    pl.wait(0.3);
    assert_eq!(pl.focus(), Some(Target::Scrubber));
    assert!(pl.texts().contains(&"Skip Intro".to_string()));
}

#[test]
fn a_seek_from_the_remote_closes_the_chapter_cards() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Down);
    for _ in 0..8 {
        if pl.focus() == Some(Target::Button(Btn::Chapters)) {
            break;
        }
        pl.press(Key::Left);
    }
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    // Fast forward seeks, and the cards go, focus back on the button that opened them.
    pl.press(Key::FastForward);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Chapters)), "the cards stayed open over the seek");
    pl.wait(0.5);
    assert_eq!(pl.p.calls, [Call::Seek(90_000)]);
    // Previous does the same from cards opened again.
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    pl.press(Key::Previous);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Chapters)), "the cards stayed open over Previous");
    assert!(matches!(pl.p.calls.last(), Some(Call::Seek(_))), "{:?}", pl.p.calls);
}

#[test]
fn the_chapters_button_opens_the_cards_and_down_or_back_closes_them() {
    let mut pl = Player::new(Fake::episode());
    pl.press(Key::Down);
    for _ in 0..8 {
        if pl.focus() == Some(Target::Button(Btn::Chapters)) {
            break;
        }
        pl.press(Key::Left);
    }
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Chapters)));
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    assert!(pl.view.panel().is_none(), "a side panel opened");
    pl.press(Key::Down);
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Chapters)), "Down didn't go back to the button");
    pl.press(Key::Ok);
    assert_eq!(pl.focus(), Some(Target::Chapters));
    assert!(pl.back(), "Back left the player");
    assert!(pl.view.controls(), "Back hid the controls with the cards");
    assert_eq!(pl.focus(), Some(Target::Button(Btn::Chapters)));
    assert!(pl.p.calls.is_empty(), "{:?}", pl.p.calls);
}
