//! Settings against the fake server: focus between the categories and their rows, switches,
//! side panels, the profile's defaults on the server, the questions before signing out or deleting,
//! and the web dialog.

mod common;

use common::TestApp;
use pley_base::Key;
use pley_core::model::SubtitleMode;
use pley_fixtures::ids;
use pley_settings::SettingsScreen;
use pley_shell::{Route, SettingsSection};

fn settings(section: SettingsSection) -> Route {
    Route::Settings { section: Some(section) }
}

/// The page's id of category `c`'s row.
fn category(app: &TestApp, c: SettingsSection) -> pley_ui::Id {
    SettingsScreen::category_id(app.page(), c)
}

/// The page's id of row `i` of category `c`'s pane.
fn row(app: &TestApp, c: SettingsSection, i: usize) -> pley_ui::Id {
    SettingsScreen::row_id(app.page(), c, i)
}

#[test]
fn focus_on_a_category_shows_its_rows() {
    let mut app = TestApp::open_on(Route::Settings { section: None });
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Profile)));
    assert!(app.shows("Settings"));
    assert!(app.shows("Alex"));
    assert!(app.shows("Switch profile"));
    assert!(app.shows("Audio language"));
    assert!(app.shows("English"));
    assert!(app.shows("Only for foreign dialogue"));
    // Alex's defaults are "forced": no subtitle language.
    assert!(!app.shows("Subtitle language"));

    app.press(Key::Down);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Playback)));
    assert!(app.shows("Quality"));
    assert!(app.shows("Automatic"));
    assert!(app.shows("Play the next episode by itself"));
    assert!(!app.shows("Switch profile"));

    // No Audio: an LG TV says what its receiver takes.
    app.press(Key::Down);
    assert!(app.shows("Subtitle size"));
    assert!(app.shows("Reduce motion"));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Appearance)));
    assert!(app.shows("Theme"));
    assert!(app.shows("Midnight"));
    assert!(app.shows("Default"));
    app.press_n(Key::Down, 2);
    assert!(app.shows("Open diagnostics"));
    assert!(app.shows("OLED65C2PUA"));
    app.press(Key::Down);
    assert!(app.shows("Version"));
    assert!(app.shows("Open-source licenses"));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::SignOut)));
    assert!(app.shows("Delete all local data"));
    // The last category stops Down.
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::SignOut)));
}

#[test]
fn right_goes_into_the_first_row_and_left_comes_back() {
    let mut app = TestApp::open_on(settings(SettingsSection::Playback));
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Playback)));
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Playback, 0)));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Playback, 1)));
    app.press(Key::Left);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Playback)));
    assert!(!app.shell.rail_open());

    // Left from the categories opens the rail.
    app.press(Key::Left);
    assert!(app.shell.rail_open());
}

#[test]
fn a_console_asks_what_goes_to_a_receiver() {
    let mut app = TestApp::on_console(settings(SettingsSection::Playback));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Audio)));
    assert!(app.shows("Pass through Dolby TrueHD"));
    // The pane starts with a paragraph: its first row is the first switch.
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Audio, 1)));
}

#[test]
fn a_category_that_isnt_there_opens_the_first() {
    let app = TestApp::open_on(settings(SettingsSection::Audio));
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::Profile)));
    assert!(app.shows("Switch profile"));
}

#[test]
fn ok_on_a_category_goes_into_its_rows() {
    let mut app = TestApp::open_on(settings(SettingsSection::Server));
    app.press(Key::Ok);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Server, 0)));
    app.press(Key::Down);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.route(), Some(&Route::Servers));
}

#[test]
fn switch_profile_opens_over_settings_and_back_comes_back_to_its_row() {
    let mut app = TestApp::open_on(settings(SettingsSection::Profile));
    let page = app.page();
    app.press(Key::Right);
    let switch = row(&app, SettingsSection::Profile, 1);
    assert_eq!(app.focused(), Some(switch));
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::Profiles));
    app.press(Key::Back);
    assert!(!app.shell.exit_asked());
    assert_eq!((app.route(), app.page()), (Some(&settings(SettingsSection::Profile)), page));
    assert_eq!(app.focused(), Some(switch));
}

#[test]
fn ok_on_a_switch_flips_it() {
    let mut app = TestApp::open_on(settings(SettingsSection::Playback));
    assert!(app.state.settings().autoplay_next);
    app.press(Key::Right);
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(!app.state.settings().autoplay_next);
    app.press(Key::Ok);
    assert!(app.state.settings().autoplay_next);

    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(app.state.settings().playback_details);
}

