//! What a page is to the shell ([`Screen`]), what the shell tells it ([`AppEvent`]), how it
//! shows ([`Chrome`]), and the [`Registry`] the app fills with every page's screen.

use pley_base::{Point, Rect, TextOpts};
use pley_core::DeviceEvent;
use pley_core::model::ServerEvent;
use pley_i18n::t;
use pley_player::music::SavedMusic;
use pley_ui::theme::{self, focus};
use pley_ui::{Motion, Ui};

use crate::cast::CastTracks;
use crate::cx::AppCx;
use crate::route::Route;

/// How a page shows around itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Chrome {
    /// Beside the rail, which floats over the page's left 72 dp (the page lays out from x = 96;
    /// the shell paints the rail's fade over the page's left edge). The rail shows when the back
    /// stack's first page has it too.
    Rail,
    /// Full screen without the rail: getting in, "Who's watching?", the pads.
    Bare,
    /// A player: no rail, toasts lower (y 79), never dimmed; the page clears to transparent where
    /// the video shows.
    Video,
}

/// What the shell tells a page besides drawing it.
#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    /// Something happened on the server (its event stream).
    Server(ServerEvent),
    /// What the server holds changed (its events, a playback ending, the server back after being
    /// out of reach): pages that list things ask again. A page under the top hears it when it is
    /// on top again.
    Changed,
    /// Live TV's channels or guide changed: its pages ask again.
    LiveChanged,
    /// The profile's recordings changed: Live TV's Recordings asks again. The pages under the top
    /// hear it too: a recorded show's closes under the player with its last recording.
    RecordingsChanged,
    /// Requests changed (their events, or the summary moving while the events are down): pages
    /// that show requests or Discover's titles ask again, about one title (`kind:tmdb_id`) or any.
    RequestsChanged { title: Option<String> },
    /// The app went to the background (`false`) or came back (`true`).
    Visible(bool),
    /// The page is on top again: Back from the page above it, the player closing.
    Shown,
    /// The server ended the sign-in; the shell shows signing in again.
    SignedOut,
    /// News from the TV: its screen reader, its network.
    Device(DeviceEvent),
    /// The language shown, or Settings' Date format or Time format, changed. The shell makes again
    /// every page but a player's ([`Screen::relabel`]), so it draws in the new words.
    Language,
}

/// A page of the app. Screens are kept on the back stack while pages above them
/// show, so they keep their state; only the top one draws.
pub trait Screen {
    /// Draws the page and handles what was done to it this frame.
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx);

    /// Back was pressed: closes something of the page's own (a panel, a dialog, the keyboard, a
    /// sorting mode, Home's rows back to the hero) and says so with `true`; otherwise the shell
    /// pops the page, or opens the rail on a first page, or leaves the app.
    fn back(&mut self, _cx: &mut AppCx) -> bool {
        false
    }

    /// Hears what the shell tells pages ([`AppEvent`]).
    fn event(&mut self, _event: &AppEvent, _cx: &mut AppCx) {}

    /// Whether what the page shows is gone (a recorded show whose last recording was deleted): the
    /// shell closes it, on top or under another page. Asked every frame, under another page too,
    /// where the page isn't drawn.
    fn gone(&mut self, _cx: &mut AppCx) -> bool {
        false
    }

    /// How the page shows.
    fn chrome(&self) -> Chrome;

    /// Whether the page has something to focus now. A page chosen in the rail takes focus from
    /// the rail once it has (until then the rail keeps it, open, as Android's drawer does); a page
    /// whose loaded state has nothing to focus sends focus to the rail itself
    /// ([`AppCx::to_rail`]).
    fn takes_focus(&self) -> bool {
        true
    }

    /// Whether the page has something open that keeps focus (a side panel, a dialog, the
    /// keyboard): Left at its edge, or the pointer over the rail, then leaves the rail closed.
    fn modal(&self) -> bool {
        false
    }

    /// The remote's media keys the page answers itself now, taken before the music hears them
    /// (Live TV's focused guide moves two hours with ◀◀ and ▶▶, Previous and Next, as Android's
    /// does while music plays); whether it took any.
    fn media_keys(&mut self, _ui: &mut Ui) -> bool {
        false
    }

    /// The page's name, which Audio Guidance reads when the page opens ("Settings", a title's
    /// name), before what has focus.
    fn title(&self) -> Option<String> {
        None
    }

    /// The language shown changed: a page that draws all its words as it goes, and wants to keep
    /// what it holds (a server list, a sign-in code, an address being typed), says so with
    /// `true`. Otherwise the shell makes it again from its route, keeping its focus, and it asks
    /// the server for what it shows again in the new language.
    fn relabel(&mut self, _cx: &mut AppCx) -> bool {
        false
    }
}

