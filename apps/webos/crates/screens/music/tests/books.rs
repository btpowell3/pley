//! An audiobook's page against the fake server: what it says of a book, where Play, a part and a
//! chapter play it from, and marking it finished.

mod common;

use common::TestApp;
use pley_base::Key;
use pley_fixtures::ids;
use pley_shell::Route;
use pley_ui::Id;

/// The half heard book's third part, where Alex is in it.
const THIRD_PART: i64 = ids::PART + 2;
/// The finished book's first part, after the six of the half heard one.
const FINISHED_PART: i64 = ids::PART + 6;
/// The one part of the book of chapters, after the three of the finished one.
const CHAPTERS_PART: i64 = ids::PART + 9;

/// Opens book `id`, and waits until it shows `line` of its list.
fn book(app: &mut TestApp, id: i64, line: &str) {
    app.open(Route::Book { id });
    assert!(app.until(|a| a.shows(line)), "the book's {line:?} never showed");
    assert!(app.until(|a| a.focused() == Some(a.id(&["left", "play"]))), "Play never took focus");
}

/// The id of line `n` of the book's list, from 0.
fn line(app: &TestApp, n: u64) -> Id {
    app.id(&["rows"]).with(n + 1)
}

/// Waits until part `id` plays, from `from_ms` or a little after.
fn plays_from(app: &mut TestApp, id: i64, from_ms: i64) {
    assert!(app.until(|a| a.now_playing() == Some((id, true))), "part {id} never played");
    let at = app.player().unwrap().position_ms();
    assert!((from_ms..from_ms + 5_000).contains(&at), "it plays from {at}, not {from_ms}");
}

#[test]
fn a_book_half_heard_says_how_far_and_play_resumes_it() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK, "Part 6");
    for words in ["Audiobook", "The Salt Road", "By Mira Voss", "Read by Edwin Hale", "Resume", "Parts"] {
        assert!(app.shows(words), "{words:?} doesn't show");
    }
    assert!(app.shows("2019 · 5h · 6 parts"));
    assert!(app.until(|a| a.shows("Up to Part 3")), "it doesn't say which part it is up to");
    assert!(app.shows("40% heard · 2h 58m left"));
    app.press(Key::Ok);
    assert!(app.until(|a| a.route() == Some(&Route::NowPlaying)), "Now Playing never opened");
    plays_from(&mut app, THIRD_PART, ids::BOOK_LEFT_AT_MS);
    assert_eq!(app.music().unwrap().list().len(), 6, "the rest of the book is queued");
}

#[test]
fn from_the_start_and_a_part_play_the_book_from_there() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK, "Part 6");
    app.press(Key::Right);
    assert!(app.until(|a| a.shows("From the start")), "its label never showed");
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    plays_from(&mut app, ids::PART, 0);
    // The book again, over Now Playing: the parts take focus at the one playing.
    book(&mut app, ids::BOOK, "Part 6");
    assert!(app.shows("Pause"));
    for _ in 0..3 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(app.id(&["left", "now"])));
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(line(&app, 0)));
    // The part playing pauses, and plays on.
    app.press(Key::Ok);
    assert!(app.until(|a| a.now_playing() == Some((ids::PART, false))), "OK didn't pause the part playing");
    assert!(matches!(app.route(), Some(Route::Book { .. })), "pausing stays on the book");
    assert!(app.shows("Resume"));
    app.press(Key::Ok);
    assert!(app.until(|a| a.now_playing() == Some((ids::PART, true))), "OK didn't play it on");
    // Another plays from where it was left in it.
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    plays_from(&mut app, THIRD_PART, ids::BOOK_LEFT_AT_MS);
}

#[test]
fn a_book_is_marked_finished_and_not() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK, "Part 6");
    app.press(Key::Right);
    app.press(Key::Right);
    assert!(app.until(|a| a.shows("Mark as finished")), "its label never showed");
    app.press(Key::Ok);
    // At once, before the server says so, and the button keeps focus though From the start left.
    assert!(app.shows("Listen again") && !app.shows("Resume"));
    assert!(!app.shows("40% heard · 2h 58m left") && !app.shows("Up to Part 3"));
    let watched = format!("/api/items/{}/watched", ids::BOOK);
    assert!(app.until(|a| a.server.writes("POST", &watched).len() == 1), "the server never heard of it");
    assert_eq!(app.focused(), Some(app.id(&["left", "finished"])));
    assert!(app.until(|a| a.shows("Mark as not finished")));
    app.advance(1.0);
    assert!(app.shows("Listen again"), "the server's answer undid it");
    app.until(|_| true);
    app.press(Key::Ok);
    let unwatched = format!("/api/items/{}/unwatched", ids::BOOK);
    assert!(app.until(|a| a.server.writes("POST", &unwatched).len() == 1), "the server never heard of the second");
    assert!(app.until(|a| a.shows("Play")), "a book nothing is heard of plays from its start");
    // A finished book is listened to again from its first part.
    book(&mut app, ids::BOOK_FINISHED, "Part 3");
    assert!(app.shows("The Tidewatch, book 1"));
    assert!(app.shows("By Ines Carrow and Paul Ferrant"));
    assert!(app.shows("Read by Edwin Hale, Noor Adeyemi and Lena Birch"));
    assert!(app.shows("Listen again") && app.shows("Finished"));
    app.press(Key::Ok);
    assert!(app.until(|a| a.route() == Some(&Route::NowPlaying)));
    plays_from(&mut app, FINISHED_PART, 0);
}