#[test]
fn a_choice_opens_a_panel_on_the_one_in_force_and_saves() {
    let mut app = TestApp::open_on(settings(SettingsSection::Playback));
    app.press(Key::Right);
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    assert!(app.shows("Original"));
    assert!(app.shows("2 Mbps 480p"));
    // Automatic is in force.
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 1)));
    app.press(Key::Up);
    app.press(Key::Ok);
    app.settle();
    assert!(!app.modal());
    assert_eq!(app.state.settings().quality, "original");
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Playback, 0)));
    assert!(app.shows("Original"));
}

#[test]
fn back_closes_a_panel_and_changes_nothing() {
    let mut app = TestApp::open_on(settings(SettingsSection::SubtitlesAndDisplay));
    app.press(Key::Right);
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    app.press(Key::Down);
    app.press(Key::Back);
    app.settle();
    assert!(!app.modal());
    assert_eq!(app.route(), Some(&settings(SettingsSection::SubtitlesAndDisplay)));
    assert_eq!(app.state.settings().subtitle_size, pley_core::store::SubtitleSize::default());
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::SubtitlesAndDisplay, 0)));
}

#[test]
fn the_subtitle_mode_is_kept_on_the_server() {
    let mut app = TestApp::open_on(Route::Settings { section: None });
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Profile, 1)));
    app.press_n(Key::Down, 2);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Profile, 3)));
    app.press(Key::Ok);
    app.settle();
    assert!(app.shows("When the audio is in another language"));
    // Forced is in force.
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 1)));
    app.press_n(Key::Down, 2);
    app.press(Key::Ok);
    // Shown at once, then kept by the server.
    assert!(app.shows("Always"));
    assert!(app.until(|a| a.shell.toast() == Some("Saved")));
    let api = app.state.api().unwrap().clone();
    assert_eq!(api.me().unwrap().track_defaults().subtitle_mode, SubtitleMode::Always);
    app.settle();
    // "Always" reads a subtitle language.
    assert!(app.shows("Subtitle language"));
    assert!(app.shows("Same as the audio language"));
}

#[test]
fn defaults_without_the_play_scope_are_changed_on_the_web() {
    let mut app = TestApp::start(ids::ALEX, Some("library profiles"), Route::Settings { section: None });
    assert!(app.shows("English · change on the web"));
    app.press(Key::Right);
    app.press(Key::Down);
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    assert!(app.shows("Manage your account on the web"));
    let address = format!("{}/account", app.server.url().split_once("://").unwrap().1);
    assert!(app.shows(&address));
    app.press(Key::Back);
    app.settle();
    assert!(!app.modal());
    assert_eq!(app.route(), Some(&Route::Settings { section: None }));
}

#[test]
fn manage_on_the_web_shows_the_address_and_closes() {
    let mut app = TestApp::open_on(Route::Settings { section: None });
    app.press(Key::Right);
    // Down stops at the last row: Manage your account on the web.
    app.press_n(Key::Down, 12);
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    assert!(app.shows("Close"));
    let address = format!("{}/account", app.server.url().split_once("://").unwrap().1);
    assert!(app.shows(&address));
    app.press(Key::Ok);
    app.settle();
    assert!(!app.modal());
}

#[test]
fn always_start_as_is_kept_for_this_server() {
    let mut app = TestApp::open_on(Route::Settings { section: None });
    assert!(app.until(|a| a.shows("Always start as")));
    app.press(Key::Right);
    // Switch profile, Audio language, Subtitles, Language, Date format, Time format, Watch history,
    // Sort libraries, Always start as.
    app.press_n(Key::Down, 8);
    app.press(Key::Ok);
    app.settle();
    assert!(app.shows("Profile used last"));
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 0)));
    // Ask, Alex, Sam: Sam.
    app.press_n(Key::Down, 2);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.state.always_start_as(), Some(ids::SAM));
    assert!(app.shows("Sam"));
}

#[test]
fn a_managed_profile_says_so() {
    let app = TestApp::start(ids::SAM, None, Route::Settings { section: None });
    let host = app.server.url().split_once("://").unwrap().1.to_string();
    assert!(app.shows("Sam"));
    assert!(app.shows(&format!("Managed profile · {host}")));
}

#[test]
fn watch_history_opens_from_profile() {
    let mut app = TestApp::open_on(Route::Settings { section: None });
    app.press(Key::Right);
    // Switch profile, Audio language, Subtitles, Language, Date format, Time format, Watch history.
    app.press_n(Key::Down, 6);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.route(), Some(&Route::History));
}