/// What the shell draws over the page on top until it is done with it: a tile's actions in a side
/// panel (Android's `TvTileActionsPanel`). It goes with the page it was opened on.
pub trait Overlay {
    /// Draws it over the page and does what was chosen in it; whether it is still wanted (`false`:
    /// the shell drops it).
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) -> bool;

    /// Whether it is open and has focus: the page under it then acts as [`Screen::modal`].
    fn modal(&self) -> bool;
}

/// Makes the screen of a route, or says it doesn't draw that route.
pub type ScreenFactory = Box<dyn Fn(&Route, &mut AppCx) -> Option<Box<dyn Screen>>>;

/// Makes a tile's actions over the page: the title's id, and whether the tile is in Continue
/// Watching.
pub type TileActionsFactory = Box<dyn Fn(i64, bool, &mut AppCx) -> Box<dyn Overlay>>;

/// Plays tracks a remote cast in the app's music player (the music screens' own); whether they
/// play.
pub type CastMusic = Box<dyn Fn(&mut AppCx, CastTracks) -> bool>;

/// Makes the music kept for the profile the queue that waits, paused, in the app's music player.
pub type BringBackMusic = Box<dyn Fn(&mut AppCx, SavedMusic)>;

/// Every page's screen: the app adds each screen crate's factory (a function
/// `fn(&Route, &mut AppCx) -> Option<Box<dyn Screen>>`); a route no factory draws gets the
/// [`PlaceholderScreen`]. A tile's actions open in the side panel the app gives
/// ([`Registry::tile_actions`]), else as their page ([`Route::ItemActions`]); music a remote casts
/// plays in the music player the app gives ([`Registry::cast_music`]), where what played as the
/// app was last ended waits too ([`Registry::bring_back_music`]).
#[derive(Default)]
pub struct Registry {
    factories: Vec<ScreenFactory>,
    tile_actions: Option<TileActionsFactory>,
    music: Option<CastMusic>,
    kept_music: Option<BringBackMusic>,
}

impl Registry {
    /// A registry with no screens: every route gets the placeholder.
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Adds a factory; earlier ones are asked first.
    pub fn add(&mut self, factory: impl Fn(&Route, &mut AppCx) -> Option<Box<dyn Screen>> + 'static) -> &mut Registry {
        self.factories.push(Box::new(factory));
        self
    }

    /// The screen for `route`: the first factory's that draws it, else the placeholder.
    pub fn make(&self, route: &Route, cx: &mut AppCx) -> Box<dyn Screen> {
        self.factories
            .iter()
            .find_map(|f| f(route, cx))
            .unwrap_or_else(|| Box::new(PlaceholderScreen::new(route.clone())))
    }

    /// Sets what draws a tile's actions over the page.
    pub fn tile_actions(
        &mut self,
        factory: impl Fn(i64, bool, &mut AppCx) -> Box<dyn Overlay> + 'static,
    ) -> &mut Registry {
        self.tile_actions = Some(Box::new(factory));
        self
    }

    /// The side panel of item `id`'s actions, if the app has one.
    pub fn make_tile_actions(&self, id: i64, continue_watching: bool, cx: &mut AppCx) -> Option<Box<dyn Overlay>> {
        self.tile_actions.as_ref().map(|f| f(id, continue_watching, cx))
    }