#[test]
fn a_book_in_one_file_plays_from_its_chapters() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    assert!(app.shows("Chapters") && !app.shows("Parts"));
    assert!(app.shows("Chapter 3"), "a chapter without a name goes by its number");
    assert!(app.shows("0:42"), "a chapter says where it starts");
    // Play and Mark as finished, then the chapters.
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(line(&app, 0)));
    for _ in 0..3 {
        app.press(Key::Down);
    }
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    plays_from(&mut app, CHAPTERS_PART, 6_744_000);
    // Picked while it plays, the part playing moves there.
    book(&mut app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    for _ in 0..3 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(line(&app, 3)), "focus comes in on the chapter playing");
    app.press(Key::Up);
    app.press(Key::Ok);
    assert!(app.until(|a| a.player().unwrap().position_ms() < 6_000_000), "it never moved to the chapter");
    plays_from(&mut app, CHAPTERS_PART, 3_180_000);
    assert!(matches!(app.route(), Some(Route::Book { .. })));
}

#[test]
fn a_book_in_one_file_without_chapters_lists_its_part() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK_BETWEEN, "Parts");
    assert!(app.shows("The Tidewatch, book 2.5"));
    assert!(app.shows("2024 · 1h 32m"), "one part isn't counted");
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(line(&app, 0)));
}

#[test]
fn a_book_that_isnt_there_says_so() {
    let mut app = TestApp::start_with_books();
    app.open(Route::Book { id: 999_999 });
    assert!(app.until(|a| a.shows("Book not found")));
    assert!(app.shows("It may have been removed, or this profile can't see it."));
    assert!(app.until(|a| a.focused() == Some(a.id(&["message"]))));
}

/// A chapter picked after the book's session was stopped opens a new one, and plays.
#[test]
fn a_chapter_picked_after_the_session_was_stopped_plays() {
    use pley_core::model::ServerEvent;
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Down);
    app.press(Key::Ok);
    plays_from(&mut app, CHAPTERS_PART, 42_000);
    // Stopped from the server's Activity page: Now Playing says so, and nothing plays.
    let session_id = app.music().unwrap().session_id().unwrap().to_string();
    let stopped = ServerEvent::SessionStopped { session_id, message: None, by_admin: true };
    app.music().unwrap().server_event(&stopped);
    assert_eq!(app.now_playing(), Some((CHAPTERS_PART, false)));
    // The book again, and its fourth chapter.
    book(&mut app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Right);
    let fourth = line(&app, 3);
    for _ in 0..4 {
        if app.focused() != Some(fourth) {
            app.press(Key::Down);
        }
    }
    assert_eq!(app.focused(), Some(fourth));
    app.press(Key::Ok);
    app.until(|a| a.now_playing() == Some((CHAPTERS_PART, true)));
    app.advance(1.0);
    assert!(app.until(|a| a.now_playing() == Some((CHAPTERS_PART, true))), "the chapter picked stays paused");
}

/// The book of chapters playing from its second one in a session the server converts, as a file the
/// TV can't decode does, then paused.
fn paused_and_converted(app: &mut TestApp) {
    book(app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Down);
    app.press(Key::Ok);
    plays_from(app, CHAPTERS_PART, 42_000);
    let direct = app.music().unwrap().session_id().unwrap().to_string();
    app.sims.lock().unwrap().last().unwrap().fail(3, "decode");
    assert!(app.until(|a| {
        let session = a.music().unwrap().session_id().map(str::to_string);
        session.is_some_and(|s| s != direct) && a.now_playing() == Some((CHAPTERS_PART, true))
    }));
    app.press(Key::Pause);
    assert!(app.until(|a| a.now_playing() == Some((CHAPTERS_PART, false))));
}

#[test]
fn a_chapter_picked_in_a_paused_converted_book_plays() {
    let mut app = TestApp::start_with_books();
    paused_and_converted(&mut app);
    book(&mut app, ids::BOOK_CHAPTERS, "What the Divers Brought Up");
    // Past From the start, Mark as finished and Now Playing: the conversion kept the book's place.
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Right);
    let third = line(&app, 2);
    for _ in 0..2 {
        if app.focused() != Some(third) {
            app.press(Key::Down);
        }
    }
    assert_eq!(app.focused(), Some(third));
    app.press(Key::Ok);
    app.until(|a| a.now_playing() == Some((CHAPTERS_PART, true)));
    app.advance(1.0);
    assert!(app.until(|a| a.now_playing() == Some((CHAPTERS_PART, true))), "the chapter picked stays paused");
}

#[test]
fn a_paused_converted_book_stays_paused_at_its_next_chapter() {
    let mut app = TestApp::start_with_books();
    paused_and_converted(&mut app);
    app.press(Key::Next);
    app.until(|_| false);
    assert_eq!(app.now_playing(), Some((CHAPTERS_PART, false)), "Next played a paused book");
}