#[test]
fn a_language_chosen_is_the_accounts_and_shows_at_once() {
    use pley_i18n::Language;
    let mut app = TestApp::open_on(Route::Settings { section: None });
    assert!(app.until(|a| a.shows("Automatic (English)")));
    app.press(Key::Right);
    // Switch profile, Audio language, Subtitles, Language.
    app.press_n(Key::Down, 3);
    app.press(Key::Ok);
    app.settle();
    for words in ["Automatic (English)", "English", "Français", "Español"] {
        assert!(app.shows(words), "{words}");
    }
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 0)));
    // Automatic, English, Français.
    app.press_n(Key::Down, 2);
    app.press(Key::Ok);
    assert!(app.until(|a| a.state.language() == Language::Fr), "the account's language never showed");
    assert_eq!(app.state.me().and_then(|m| m.language.as_deref()), Some("fr"));
    app.settle();
    // Settings is drawn again in French: the row is the account's language now, and keeps focus.
    assert!(app.shows("Langue") && app.shows("Français"));
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Profile, 4)));
}

/// Opens the Language panel from Settings, Profile, and picks choice `n` (0 Automatic, 1 English,
/// 2 Français, 3 Español).
fn pick_language(app: &mut TestApp, n: usize) {
    app.press(Key::Right);
    // Switch profile, Audio language, Subtitles, Language.
    app.press_n(Key::Down, 3);
    pick_on_the_row(app, n);
}

/// On the Language row, opens its panel and picks choice `n`.
fn pick_on_the_row(app: &mut TestApp, n: usize) {
    // The pane's items: the profile, Switch profile, Audio language, Subtitles, Language.
    assert_eq!(app.focused(), Some(row(app, SettingsSection::Profile, 4)));
    app.press(Key::Ok);
    app.settle();
    // The panel opens on the choice in use.
    app.press_n(Key::Up, 3);
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 0)));
    app.press_n(Key::Down, n);
    app.press(Key::Ok);
    app.settle();
}

#[test]
fn on_a_server_from_before_languages_the_language_is_this_tvs() {
    use pley_i18n::Language;
    let mut app = TestApp::start_with(ids::ALEX, None, Route::Settings { section: None }, |s| s.set_before_languages());
    assert!(app.until(|a| !a.state.keeps_language()), "the server's GET /api/server never came");
    app.settle();
    assert!(app.shows("Automatic (English)"));
    // Français shows at once, with nothing asked of the server, and is kept on the TV.
    pick_language(&mut app, 2);
    assert_eq!(app.state.language(), Language::Fr);
    assert_eq!(app.state.language_choice(), Some(Language::Fr));
    assert_eq!(app.state.me().and_then(|m| m.language.as_deref()), None);
    assert!(app.shows("Langue") && app.shows("Français"));
    // Automatic, the TV's own, forgets it.
    pick_on_the_row(&mut app, 0);
    assert_eq!(app.state.language(), Language::En);
    assert_eq!(app.state.language_choice(), None);
    assert!(app.shows("Automatic (English)"));
}

#[test]
fn a_server_that_answers_a_language_405_keeps_the_choice_on_the_tv() {
    use pley_i18n::Language;
    let mut app = TestApp::start_with(ids::ALEX, None, Route::Settings { section: None }, |s| {
        s.refuse_language_route(Some(405));
    });
    assert!(app.until(|a| a.shows("Automatic (English)")));
    assert!(app.state.keeps_language());
    pick_language(&mut app, 3);
    // No word: Español shows, kept on the TV, and the row is the TV's from then on.
    assert!(app.until(|a| a.state.language() == Language::Es), "the choice never showed");
    assert_eq!(app.state.language_choice(), Some(Language::Es));
    assert!(!app.state.keeps_language());
    app.settle();
    assert!(app.shows("Idioma") && app.shows("Español"));
    assert!(!app.shows("Guardado"));
    // Settings opened again: the row is still the TV's, and Automatic there forgets the choice.
    app.open(Route::Settings { section: None });
    app.settle();
    assert!(app.shows("Español"));
    pick_language(&mut app, 0);
    assert_eq!(app.state.language_choice(), None);
    assert_eq!(app.state.language(), Language::En);
}

#[test]
fn a_later_pley_in_a_language_the_tv_hasnt_keeps_the_accounts() {
    // GET /api/server names Italian: a language at all, so the account keeps its own.
    let mut app =
        TestApp::start_with(ids::ALEX, None, Route::Settings { section: None }, |s| s.set_server_language("it"));
    app.settle();
    assert!(app.state.keeps_language());
    assert!(app.shows("Automatic (English)"));
}