    /// Sets what plays music a remote casts.
    pub fn cast_music(&mut self, play: impl Fn(&mut AppCx, CastTracks) -> bool + 'static) -> &mut Registry {
        self.music = Some(Box::new(play));
        self
    }

    /// Plays `tracks` a remote cast; false when the app has no music player, or it can't play them.
    pub fn play_cast_music(&self, cx: &mut AppCx, tracks: CastTracks) -> bool {
        self.music.as_ref().is_some_and(|play| play(cx, tracks))
    }

    /// Sets what brings back the music that played as the app was last ended.
    pub fn bring_back_music(&mut self, cue: impl Fn(&mut AppCx, SavedMusic) + 'static) -> &mut Registry {
        self.kept_music = Some(Box::new(cue));
        self
    }

    /// Whether the app brings back the music that played as it was last ended.
    pub fn brings_back_music(&self) -> bool {
        self.kept_music.is_some()
    }

    /// Makes `saved` wait, paused, in the music player.
    pub fn cue_music(&self, cx: &mut AppCx, saved: SavedMusic) {
        if let Some(cue) = &self.kept_music {
            cue(cx, saved);
        }
    }

    /// Whether a factory draws `route` (rather than the placeholder).
    pub fn draws(&self, route: &Route, cx: &mut AppCx) -> bool {
        self.factories.iter().any(|f| f(route, cx).is_some())
    }
}

/// The page of a route whose screen isn't built yet: it names the route, and its one button does
/// what Back does.
#[derive(Debug)]
pub struct PlaceholderScreen {
    route: Route,
}

impl PlaceholderScreen {
    /// The placeholder of `route`.
    pub fn new(route: Route) -> PlaceholderScreen {
        PlaceholderScreen { route }
    }

    /// The route it stands in for.
    pub fn route(&self) -> &Route {
        &self.route
    }
}

/// What the placeholder's text says under its title.
pub fn placeholder_text() -> &'static str {
    t!("shell.placeholder.notBuilt")
}

impl Screen for PlaceholderScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let x = if self.chrome() == Chrome::Rail { theme::GUTTER } else { theme::SAFE_X };
        let width = theme::CANVAS_W - theme::SAFE_X - x;
        let title = self.route.title();
        ui.text(Point::new(x, theme::SAFE_Y), &title, &theme::PAGE_TITLE, &TextOpts::line(width), theme::fg());
        let y = theme::SAFE_Y + theme::PAGE_TITLE.line_height + theme::space::S;
        // The route's short name is the simulator's, the same in every language.
        let said = format!("{} ({})", placeholder_text(), self.route.name());
        ui.text(Point::new(x, y), &said, &theme::BODY, &TextOpts::wrap(width, 2), theme::muted());

        let label = t!("shell.placeholder.goBack");
        let text = ui.measure(label, &theme::LABEL, &TextOpts::default());
        let rect = Rect::new(x, y + 44.0, text.w + 2.0 * theme::BUTTON_LABEL_ROOM, theme::BUTTON_HEIGHT);
        let id = ui.id("back");
        ui.initial_focus(id);
        let r = ui.focusable(id, rect);
        let look = focus::pill();
        let s = ui.animate(id.with("scale"), if r.focused { look.focus_scale } else { 1.0 }, Motion::FOCUS);
        let fill = if r.pressed {
            look.pressed_fill
        } else if r.focused {
            look.focus_fill
        } else {
            look.fill
        };
        let content = if r.focused { look.focus_content } else { look.content };
        ui.transform(Point::ZERO, s, rect.center(), |ui| {
            let radius = rect.h / 2.0;
            ui.fill(rect, fill, radius);
            if let (Some(edge), false) = (look.edge, r.focused) {
                ui.stroke(rect, edge, radius, theme::focus::REST_EDGE);
            }
            let at = Point::new(rect.x + theme::BUTTON_LABEL_ROOM, rect.y + (rect.h - theme::LABEL.line_height) / 2.0);
            ui.text(at, label, &theme::LABEL, &TextOpts::default(), content);
        });
        if r.activated {
            cx.back();
        }
    }

    fn chrome(&self) -> Chrome {
        self.route.chrome()
    }
}