#[test]
fn automatic_shows_the_servers_default_date_and_time_formats() {
    use pley_i18n::{DateForm, DateFormat};
    let mut app =
        TestApp::start_with(ids::ALEX, None, Route::Settings { section: None }, |s| s.set_server_formats("ymd", "12"));
    assert!(app.until(|a| a.state.server_formats().0 == DateFormat::Ymd), "the server's formats never came");
    app.settle();
    let now = pley_player::live::data::now_seconds();
    let today = (now + pley_live::utc_offset(now)).div_euclid(86_400);
    let (y, m, d) = pley_player::live::data::civil_from_days(today);
    let date = pley_i18n::date_in(DateFormat::Ymd, y, m, d, DateForm::Full);
    assert!(app.shows(&format!("Automatic ({date})")));
    assert!(!app.state.clock_24h());
    assert_eq!(app.state.settings().date_format, DateFormat::Auto);
}

#[test]
fn sign_out_asks_first_and_not_signing_out_comes_back_to_the_category() {
    let mut app = TestApp::open_on(settings(SettingsSection::SignOut));
    assert!(app.shows_start("Sign this TV out of 127.0.0.1:"));
    // OK on the category asks at once.
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    assert!(app.shows("Sign out?"));
    app.press(Key::Ok);
    app.settle();
    assert!(!app.modal());
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::SignOut)));

    // From the row, Back on the question: focus goes to the category too.
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::SignOut, 1)));
    app.press(Key::Ok);
    app.settle();
    assert!(app.modal());
    app.press(Key::Back);
    app.settle();
    assert!(!app.modal());
    assert_eq!(app.focused(), Some(category(&app, SettingsSection::SignOut)));
    assert_eq!(app.route(), Some(&settings(SettingsSection::SignOut)));
}

#[test]
fn signing_out_goes_to_the_servers_code_screen() {
    let mut app = TestApp::open_on(settings(SettingsSection::SignOut));
    let server = app.state.server().unwrap().to_string();
    app.press(Key::Ok);
    app.settle();
    app.press(Key::Right);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.route(), Some(&Route::Link { server }));
}

#[test]
fn delete_all_local_data_asks_then_starts_over() {
    let mut app = TestApp::open_on(settings(SettingsSection::SignOut));
    app.press(Key::Right);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::SignOut, 2)));
    app.press(Key::Ok);
    app.settle();
    assert!(app.shows("Delete all local data?"));
    // Cancel has focus: Right then OK deletes.
    app.press(Key::Right);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.route(), Some(&Route::Servers));
    assert_eq!(app.state.server(), None);
    assert!(app.state.saved_servers().is_empty());
}

#[test]
fn a_date_and_time_format_picked_show_at_once_and_are_kept_on_the_tv() {
    use pley_i18n::{DateForm, DateFormat, TimeFormat};
    let mut app = TestApp::open_on(Route::Settings { section: None });
    assert!(app.until(|a| a.shows("Date format") && a.shows("Time format")));
    app.press(Key::Right);
    // Switch profile, Audio language, Subtitles, Language, Date format.
    app.press_n(Key::Down, 4);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.focused(), Some(SettingsScreen::choice_id(app.page(), 0)));
    // Automatic, 5 Dec 2026, Dec 5, 2026, 05.12.2026, 05/12/2026, 12/05/2026, 2026-12-05.
    app.press_n(Key::Down, 6);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.state.settings().date_format, DateFormat::Ymd);
    let now = pley_player::live::data::now_seconds();
    let today = (now + pley_live::utc_offset(now)).div_euclid(86_400);
    let (y, m, d) = pley_player::live::data::civil_from_days(today);
    assert!(app.shows(&pley_i18n::date_in(DateFormat::Ymd, y, m, d, DateForm::Full)));
    // The row keeps focus; the next one is the Time format: Automatic, 24-hour, 12-hour.
    assert_eq!(app.focused(), Some(row(&app, SettingsSection::Profile, 5)));
    app.press(Key::Down);
    app.press(Key::Ok);
    app.settle();
    app.press_n(Key::Up, 3);
    app.press_n(Key::Down, 2);
    app.press(Key::Ok);
    app.settle();
    assert_eq!(app.state.settings().time_format, TimeFormat::Hours12);
    assert!(!app.state.clock_24h());
    assert!(app.shows("Time format"));
}
