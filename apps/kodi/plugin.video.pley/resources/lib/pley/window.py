"""pley's own screens in Kodi, drawn as its Android TV app draws them
(apps/android/ui/tv): the rail, Home's hero and rows, an item's page,
libraries, search, playlists and collections. Kodi's player plays, with
the service's Skip Intro and Up Next.

One window (layout.WINDOW) holds every screen; this shows one at a time and
keeps the ones under it, so Back goes to them as they were. What the
screens show comes through the service's proxy, as the plugin's listings.
Discover and the requests are the plugin's (asking.py): the profile's menu
opens them in Kodi's lists, and what is asked for from here (search's On
TMDB, a show's Request more seasons) is the plugin's too, in Kodi's dialogs
over the window.
"""

from __future__ import annotations

import datetime
import json
import threading
import time
import unicodedata
from urllib.parse import quote_plus, urlencode

import xbmc
import xbmcgui

from . import api, books, categories, kodi, language, livetv, playback, profiles, recordings, requests, themes, tiles, tracks, words
from . import layout as L
from .asking import AWAY, FOUND_SHOWN
from .listing import image, library_kind, list_item
from .playback import music_tracks, newest_first

T = kodi.text

# Kodi's actions.
LEFT, RIGHT, UP, DOWN, PAGE_UP, PAGE_DOWN = 1, 2, 3, 4, 5, 6
PREVIOUS_MENU, NAV_BACK, CONTEXT_MENU, MENU, SHOW_INFO = 10, 92, 117, 163, 11
BACK = (PREVIOUS_MENU, NAV_BACK)
MOVES = (LEFT, RIGHT, UP, DOWN, PAGE_UP, PAGE_DOWN)
# The remote's number keys, 0 to 9.
NUMBERS = tuple(range(58, 68))

# Focus rests this long on a tile before the backdrop and the info block
# follow it (TvHome's rememberRested).
REST = 0.4
# Home's banner shows each title this long while no key is pressed (the
# web's banner's, TvHome's TURN_MS); the skin's dash fills over as long.
TURN = 9.0
# Kodi's id for no dialog (getCurrentWindowDialogId).
NO_DIALOG = 9999
# The setting that puts Home's banner on.
BANNER = "home_banner"
UI = kodi.WINDOW_OPEN

SORTS = ("title", "year", "added", "rating", "user_rating", "release", "duration", "last_played", "bitrate")
# What each kind of library sorts by, in the web's order (LibraryPage.tsx):
# a show has no one duration, and music sorts its artists by name, when
# they came, your rating and when last played.
KIND_SORTS = {
    "shows": tuple(s for s in SORTS if s != "duration"),
    "music": ("title", "added", "user_rating", "last_played"),
    # Books by title, year or when they came (the web's BookLibrary).
    "audiobooks": ("title", "year", "added"),
}
# Libraries whose Library tab only sorts, in a grid of squares, and which
# have no Collections tab.
SQUARE_KINDS = ("music", "audiobooks")
SORT_NAMES = {
    "title": "sort_title",
    "added": "sort_added",
    "year": "sort_year",
    "release": "sort_release",
    "rating": "sort_rating",
    "user_rating": "sort_user_rating",
    "duration": "sort_duration",
    "last_played": "sort_last_played",
    "bitrate": "sort_bitrate",
}
# A library's quality filters, as GET /api/libraries/{id}/items takes them:
# the list of /filters that offers their choices, and their words.
QUALITY_FILTERS = {
    "resolution": ("resolutions", lambda: words.RESOLUTIONS),
    "dynamic_range": ("dynamic_ranges", words.dynamic_ranges),
}
# By library_kind, as LIBRARY_NOUNS.
LIBRARY_ICONS = {
    "movies": "icon-clapperboard.png",
    "shows": "icon-tv.png",
    "mixed": "icon-library-big.png",
    "music": "icon-music.png",
    "audiobooks": "icon-book-headphones.png",
}
PAGE = 120
# What a playlist takes (shows, seasons, artists and albums add their
# episodes or tracks), and of which kind.
PLAYLIST_KINDS = {"movie": "video", "show": "video", "season": "video", "episode": "video", "artist": "audio", "album": "audio", "track": "audio"}
# Music's own pages (the web's ArtistView and AlbumView): an artist's
# albums, an album's tracks, and Play and Shuffle for them.
MUSIC_PAGES = ("artist", "album")
# A library's sort as a smart filter says it (SmartFilter.kt's, the web's).
PLEX_SORTS = {
    "title": "titleSort",
    "year": "year",
    "added": "addedAt",
    "rating": "rating",
    "release": "originallyAvailableAt",
    "user_rating": "userRating",
    "duration": "duration",
    "last_played": "lastViewedAt",
    "bitrate": "mediaBitrate",
}
HERO_BUTTONS = (
    L.ITEM_PLAY,
    L.ITEM_SHUFFLE,
    L.ITEM_FROM_START,
    L.ITEM_WATCHED,
    L.ITEM_UNWATCHED,
    L.ITEM_ADD_TO_LIST,
    L.ITEM_IN_LIST,
    L.ITEM_TRAILER,
    L.ITEM_ADD_TO_PLAYLIST,
    L.ITEM_MORE,
)
# The buttons that take each other's place on the page as what they do is done.
TWIN_BUTTONS = {
    L.ITEM_WATCHED: L.ITEM_UNWATCHED,
    L.ITEM_UNWATCHED: L.ITEM_WATCHED,
    L.ITEM_ADD_TO_LIST: L.ITEM_IN_LIST,
    L.ITEM_IN_LIST: L.ITEM_ADD_TO_LIST,
}
# Home's hero's buttons.
HOME_HERO_BUTTONS = (L.HOME_PLAY, L.HOME_FROM_START, L.HOME_INFO, L.HOME_WATCHED, L.HOME_UNWATCHED, L.HOME_ADD_TO_LIST, L.HOME_IN_LIST)


def color(text: str, argb: str) -> str:
    return "[COLOR %s]%s[/COLOR]" % (argb, text)


# Noto Sans's advance widths (Estuary's font) from " " to "~", in 2048ths of
# an em. Kodi draws them at 0.943 of that, and its bold 0.075 em wider a
# character: so its screenshots measure.
ADVANCES = (
    532, 550, 835, 1323, 1171, 1701, 1499, 460, 614, 614, 1128, 1171, 548, 659, 548, 761,
    1171, 1171, 1171, 1171, 1171, 1171, 1171, 1171, 1171, 1171, 548, 548, 1171, 1171, 1171, 888,
    1841, 1308, 1331, 1294, 1495, 1138, 1062, 1490, 1517, 694, 559, 1267, 1073, 1857, 1556, 1599,
    1239, 1599, 1273, 1124, 1138, 1497, 1228, 1904, 1200, 1159, 1171, 673, 761, 673, 1171, 909,
    575, 1148, 1259, 983, 1259, 1155, 704, 1259, 1265, 528, 528, 1093, 528, 1914, 1265, 1239,
    1259, 1259, 845, 980, 739, 1265, 1040, 1609, 1083, 1044, 962, 778, 1128, 778, 1171,
)
DRAWN, BOLDER = 0.943, 0.075


def advance(ch: str) -> int:
    """How far `ch` moves the pen in Noto Sans, in 2048ths of an em."""
    code = ord(ch)
    if 32 <= code < 127:
        return ADVANCES[code - 32]
    if ch == "…":
        return 1619
    if code >= 0x2E80:  # CJK, kana, hangul: square
        return 2048
    # An accented letter as wide as its letter, anything else as a digit.
    base = ord(unicodedata.normalize("NFD", ch)[0])
    return ADVANCES[base - 32] if 32 <= base < 127 else 1171


def text_width(text: str, size: int, bold: bool = False) -> float:
    """How wide Kodi draws `text` in Estuary's Noto Sans at `size` px."""
    em = sum(advance(ch) for ch in text) / 2048 * DRAWN
    if bold:
        em += BOLDER * len(text)
    return em * size


def wrap(text: str, size: int, width: int, bold: bool = False) -> list:
    """`text`'s words, line by line, as Kodi wraps them in a column `width` wide."""
    space = text_width(" ", size, bold)
    rows, line, used = [], [], 0.0
    for word in text.split():
        w = text_width(word, size, bold)
        if line and used + space + w > width:
            rows.append(line)
            line, used = [], 0.0
        used += (space if line else 0) + w
        line.append(word)
    if line:
        rows.append(line)
    return rows


def lines(text: str, size: int, width: int, most: int, bold: bool = False) -> int:
    """How many lines `text` takes in a column `width` wide, up to `most`."""
    return min(len(wrap(text or "", size, width, bold)), most)


def clamp(text: str, size: int, width: int, most: int) -> str:
    """`text` cut at a word with "…" where it runs past `most` lines (Kodi's
    text boxes stop at a line without saying more was there)."""
    text = " ".join((text or "").split())
    rows = wrap(text, size, width)
    if len(rows) <= most:
        return text
    last = " ".join(rows[most - 1])
    while last and text_width(last + "…", size) > width:
        last = last.rsplit(" ", 1)[0] if " " in last else last[:-1]
    kept = [" ".join(row) for row in rows[: most - 1]] + [last]
    return " ".join(kept).rstrip(" ,.;:") + "…"


# Work posted to the window's thread (Window.post) is announced by this.
POSTED = "pley.posted"
# The add-on acts as another profile (profiles.SWITCHED).
SWITCHED = profiles.SWITCHED
# Appearance was asked for from the add-on's settings while the window is
# open (plugin.route_appearance).
APPEARANCE = "pley.appearance"


class Monitor(xbmc.Monitor):
    """Hears the service say what the server changed, and the window's own
    threads hand it work: Kodi calls this on the window's thread."""

    def __init__(self, window):
        super().__init__()
        self.window = window

    def onNotification(self, sender, method, data):
        if sender != kodi.ADDON_ID:
            return
        if method.endswith(POSTED):
            self.window.run_posted()
        elif method.endswith(kodi.LANGUAGE_CHANGED):
            self.window.relanguage()
        elif method.endswith(SWITCHED):
            # Switched from the add-on's settings, over the window, or by
            # the service for a cast from another profile's remote.
            with self.window.lock:
                if not self.window.closing:
                    self.window.switched()
        elif method.endswith(APPEARANCE):
            # Appearance, from the add-on's settings over the window.
            with self.window.lock:
                win = self.window
                if win.closing or win.screen is None or not (win.me or {}).get("id"):
                    return
                if isinstance(win.screen, Profiles) and win.screen.gate:
                    # Over "Who's watching?" as Kodi starts, whose PIN it
                    # mustn't go past: once it is answered (Profiles.done).
                    win.first = "appearance"
                else:
                    win.appearance()
        elif method.endswith("changed"):
            self.window.changed()

    def onSettingsChanged(self):
        # Saved in the add-on's settings, which the rail's Settings opens
        # over the window: Home follows its banner setting.
        self.window.settings_changed()


class Session:
    """The server, through the service's proxy, and the details asked of it."""

    def __init__(self, base: str):
        self.base = base
        self.client = api.Client(base, kodi.user_agent(), timeout=60, local=True)
        self.details = {}
        self.lock = threading.Lock()

    def get(self, path: str, **query):
        return self.client.get(path, **query)

    def detail(self, item_id: int, fresh: bool = False) -> dict:
        with self.lock:
            found = None if fresh else self.details.get(item_id)
        if found is None:
            found = self.client.get("/api/items/%d" % item_id)
            with self.lock:
                if len(self.details) > 80:
                    self.details.clear()
                self.details[item_id] = found
        return found

    def cached(self, item_id: int):
        with self.lock:
            return self.details.get(item_id)

    def forget(self) -> None:
        with self.lock:
            self.details.clear()


class Window(xbmcgui.WindowXML):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.session = None
        self.plugin = None
        self.lock = threading.RLock()
        self.controls = {}
        self.stack = []
        self.screen = None
        self.ready = False
        self.libraries = []
        self.me = {}
        # The language the pages were drawn in.
        self.language = None
        # The household's profiles (None: this sign-in can't switch).
        self.household = []
        # GET /api/live: whether the rail has Live TV (livetv.shown).
        self.live = {}
        # The libraries' Top Rated that Home's banner draws on, as last heard,
        # so Home shows the same mix again at once while it asks again.
        self.top_rated = []
        # Kodi's id for this window, to tell whether it is on top.
        self.window_id = None
        self.rest_token = 0
        self.rest_timer = None
        self.toast_timer = None
        self.posted = []
        self.posted_lock = threading.Lock()
        self.owner = {}
        self.monitor = None
        self.closing = False
        self.focus = None
        # What to do once the window is closed: "choose_server", "sign_in";
        # "listing": open the plugin's listing at self.listing.
        self.after = None
        self.listing = None
        # The profile's theme and accent on this Kodi (themes.py).
        self.pick = (themes.MIDNIGHT, "")
        # A page to open over Home as the window starts ("appearance").
        self.first = None

    # ------------------------------------------------------------ controls

    def c(self, control_id: int):
        """A control, its Python object kept (Kodi makes a new one each ask)."""
        found = self.controls.get(control_id)
        if found is None:
            found = self.controls[control_id] = self.getControl(control_id)
        return found

    def visible(self, control_id: int, shown: bool) -> None:
        self.c(control_id).setVisible(shown)

    def put(self, control_id: int, text: str) -> None:
        self.c(control_id).setLabel(text or "")

    def place(self, control_id: int, x: int, y: int) -> None:
        self.c(control_id).setPosition(int(x), int(y))

    def text(self, control_id: int, text: str) -> None:
        box = self.c(control_id)
        box.reset()
        box.setText(text or "")

    def meta(self, line: int, parts: list) -> None:
        """Fills a metadata line with `parts`: ("text"|"lead"|"rating"|"badge"|
        "quality", text). Quality badges sit together, without dots."""
        for i in range(L.META_PIECES):
            dot, star, text, badge = L.meta_piece(line, i)
            if i < len(parts):
                kind, value = parts[i]
                together = kind == "quality" and parts[i - 1][0] == "quality"
                self.visible(dot, i > 0 and not together)
                self.visible(star, kind == "rating")
                if kind in ("badge", "quality"):
                    self.visible(text, False)
                    self.put(badge, value)
                    self.visible(badge, True)
                else:
                    self.put(text, color(value, themes.color("fg")) if kind in ("lead", "rating") else value)
                    self.visible(text, True)
                    self.visible(badge, False)
            else:
                for c in (dot, star, text, badge):
                    self.visible(c, False)

    def prop(self, name: str, value: str) -> None:
        self.setProperty(name, value or "")

    # ----------------------------------------------------------- lifecycle

    def wait_for_kodi(self) -> None:
        """Waits for Kodi's main thread. Back from a video it is still
        closing it, and can be waiting for an answer of the service's proxy.
        A control's setVisible or setPosition waits for that thread with
        Python's lock held, so the proxy couldn't answer and Kodi stood still
        for up to a minute. This waits for it first, without the lock."""
        xbmc.getCondVisibility("true")

    def onInit(self) -> None:
        self.wait_for_kodi()
        with self.lock:
            self.window_id = xbmcgui.getCurrentWindowId()
            if self.ready:
                # Back from playing, or a dialog: what changed shows.
                if self.screen is not None:
                    try:
                        self.screen.resume()
                    except api.ApiError as e:
                        # The page stays as it was; the next change shows.
                        kodi.log("back on %s: %s" % (self.screen.name, e.message), xbmc.LOGWARNING)
                return
            self.ready = True
            kodi.set_property(UI, "1")
            self.monitor = Monitor(self)
            started = time.perf_counter()
            # What the server knows of this network, kept by the proxy by the
            # time something is played (playback.starting_ceiling).
            threading.Thread(target=playback.look_ahead, args=(self.session.client,), daemon=True).start()
            self.start()
            kodi.log("Pley's window ready in %d ms" % ((time.perf_counter() - started) * 1000))

    def start(self) -> None:
        try:
            self.me, self.libraries, self.household, self.live = api.together(
                lambda: self.session.get("/api/auth/me"),
                lambda: self.session.get("/api/libraries"),
                lambda: profiles.household(self.session.client),
                lambda: livetv.summary(self.session.client),
            )
        except api.ApiError as e:
            return self.failed(e, Home(self))
        self.heard(self.me)
        self.setup_rail()
        if profiles.asks_at_start(self.household, self.me, bool(kodi.get_property(profiles.GATE))):
            # A household's Kodi asks who is watching as it starts when the
            # profile in use has a PIN, as the TV apps do: once each time
            # Kodi starts.
            return self.go(Profiles(self, self.household, gate=True))
        self.go(Home(self))
        if self.first == "appearance":
            self.open(Appearance(self))
        self.first = None

    def switched(self) -> None:
        """Acting as another profile: the rail and Home are its own."""
        self.session.forget()
        self.top_rated = []
        try:
            # Live TV may not be open to this profile (an age limit).
            self.me, self.libraries, self.live = api.together(
                lambda: self.session.get("/api/auth/me"),
                lambda: self.session.get("/api/libraries"),
                lambda: livetv.summary(self.session.client),
            )
        except api.ApiError as e:
            return self.failed(e, Home(self))
        self.heard(self.me)
        self.setup_rail()
        self.go(Home(self))

    def heard(self, me: dict) -> None:
        """The profile as the server says it now: its own language and its
        theme show, from the pages drawn next."""
        kodi.heard_account(me)
        kodi.follow_language()
        self.language = kodi.language()
        self.pick = themes.pick_of(*self.profile_key(me))

    def profile_key(self, me=None) -> tuple:
        """The server and the profile (`me`, else the one signed in) a theme
        is kept for on this Kodi."""
        return kodi.setting("server_id") or kodi.setting("server_url"), (me or self.me or {}).get("id") or ""

    def style(self, screen) -> None:
        """Draws the window in the profile's pick, or in Midnight outside a
        profile: "Who's watching?", and before the server said who is
        signed in (a start that couldn't reach it)."""
        outside = isinstance(screen, Profiles) or not (self.me or {}).get("id")
        wanted = (themes.MIDNIGHT, "") if outside else self.pick
        if themes.shown() != wanted:
            themes.show(*wanted)

    def choose_style(self, theme: str, accent: str) -> None:
        """A pick on Appearance: kept for the profile on this Kodi, and shown
        at once."""
        themes.keep(*self.profile_key(), theme, accent)
        self.pick = themes.theme_shown(theme), themes.accent_shown(accent)

    def relanguage(self) -> None:
        """The language shown changed (the profile's, the add-on's setting):
        the page is drawn again in it, and the server's rows are asked for
        again, as it writes their titles."""
        with self.lock:
            if self.closing or self.screen is None:
                return
            kodi.forget_language()
            if kodi.language() == self.language:
                return
            self.language = kodi.language()
        self.changed()

    def close(self) -> None:
        self.closing = True
        for timer in (self.rest_timer, self.toast_timer):
            if timer is not None:
                timer.cancel()
        kodi.clear_property(UI)
        kodi.clear_property(profiles.PICKING)
        super().close()

    def changed(self) -> None:
        """The server said something changed (the watch state, My List, a
        library, Live TV's channels): the screen shows it."""
        with self.lock:
            if self.closing or self.screen is None:
                return
            self.session.forget()
            rail = self.getFocusId() if self.focus_in_rail() else None
            try:
                # A library added, renamed, moved (on any of the profile's devices) or scanned,
                # or Live TV set up or emptied.
                libraries, live = api.together(
                    lambda: self.session.get("/api/libraries"),
                    lambda: livetv.summary(self.session.client),
                )
                self.wait_for_kodi()
                self.take_libraries(libraries, live)
                self.follow_live()
                self.screen.refresh()
            except api.ApiError as e:
                kodi.log("refreshing %s: %s" % (self.screen.name, e.message), xbmc.LOGWARNING)
            if rail is not None and self.getFocusId() != rail:
                # Someone in the rail stays there, whatever the page redrew.
                self.setFocusId(rail)

    def follow_live(self) -> None:
        """Live TV's pages as its channels or its recordings go. The last
        recording gone, Recordings, and a show's page over it, give way to
        the Live TV they were opened from, on the category it was left on;
        opened without channels, to the notice that there are none. The
        channels gone while recordings stay, Recordings takes their place."""
        views = livetv.views(self.live)
        if "recordings" not in views:
            gone = (Recordings, RecordedShow)
        elif views == ["recordings"]:
            gone = (Live,)
        else:
            return
        pages = self.stack + [self.screen]
        at = next((i for i, screen in enumerate(pages) if isinstance(screen, gone)), None)
        if at is None:
            return
        pages = [screen for screen in pages if not isinstance(screen, gone)]
        if not any(isinstance(screen, (Live, Recordings)) for screen in pages):
            live = Live(self)
            if views:
                live.load()
            pages.insert(at, live.instead())
        self.stack = pages[:-1]
        if pages[-1] is not self.screen:
            self.screen.leave()
            self.screen = pages[-1]
            self.show(self.screen, back=True)

    def settings_changed(self) -> None:
        """The add-on's settings were saved: Home shows its banner, or not, as
        they now say (once it is on top again, when a page covers it)."""
        with self.lock:
            if self.closing or not isinstance(self.screen, Home):
                return
            try:
                self.screen.follow_setting()
            except api.ApiError as e:
                kodi.log("Home after the settings: %s" % e.message, xbmc.LOGWARNING)

    def in_front(self) -> bool:
        """Whether this window is on top, with no dialog over it: Home's
        banner turns only while it is seen."""
        return xbmcgui.getCurrentWindowId() == self.window_id and xbmcgui.getCurrentWindowDialogId() == NO_DIALOG

    # ---------------------------------------------------------- navigation

    def go(self, screen) -> None:
        """Opens a page of the rail's: what was open goes."""
        self.stack = []
        self.screen = None
        self.open(screen)

    def open(self, screen) -> None:
        """Opens `screen` over the one showing."""
        try:
            screen.load()
        except api.ApiError as e:
            return self.failed(e, screen)
        self.wait_for_kodi()
        instead = screen.instead()
        if instead is not None:
            self.stack = []
            self.screen = None
            screen = instead
        if self.screen is not None:
            self.screen.leave()
            self.stack.append(self.screen)
        self.screen = screen
        self.show(screen)

    def show(self, screen, back: bool = False) -> None:
        if isinstance(screen, Profiles) and screen.gate:
            kodi.set_property(profiles.PICKING, "1")
        else:
            kodi.clear_property(profiles.PICKING)
        self.style(screen)
        for name, group in L.SCREENS.items():
            if name != screen.name:
                self.visible(group, False)
        self.prop("pley.screen", screen.name)
        self.visible(L.SCREENS[screen.name], True)
        self.prop("pley.rail", screen.rail or (self.stack[0].rail if self.stack else "home"))
        self.prop("pley.backdrop.on", "1" if screen.backdrop else "")
        if not screen.backdrop:
            self.prop("pley.backdrop", "")
        # A page drawn in another theme draws again: some of its words carry
        # their colors ([COLOR]).
        filled = self.owner.get(screen.name) is screen and screen.drawn_in == themes.shown()
        self.owner[screen.name] = screen
        screen.drawn_in = themes.shown()
        screen.show(back and filled)

    def back(self) -> None:
        if self.screen is not None and self.screen.back():
            return
        if self.stack:
            self.screen.leave()
            self.screen = self.stack.pop()
            self.show(self.screen, back=True)
            return
        if self.focus_in_rail():
            self.close()
        else:
            self.focus_rail()

    def failed(self, error: api.ApiError, screen) -> None:
        """What a page says when the server didn't answer it (or another
        device did)."""
        if error.code in ("unreachable", "another_device"):
            name = kodi.setting("server_name") or kodi.setting("server_url")
            title = T("cant_reach" if error.code == "unreachable" else error.code) % name
            notice = Notice(self, title, T("cant_reach_hint"), retry=screen)
        elif error.code == "signed_out":
            notice = Notice(self, T("signed_out"), "", retry=screen, sign_in=True)
        else:
            notice = Notice(self, T("page_failed") if not isinstance(screen, Home) else T("home_failed"), error.message, retry=screen)
        if self.screen is None or isinstance(screen, Home):
            self.stack = []
            self.screen = None
        self.open(notice)

    # ---------------------------------------------------------------- rail

    def setup_rail(self) -> None:
        name = self.me.get("name") or self.me.get("username") or ""
        self.prop("pley.avatar.name", name)
        self.prop("pley.avatar.server", kodi.setting("server_name") or "")
        # The profile's own colors, the same in every theme.
        circle, initial, ink = themes.avatar(name, self.me.get("avatar_color"))
        self.c(L.RAIL_COLOR).setColorDiffuse(circle)
        self.c(L.RAIL_INITIAL).setLabel(initial, textColor=ink)
        # None: the initial shows (another profile's picture mustn't stay).
        self.prop("pley.avatar.picture", image(self.session.base, self.me.get("avatar_url"), 128))
        live = livetv.shown(self.live)
        shown = rail_shown(len(self.libraries), live)
        for i, entry in enumerate(L.RAIL_LIBRARIES):
            if i < shown:
                library = self.libraries[i]
                icon = LIBRARY_ICONS.get(library_kind(library), "icon-folder.png")
                for control in L.rail_icons(entry):
                    self.c(control).setImage(icon, False)
                for control in L.rail_labels(entry):
                    self.put(control, library.get("name"))
            self.visible(L.rail_group(entry), i < shown)
        entries = rail_entries(len(self.libraries), live)
        self.visible(L.rail_group(L.RAIL_LIVE), L.RAIL_LIVE in entries)
        self.visible(L.rail_group(L.RAIL_ALL_LIBRARIES), L.RAIL_ALL_LIBRARIES in entries)
        self.visible(L.rail_group(L.RAIL_COLLECTIONS), L.RAIL_COLLECTIONS in entries)
        pitch = L.rail_pitch(len(entries))
        for at, entry in enumerate(entries):
            self.place_rail_entry(entry, L.RAIL_TOP + at * pitch, pitch)
        # Settings stays at the foot, its pill as tall as the others'.
        self.place_rail_entry(L.RAIL_SETTINGS, L.RAIL_SETTINGS_Y, pitch)

    def place_rail_entry(self, entry: int, y: int, pitch: int) -> None:
        """An entry's group centered on `y`, its pills as tall as `pitch`
        leaves room for (the icon and name stay centered in the group)."""
        self.place(L.rail_group(entry), 0, y - L.RAIL_ROW // 2)
        row = L.rail_row(pitch)
        for control in (entry, L.rail_pill(entry)):
            self.place(control, 8, (L.RAIL_ROW - row) // 2)
            self.c(control).setHeight(row)

    def focus_in_rail(self) -> bool:
        return self.getFocusId() in L.RAIL_ENTRIES

    def focus_rail(self) -> None:
        """To the rail's current entry (D-pad rule 3)."""
        self.setFocusId(self.rail_entry(self.getProperty("pley.rail")))

    def rail_entry(self, key: str) -> int:
        if key.startswith("lib") and key[3:].isdigit():
            entry = L.RAIL_LIBRARIES[int(key[3:])] if int(key[3:]) < len(L.RAIL_LIBRARIES) else L.RAIL_HOME
        else:
            entry = {
                "profile": L.RAIL_AVATAR,
                "search": L.RAIL_SEARCH,
                "live": L.RAIL_LIVE,
                "libraries": L.RAIL_ALL_LIBRARIES,
                "playlists": L.RAIL_PLAYLISTS,
                "collections": L.RAIL_COLLECTIONS,
                "settings": L.RAIL_SETTINGS,
            }.get(key, L.RAIL_HOME)
        # Collections or Libraries as the page's, while the rail shows the other: Home.
        shown = rail_entries(len(self.libraries), livetv.shown(self.live)) + [L.RAIL_AVATAR, L.RAIL_SETTINGS]
        return entry if entry in shown else L.RAIL_HOME

    def rail_click(self, control_id: int) -> None:
        if control_id == L.RAIL_AVATAR:
            return self.account()
        if control_id == L.RAIL_SETTINGS:
            kodi.addon().openSettings()
            return
        if control_id == L.RAIL_SEARCH:
            return self.go(Search(self))
        if control_id == L.RAIL_HOME:
            return self.go(Home(self))
        if control_id == L.RAIL_LIVE:
            return self.go(Live(self))
        if control_id == L.RAIL_ALL_LIBRARIES:
            return self.go(Libraries(self))
        if control_id == L.RAIL_PLAYLISTS:
            return self.go(Grid.playlists(self))
        if control_id == L.RAIL_COLLECTIONS:
            return self.go(Grid.collections(self))
        if control_id in L.RAIL_LIBRARIES:
            i = L.RAIL_LIBRARIES.index(control_id)
            if i < len(self.libraries):
                self.go(Library(self, self.libraries[i], "lib%d" % i))

    def account(self) -> None:
        actions = []
        s = self.requests_summary()
        if requests.discovers(s):
            # Kodi's own lists (asking.py), with the window closed.
            actions.append((T("discover"), lambda: self.leave_for_listing(route="discover")))
        if requests.lists(s):
            actions.append((requests.entry_label(s, T), lambda: self.leave_for_listing(route="requests")))
        if self.household is None:
            # Signed in before the add-on asked for `profiles`.
            actions.append((T("switch_profile"), self.sign_in_to_switch))
        elif len(self.household) > 1:
            actions.append((T("switch_profile"), self.switch_profile))
        actions.append((T("choose_server"), lambda: self.leave_for("choose_server")))
        actions.append((T("tracks"), self.track_defaults))
        actions.append((T("profile_language"), self.profile_language))
        actions.append((T("appearance"), self.appearance))
        if len(self.libraries) > 1:
            actions.append((T("sort_libraries"), self.sort_libraries))
        actions.append((T("sign_out"), self.sign_out))
        chosen = xbmcgui.Dialog().contextmenu([name for name, _ in actions])
        if chosen >= 0:
            actions[chosen][1]()

    def appearance(self) -> None:
        """Appearance, over the page (Settings → Appearance on the other
        TVs): the profile's theme and accent on this Kodi."""
        if isinstance(self.screen, Appearance):
            return self.setFocusId(L.APPEARANCE_THEMES)
        self.open(Appearance(self))

    def switch_profile(self) -> None:
        """"Who's watching?", the household as it is now."""
        try:
            found = profiles.household(self.session.client)
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)
        if found is None:
            return self.sign_in_to_switch()
        self.household = found
        self.open(Profiles(self, found))

    def sign_in_to_switch(self) -> None:
        """This sign-in can't switch profiles: signing in again with a code
        allows it."""
        if xbmcgui.Dialog().yesno(T("switch_profile"), T("cant_switch"), nolabel=T("cancel"), yeslabel=T("sign_in")):
            self.leave_for("sign_in")

    def sign_out(self) -> None:
        """Sign out, once the person says so: the window closes first."""
        if kodi.ask_sign_out():
            self.leave_for("sign_out")

    def track_defaults(self) -> None:
        """Audio and subtitles: the profile's defaults for titles it hasn't
        picked tracks for (the TV apps' rows in Settings)."""
        try:
            me = self.session.get("/api/auth/me")
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)

        def select(heading, labels, preselect):
            return xbmcgui.Dialog().select(heading, labels, preselect=preselect)

        def say(words, error):
            self.toast(words, 6 if error else 3.5)

        self.me = tracks.edit_defaults(self.session.client, me, select, say, T, api.ApiError)

    def profile_language(self) -> None:
        """The profile's own language, on all its devices (this device's on a
        server from before languages): the pages show it once it is kept."""
        try:
            me = self.session.get("/api/auth/me")
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)

        def select(heading, labels, preselect):
            return xbmcgui.Dialog().select(heading, labels, preselect=preselect)

        def say(words, error):
            self.toast(words, 6 if error else 3.5)

        found = language.choose(self.session.client, me, select, say)
        if found is not None:
            self.me = found
            self.relanguage()

    # ---------------------------------------------- the libraries' order

    def sort_libraries(self) -> None:
        """Sort libraries (the Android TV app's, in Settings): a library,
        then where it goes; each move is saved at once, for the profile on
        all its devices."""
        while True:
            names = [lib.get("name") or "" for lib in self.libraries]
            chosen = xbmcgui.Dialog().select(T("sort_libraries"), names + [T("server_order")])
            if chosen < 0:
                return
            if chosen == len(names):
                return self.use_server_order()
            moving = self.libraries[chosen]
            others = [lib for lib in self.libraries if lib is not moving]
            places = [T("first")] + [T("after") % (lib.get("name") or "") for lib in others]
            to = xbmcgui.Dialog().select(names[chosen], places, preselect=chosen)
            if to < 0 or to == chosen:
                continue
            ids = [lib["id"] for lib in others]
            ids.insert(to, moving["id"])
            if not self.save_order(ids):
                return

    def library_menu(self, control_id: int) -> None:
        """A rail library's menu: Move up, Move down, the server's order."""
        i = L.RAIL_LIBRARIES.index(control_id)
        if i >= len(self.libraries) or len(self.libraries) < 2:
            return
        ids = [lib["id"] for lib in self.libraries]
        actions = []
        if i > 0:
            actions.append((T("move_up"), i - 1))
        if i + 1 < len(ids):
            actions.append((T("move_down"), i + 1))
        actions.append((T("server_order"), None))
        chosen = xbmcgui.Dialog().contextmenu([name for name, _ in actions])
        if chosen < 0:
            return
        to = actions[chosen][1]
        if to is None:
            return self.use_server_order()
        ids.insert(to, ids.pop(i))
        if self.save_order(ids):
            # Moved past the libraries the rail lists, it is on the Libraries page.
            shown = rail_shown(len(self.libraries), livetv.shown(self.live))
            self.setFocusId(L.RAIL_LIBRARIES[to] if to < shown else L.RAIL_ALL_LIBRARIES)

    def save_order(self, ids: list) -> bool:
        """The profile's own order (PUT /api/me/libraries/order): whether it
        was saved."""
        return self.reorder(lambda: self.session.client.put("/api/me/libraries/order", {"ids": ids}))

    def use_server_order(self) -> bool:
        return self.reorder(lambda: self.session.client.delete("/api/me/libraries/order"))

    def reorder(self, change) -> bool:
        try:
            libraries = change()
        except api.ApiError as e:
            # A server from before libraries had an order of the profile's own.
            self.toast(T("sort_needs_newer_server") if e.status in (404, 405) else T("server_error") % e.message, 6)
            if e.status == 409:
                # A library came or went since they were listed: the rail as they are now.
                try:
                    self.place_libraries(self.session.get("/api/libraries"))
                except api.ApiError:
                    pass
            return False
        self.place_libraries(libraries)
        if isinstance(self.screen, (Home, Libraries)):
            # Home's rows and the Libraries page follow the libraries' order.
            self.screen.refresh()
        return True

    def take_libraries(self, libraries: list, live: dict = None) -> None:
        """The libraries as the server lists them now, and Live TV's summary
        when it was asked for too: the rail redrawn if what it shows of them
        changed (the rest is the Libraries page's)."""
        was_live = livetv.shown(self.live)
        if live is not None:
            self.live = live
        redraw = [rail_view(lib) for lib in libraries] != [rail_view(lib) for lib in self.libraries]
        if redraw or livetv.shown(self.live) != was_live:
            self.place_libraries(libraries)
        else:
            self.libraries = libraries

    def place_libraries(self, libraries: list) -> None:
        """The rail in the libraries' order, its mark staying on the library
        open."""
        self.libraries = libraries
        self.setup_rail()
        for screen in self.stack + ([self.screen] if self.screen is not None else []):
            if isinstance(screen, Library) and (screen.rail or "").startswith("lib"):
                screen.rail = library_rail(libraries, screen.library["id"], livetv.shown(self.live))
        if self.screen is not None:
            self.prop("pley.rail", self.screen.rail or (self.stack[0].rail if self.stack else "home"))

    def leave_for(self, after: str) -> None:
        """Closes the window, and does `after` (run())."""
        self.after = after
        self.close()

    def leave_for_listing(self, **params) -> None:
        """Closes the window for one of the plugin's listings, in Kodi's own
        window (Discover, the requests)."""
        self.listing = plugin_url(**params)
        self.leave_for("listing")

    def requests_summary(self, ask: bool = True):
        """The requests' summary as the service keeps it (news.py), asked of
        the server (`ask`) only while it has none: {"enabled": false} where
        requests are off, None where it can't be read."""
        try:
            found = json.loads(kodi.get_property(requests.SUMMARY) or "null")
        except ValueError:
            found = None
        if isinstance(found, dict) or not ask:
            return found if isinstance(found, dict) else None
        try:
            found = requests.summary(self.session.client) or {"enabled": False}
        except api.ApiError as e:
            kodi.log("requests' summary: %s %s" % (e.code, e.message), xbmc.LOGWARNING)
            return None
        kodi.set_property(requests.SUMMARY, json.dumps(found))
        return found

    # -------------------------------------------------------------- events

    def onAction(self, action) -> None:
        with self.lock:
            if self.closing:
                return
            code = action.getId()
            if self.screen is not None:
                self.screen.pressed()
            if code in BACK:
                return self.back()
            focus = self.getFocusId()
            if code in (CONTEXT_MENU, MENU) and focus in L.RAIL_LIBRARIES:
                return self.library_menu(focus)
            if code in (CONTEXT_MENU, MENU) and self.screen is not None:
                return self.screen.menu(focus)
            if code == SHOW_INFO and self.screen is not None and focus not in L.RAIL_ENTRIES:
                return self.screen.info(focus)
            if code in NUMBERS and self.screen is not None and focus not in L.RAIL_ENTRIES:
                return self.screen.number(code - NUMBERS[0])
            if code in MOVES and self.screen is not None:
                if focus in L.RAIL_ENTRIES:
                    if code == RIGHT:
                        self.screen.enter()
                    return
                self.screen.moved(focus, code)

    def onClick(self, control_id: int) -> None:
        with self.lock:
            if self.closing:
                return
            if control_id in L.RAIL_ENTRIES:
                return self.rail_click(control_id)
            if self.screen is not None:
                self.screen.click(control_id)

    def onFocus(self, control_id: int) -> None:
        # Back from a video, Kodi says where focus is before onInit, and a
        # page with rows places them then.
        self.wait_for_kodi()
        with self.lock:
            previous, self.focus = self.focus, control_id
            if self.closing or self.screen is None:
                return
            if control_id in L.RAIL_ENTRIES:
                current = self.rail_entry(self.getProperty("pley.rail"))
                if previous not in L.RAIL_ENTRIES and control_id != current:
                    # Into the rail from the page: to the page's entry.
                    self.setFocusId(current)
                return
            self.screen.focused(control_id)

    # ---------------------------------------------------- rest and toasts

    def post(self, work) -> None:
        """Runs `work` on the window's thread, soon: what other threads
        (timers, answers from the server) change on screen goes through here,
        as Kodi's controls are changed partly at once and partly by messages
        to its GUI thread, which threads racing each other could reorder."""
        with self.posted_lock:
            self.posted.append(work)
        xbmc.executebuiltin("NotifyAll(%s,%s)" % (kodi.ADDON_ID, POSTED))

    def run_posted(self) -> None:
        with self.posted_lock:
            work, self.posted = self.posted, []
        with self.lock:
            for job in work:
                if self.closing:
                    return
                try:
                    job()
                except api.ApiError as e:
                    kodi.log("posted work: %s" % e.message, xbmc.LOGWARNING)

    def rest(self, then) -> None:
        """Calls `then` once focus rested REST seconds where it is now."""
        self.rest_token += 1
        token = self.rest_token
        if self.rest_timer is not None:
            self.rest_timer.cancel()

        def fire():
            if token == self.rest_token and not self.closing:
                self.post(lambda: token == self.rest_token and then())

        self.rest_timer = threading.Timer(REST, fire)
        self.rest_timer.daemon = True
        self.rest_timer.start()

    def later(self, work, then, failed=None) -> None:
        """Runs `work` away from the window's thread, then `then(answer)`
        on it (not once it closed); `failed()` there when the server
        refused or didn't answer."""

        def run():
            try:
                answer = work()
            except api.ApiError as e:
                kodi.log("in the background: %s" % e.message, xbmc.LOGWARNING)
                if failed is not None:
                    self.post(failed)
                return
            self.post(lambda: then(answer))

        threading.Thread(target=run, daemon=True).start()

    def toast(self, text: str, seconds: float = 3.5) -> None:
        self.put(L.TOAST_LABEL, text)
        self.prop("pley.toast", "1")
        if self.toast_timer is not None:
            self.toast_timer.cancel()
        self.toast_timer = threading.Timer(seconds, lambda: self.post(lambda: self.prop("pley.toast", "")))
        self.toast_timer.daemon = True
        self.toast_timer.start()

    # ---------------------------------------------------------- things to do

    def play(self, item: dict, from_start: bool = False) -> None:
        """Plays `item` (a show or season: the episode to watch next; an
        artist or album: its tracks; an audiobook: its parts, from where
        the profile is in it)."""
        if item.get("kind") in MUSIC_PAGES:
            return self.play_music(item)
        if item.get("kind") in tiles.BOOKS:
            return self.play_book(item, from_start)
        try:
            if item.get("kind") in ("show", "season"):
                found = self.session.get("/api/items/%d/on-deck" % item["id"]).get("item")
                if not found:
                    return self.toast(T("nothing_found"))
                item = found
            start = 0 if from_start else (words.state(item).get("position_ms") or 0) if words.in_progress(item) else 0
            li = playback.prepare(
                self.session.client, self.session.base, item["id"], start, self.session.cached(item["id"]), kind=item.get("kind")
            )
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)
        if start:
            li.setProperty("StartOffset", "%.3f" % (start / 1000.0))
        xbmc.Player().play(li.getPath(), li)

    def play_music(self, item: dict, at: int = 0, shuffle: bool = False, tracks=None) -> None:
        """An artist's or album's tracks in Kodi's music playlist, from
        track `at` (the web's audio queue). Kodi asks the plugin's play
        route for each as it comes to it, so each is reported as it plays."""
        try:
            if tracks is None:
                tracks = music_tracks(self.session, item)
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)
        if not tracks:
            return self.toast(T("no_tracks"))
        queue, at = playback.queue(self.session.base, tracks, at, shuffle)
        xbmc.Player().play(queue, startpos=at)

    def play_book(self, item: dict, from_start: bool = False) -> None:
        """An audiobook in Kodi's music playlist, its parts in order, from
        where the profile is in it on any device, asked of the server now
        (playback.book_queue); `from_start`: from its first part's start."""
        try:
            parts, at, start = playback.book_queue(self.session, item, from_start)
        except api.ApiError as e:
            return self.toast(T("server_error") % e.message, 6)
        self.play_parts(parts, at, start)

    def play_parts(self, parts: list, at: int, start_ms: int) -> None:
        """A book's `parts` from part `at`, `start_ms` into it."""
        if not parts:
            return self.toast(T("book_nothing_to_play"))
        playback.play_book(self.session.base, parts, at, start_ms, xbmc.Player())

    def set_watched(self, item: dict, watched: bool) -> None:
        self.session.client.post("/api/items/%d/%s" % (item["id"], "watched" if watched else "unwatched"))
        self.changed()

    def set_listed(self, item: dict, listed: bool) -> None:
        path = "/api/watchlist/%d" % item["id"]
        if listed:
            self.session.client.put(path)
        else:
            self.session.client.delete(path)
        self.changed()

    def tile_menu(self, item: dict, continue_watching: bool = False, extra=()) -> None:
        """A tile's actions (TvItemActionsScreen), in Kodi's context menu;
        then the page's own (`extra`: a playlist's)."""
        kind = item.get("kind")
        actions = []
        if kind in ("movie", "show", "season", "episode", "extra"):
            watched = words.state(item).get("watched")
            actions.append((T("mark_unwatched") if watched else T("mark_watched"), lambda: self.set_watched(item, not watched)))
        if kind in ("movie", "show"):
            try:
                listed = self.session.detail(item["id"]).get("in_watchlist")
            except api.ApiError:
                listed = False
            actions.append((T("remove_from_list") if listed else T("add_to_list"), lambda: self.set_listed(item, not listed)))
        if kind in PLAYLIST_KINDS:
            actions.append((T("add_to_playlist"), lambda: self.add_to_playlist(item)))
        if continue_watching:
            actions.append((T("remove_from_continue"), lambda: self.forget_progress(item)))
        if kind == "episode" and item.get("grandparent_id"):
            actions.append((T("go_to_show"), lambda: self.open(Item(self, item["grandparent_id"]))))
        self.choose(actions + list(extra))

    def choose(self, actions: list) -> None:
        """(name, action) pairs in Kodi's context menu: the one chosen is
        done, and what the server refused said."""
        if not actions:
            return
        chosen = xbmcgui.Dialog().contextmenu([name for name, _ in actions])
        if chosen >= 0:
            try:
                actions[chosen][1]()
            except api.ApiError as e:
                self.toast(T("server_error") % e.message, 6)

    def rename_playlist(self, playlist: dict):
        """Rename playlist: the new title, once saved (None: unchanged)."""
        old = playlist.get("title") or ""
        title = (xbmcgui.Dialog().input(T("rename_playlist"), defaultt=old) or "").strip()
        if not title or title == old:
            return None
        self.session.client.patch("/api/playlists/%d" % playlist["id"], {"title": title})
        return title

    def delete_playlist(self, playlist: dict) -> bool:
        """Delete playlist, once the person says so: whether it went."""
        asked = T("delete_playlist_body") % (playlist.get("title") or "")
        if not xbmcgui.Dialog().yesno(T("delete_playlist_ask"), asked, nolabel=T("cancel"), yeslabel=T("delete")):
            return False
        self.session.client.delete("/api/playlists/%d" % playlist["id"])
        self.toast(T("playlist_deleted"))
        return True

    def forget_progress(self, item: dict) -> None:
        self.session.client.delete("/api/continue-watching/%d" % item["id"])
        self.changed()

    def add_to_playlist(self, item: dict) -> None:
        """Add to playlist (TvAddToPlaylist): into a new playlist named
        here, or one of the profile's of the item's kind (smart ones fill
        themselves)."""
        kind = PLAYLIST_KINDS.get(item.get("kind"), "video")
        playlists = self.session.get("/api/playlists").get("playlists", [])
        mine = [p for p in playlists if not p.get("smart_filter") and p.get("kind", kind) == kind]
        new = T("new_music_playlist" if kind == "audio" else "new_video_playlist")
        entries = [xbmcgui.ListItem(new, offscreen=True)]
        entries += [xbmcgui.ListItem(p.get("title") or "", kodi.count("items", p.get("item_count", 0)), offscreen=True) for p in mine]
        chosen = xbmcgui.Dialog().select(T("add_to_playlist"), entries)
        if chosen < 0:
            return
        if chosen == 0:
            title = xbmcgui.Dialog().input(new).strip()
            if not title:
                return
            self.session.client.post("/api/playlists", {"title": title, "kind": kind, "item_ids": [item["id"]]})
        else:
            playlist = mine[chosen - 1]
            title = playlist.get("title") or ""
            self.session.client.post("/api/playlists/%d/items" % playlist["id"], {"item_ids": [item["id"]]})
        self.toast(T("added_to") % title)

    def open_item(self, item: dict) -> None:
        """What a tile opens: the item's page; a person's, a library's."""
        kind = item.get("kind")
        if kind == "person":
            return self.open(Grid.person(self, item))
        if kind == "seeall" and item.get("collection_ids"):
            # A row of collections: the one, or several of one title merged.
            ids = item["collection_ids"]
            if len(ids) == 1:
                return self.open(Grid.collection(self, {"id": ids[0], "title": item.get("title")}))
            return self.open(Grid.merged(self, ids, item.get("title") or ""))
        if kind == "seeall":
            library = next((lib for lib in self.libraries if lib["id"] == item.get("library_id")), None)
            if library is not None:
                self.open(Library(self, library, None))
            return
        if kind == "extra":
            return self.play(item, from_start=True)
        if kind == "track":
            return self.play(item, from_start=True)
        if kind == "part" and item.get("parent_id"):
            # A book's part: the book's page.
            return self.open(Item(self, item["parent_id"]))
        self.open(Item(self, item["id"], item))


def plugin_url(**params) -> str:
    """One of the plugin's routes: a listing, or an action."""
    return "plugin://%s/?%s" % (kodi.ADDON_ID, urlencode(params))


def run_plugin(**params) -> None:
    """One of the plugin's actions (asking.py's), its dialogs over the
    window; what it did shows once it is done (kodi.refresh_listing)."""
    xbmc.executebuiltin("RunPlugin(%s)" % plugin_url(**params))


def rail_view(library: dict) -> tuple:
    """What the rail shows of a library."""
    return library.get("id"), library.get("name"), library_kind(library)


def rail_shown(libraries: int, live: bool = False) -> int:
    """How many of `libraries` the rail lists: every one while all its
    entries fit over Settings at full height, else as many as fit with
    Libraries and Playlists after them, and never fewer than four (the other
    TV apps' rails scroll to theirs; Kodi's entries have fixed places)."""
    top = 3 if live else 2
    if libraries <= len(L.RAIL_LIBRARIES) and top + libraries + 2 <= L.RAIL_FIT:
        return libraries
    room = min(len(L.RAIL_LIBRARIES), L.RAIL_FIT - top - 2)
    return min(libraries, max(L.RAIL_LEAST_LIBRARIES, room))


def rail_entries(libraries: int, live: bool = False) -> list:
    """The rail's entries from Search down, Settings apart (RailItems.kt):
    Live TV after Home where the server has channels or recordings (the
    web's sidebar), the libraries it lists, and with more, Libraries in
    Collections' place (collections stay on each library's Collections
    tab); without a library, no Collections."""
    shown = rail_shown(libraries, live)
    top = [L.RAIL_SEARCH, L.RAIL_HOME] + ([L.RAIL_LIVE] if live else [])
    if libraries > shown:
        return [*top, *L.RAIL_LIBRARIES[:shown], L.RAIL_ALL_LIBRARIES, L.RAIL_PLAYLISTS]
    return [*top, *L.RAIL_LIBRARIES[:shown], L.RAIL_PLAYLISTS] + ([L.RAIL_COLLECTIONS] if libraries else [])


def library_rail(libraries: list, library_id, live: bool = False) -> str:
    """The rail's entry a library's page marks: its own among those the
    rail lists, else Libraries (Home, once the library has gone)."""
    at = next((i for i, lib in enumerate(libraries) if lib["id"] == library_id), None)
    if at is None:
        return "home"
    return "lib%d" % at if at < rail_shown(len(libraries), live) else "libraries"


def named_tokens(tokens, names: dict) -> list:
    """The tokens of a /filters list there are words for, in the server's
    order: a newer server's others are left out rather than shown as they
    are."""
    return [t for t in tokens if isinstance(t, str) and t in names] if isinstance(tokens, list) else []


# What a library of each kind holds, as kodi.COUNTS names it.
LIBRARY_NOUNS = {"movies": "movies", "shows": "shows", "mixed": "titles", "music": "artists", "audiobooks": "books"}


def library_noun(library: dict) -> str:
    return LIBRARY_NOUNS.get(library_kind(library), "items")


def library_count(library: dict) -> str:
    """How much a library holds: "12 movies", "1 show", "40 artists"."""
    if library.get("item_count") is None:
        return ""
    return kodi.count(library_noun(library), library["item_count"])


# ----------------------------------------------------------------- rows


class Rows:
    """A screen's rows of tiles: slots the skin holds, filled and placed
    here. A row: {"key", "title", "shape", "items", "see_all"}, and "tile"
    (an item's tile) where its tiles aren't the library's, "see_all_label"
    where its last tile says something else (search's Discover row's Try again)."""

    def __init__(self, win: Window, base: int, slots: int, shapes: tuple):
        self.win = win
        self.base = base
        self.slots = slots
        self.shapes = shapes
        self.rows = []

    def fill(self, rows: list) -> None:
        self.rows = rows[: self.slots]
        for i in range(self.slots):
            self.fill_slot(i)

    def append(self, row: dict) -> bool:
        """A row that came after the others (search's Discover row) in the next
        slot, theirs left as they are: False when none is free."""
        if len(self.rows) >= self.slots:
            return False
        self.rows.append(row)
        self.fill_slot(len(self.rows) - 1)
        return True

    def fill_slot(self, i: int) -> None:
        win = self.win
        base = win.session.base
        group = L.slot(self.base, i)
        if i >= len(self.rows):
            win.visible(group, False)
            return
        row = self.rows[i]
        win.put(L.slot_header(self.base, i), row["title"])
        for shape in self.shapes:
            found = win.c(L.slot_list(self.base, i, shape))
            found.reset()
            if shape == row["shape"]:
                if row.get("tile") is not None:
                    items = [row["tile"](item) for item in row["items"]]
                elif shape == "person":
                    items = [tiles.person(base, credit) for credit in row["items"]]
                elif shape == "channel":
                    now = time.time()
                    items = [channel_tile(base, channel, now) for channel in row["items"]]
                else:
                    items = [tiles.tile(base, item, shape) for item in row["items"]]
                if row.get("see_all") is not None:
                    items.append(tiles.see_all(row.get("see_all_label") or T("see_all")))
                found.addItems(items)
                found.setVisible(True)
            else:
                found.setVisible(False)
        win.visible(group, True)

    def place(self, focused, top: int, focused_top: int = L.FOCUSED_ROW_Y) -> None:
        """Places the rows: from `top`, or with row `focused` at
        `focused_top` (under the info block) and the rows above it out of
        sight."""
        y = top if focused is None else focused_top
        for i, row in enumerate(self.rows):
            group = L.slot(self.base, i)
            if focused is not None and i < focused:
                self.win.place(group, 0, -2 * L.HEIGHT)
                continue
            self.win.place(group, 0, y)
            y += L.row_height(L.SHAPES[row["shape"]]) + L.ROW_GAP

    def find(self, control_id: int):
        """(row index, row) of a row list's id, or None."""
        found = L.find_slot(self.base, self.slots, control_id)
        if found is None or found[0] >= len(self.rows):
            return None
        return found[0], self.rows[found[0]]

    def selected(self, control_id: int):
        """(row index, row, item) under focus in a row list, or None. A row's
        "See all" is {"kind": "seeall", "title": the row's, and "library_id"
        or "collection_ids"}."""
        found = self.find(control_id)
        if found is None:
            return None
        i, row = found
        at = self.win.c(control_id).getSelectedPosition()
        if at < 0:
            return None
        if at >= len(row["items"]):
            target = row.get("see_all")
            found = {"kind": "seeall", "title": row["title"]}
            found.update(target if isinstance(target, dict) else {"library_id": target})
            return i, row, found
        return i, row, row["items"][at]

    def focus(self, i: int, at: int = 0) -> None:
        row = self.rows[i]
        list_id = L.slot_list(self.base, i, row["shape"])
        self.win.setFocusId(list_id)
        if at:
            self.win.c(list_id).selectItem(at)


# --------------------------------------------------------------- screens


class Screen:
    """A page of pley's window."""

    name = ""
    rail = None
    backdrop = False

    def __init__(self, win: Window):
        self.win = win
        self.session = win.session
        self.last_focus = None
        # The theme and accent the page was drawn in (Window.show).
        self.drawn_in = None

    def load(self) -> None:
        """Asks the server for what the page shows (may raise ApiError)."""

    def instead(self):
        """A page to show instead of this one, once loaded (None: this one)."""
        return None

    def show(self, filled: bool) -> None:
        """Draws the page; `filled`: its controls still hold it (Back)."""

    def leave(self) -> None:
        self.last_focus = self.win.getFocusId()

    def resume(self) -> None:
        """The window shows again (after playing): what changed shows."""
        self.refresh()

    def load_again(self) -> None:
        """Loads the page to draw it again, once Kodi is free: while the
        server is asked, Kodi can begin closing a video (Back, and Stop
        right after), and the first control would stop both
        (Window.wait_for_kodi). A close that begins in the few milliseconds
        between that wait and the first control still does."""
        self.load()
        self.win.wait_for_kodi()

    def refresh(self) -> None:
        """What the page shows changed on the server."""

    def back(self) -> bool:
        return False

    def enter(self) -> None:
        """Right from the rail: back to where focus was on the page."""
        self.win.setFocusId(self.last_focus or self.first())

    def first(self) -> int:
        return 0

    def focused(self, control_id: int) -> None:
        pass

    def moved(self, control_id: int, action: int) -> None:
        pass

    def click(self, control_id: int) -> None:
        pass

    def menu(self, control_id: int) -> None:
        pass

    def info(self, control_id: int) -> None:
        """The remote's Info key."""

    def number(self, digit: int) -> None:
        """A number key."""

    def pressed(self) -> None:
        """Any key, before the window acts on it."""


def hero_lines(win: Window, ids: dict, info: dict, gaps: dict, title_top=None, buttons_at=None) -> int:
    """Places a hero's pieces down its column as the Android app stacks
    them (a missing one closes its gap), and returns the buttons' top.
    `ids`/`gaps`: by piece; `info`: the texts. `title_top`: the title
    starts there and grows down, under a label, rather than sitting on the
    foot of its box; `buttons_at`: the buttons stay there, the summary
    giving up lines to leave them room."""
    title = info.get("title") or ""
    count = lines(title, 60, L.TEXT_WIDTH, 2, bold=True)
    if title_top is None:
        # The title sits on the foot of its box, which ends at 248.
        win.place(ids["title"], L.GUTTER, 248 - max(count, 1) * 82)
        y = 248
    else:
        win.place(ids["title"], L.GUTTER, title_top)
        y = title_top + max(count, 1) * 82
    win.put(ids["title"], title)
    for piece in ("context", "meta", "left", "bar", "genres", "summary", "credits"):
        if piece not in ids:
            continue
        value = info.get(piece)
        if piece == "bar":
            # How much of a book is heard, 0 to 1 (None: no bar).
            win.visible(ids[piece], value is not None)
            if value is not None:
                y += gaps[piece]
                win.place(ids[piece], L.GUTTER, y)
                win.c(ids[piece]).setPercent(value * 100.0)
                y += 8
            continue
        shown = bool(value)
        if piece == "summary":
            win.visible(ids[piece], shown)
            if shown:
                most = info.get("summary_lines", 3)
                if buttons_at is not None:
                    most = max(1, min(most, (buttons_at - gaps["buttons"] - y - gaps[piece]) // 42))
                count = lines(value, 30, L.TEXT_WIDTH, most)
                y += gaps[piece]
                win.place(ids[piece], L.GUTTER, y)
                win.c(ids[piece]).setHeight(count * 42)
                win.text(ids[piece], clamp(value, 30, L.TEXT_WIDTH, most))
                y += count * 42
            continue
        if piece == "meta":
            win.meta(ids[piece], value or [])
            if not value:
                win.visible(ids[piece], False)
                continue
            win.visible(ids[piece], True)
            y += gaps[piece]
            win.place(ids[piece], L.GUTTER, y)
            y += 36
            continue
        win.visible(ids[piece], shown)
        if shown:
            height = {"context": 44}.get(piece, 34)
            y += gaps[piece]
            win.place(ids[piece], L.GUTTER, y)
            win.put(ids[piece], value)
            y += height
    return buttons_at if buttons_at is not None else y + gaps["buttons"]


def meta_parts(item: dict, detail=None, lead: str = "") -> list:
    """The metadata line's pieces (TvMetaLine)."""
    found = words.meta(item, detail)
    parts = []
    if lead:
        parts.append(("lead", lead))
    if found["year"]:
        parts.append(("text", found["year"]))
    if found["content_rating"]:
        parts.append(("badge", found["content_rating"]))
    if found["runtime"]:
        parts.append(("text", found["runtime"]))
    if found["rating"]:
        parts.append(("rating", found["rating"]))
    parts += [("quality", b) for b in found["badges"]]
    return parts[: L.META_PIECES]


def about(item: dict, detail=None) -> dict:
    """What a hero or an info block says of `item` (HomeInfo)."""
    detail = detail if detail and detail.get("id") == item.get("id") else None
    episode = item.get("kind") == "episode"
    show = item.get("grandparent_title") if episode else None
    context = ""
    if episode:
        context = " · ".join(p for p in (words.episode_label(item.get("parent_index"), item.get("index")), item.get("title")) if p)
    progress = words.in_progress(item)
    return {
        "title": show or item.get("title"),
        "context": context,
        "meta": meta_parts(item, detail),
        "left": words.time_left(words.state(item).get("position_ms"), item.get("duration_ms")) if progress else "",
        "summary": ((detail or {}).get("summary") or item.get("summary") or "").strip(),
        "progress": progress,
        "watched": bool(words.state(item).get("watched")),
    }


def featured_label(pick: dict, libraries: list) -> str:
    """Why the banner features `pick` (tiles.featured_of): "New in Movies" or
    "Top rated in Movies" with its library's name, "New" or "Top rated"
    without it, "On your list" for one from My List."""
    if pick.get("from_list"):
        return T("featured_on_list")
    library = next((lib.get("name") for lib in libraries or () if lib.get("id") == pick["item"].get("library_id")), None)
    if pick.get("top_rated"):
        return T("featured_top_rated_in") % library if library else T("featured_top_rated")
    return T("featured_new_in") % library if library else T("featured_new")


def today() -> int:
    """The day it is here, as days since 1970: which top rated titles the
    banner features changes with it."""
    return datetime.date.today().toordinal() - EPOCH_DAY


EPOCH_DAY = datetime.date(1970, 1, 1).toordinal()
# The libraries whose Top Rated the banner draws on: the first few movie
# and show libraries, a request each.
TOP_RATED_LIBRARIES = 6


class Home(Screen):
    """Home (TvHome): the server's rows, under an info block about the tile
    focus rests on, and its backdrop. With Home banner on in the settings,
    the hero over its backdrop at rest first: the titles the banner features
    (tiles.featured_of), taking turns every TURN seconds while no key is
    pressed, with dashes at the top right that show which is on and turn
    them; with none to feature, what to watch next."""

    name = "home"
    rail = "home"
    backdrop = True

    def __init__(self, win: Window):
        super().__init__(win)
        self.rows = Rows(win, L.HOME_ROWS, L.HOME_SLOTS, ("poster", "landscape", "square"))
        self.hero = None
        self.model = []
        self.in_rows = False
        self.about_id = None
        # The setting as Home was drawn with it.
        self.banner = False
        # The banner's titles ({"item", "label"}), and which is on.
        self.featured = []
        self.turn = 0
        # The row focus was last in, without a hero to go back to.
        self.row_at = 0
        # The banner's clock: a turn of it, and which of each dash's two
        # fills draws it (the skin's, pley.dash.clock).
        self.clock_token = 0
        self.clock_timer = None
        self.clock = "a"
        self.asked_top_rated = False

    # ------------------------------------------------------------- loading

    def load(self) -> None:
        hubs = self.session.get("/api/hubs/home", summaries=1).get("hubs", [])
        kinds = {lib["id"]: lib.get("kind") for lib in self.win.libraries}
        self.model = [
            {
                "key": hub["key"],
                "title": hub["title"],
                "shape": tiles.row_shape(hub, kinds.get(hub.get("library_id"))),
                "items": hub["items"],
                "see_all": tiles.see_all_of(hub),
            }
            for hub in hubs
            if hub.get("items")
        ]
        self.banner = kodi.setting_now(BANNER)
        self.pick()

    def pick(self) -> None:
        """The banner's titles from the rows and the libraries' top rated as
        last heard; the one on stays on, wherever it now is among them.
        Without the banner, no hero and nothing featured."""
        if not self.banner:
            self.featured, self.hero, self.turn = [], None, 0
            return
        on = self.hero.get("id") if self.featured and self.hero else None
        picks = tiles.featured_of(self.model, self.win.top_rated, today())
        self.featured = [{"item": p["item"], "label": featured_label(p, self.win.libraries)} for p in picks]
        if self.featured:
            ids = [f["item"].get("id") for f in self.featured]
            self.turn = ids.index(on) if on in ids else self.turn % len(ids)
            self.hero = self.featured[self.turn]["item"]
        else:
            self.turn = 0
            self.hero = tiles.hero_of(self.model)

    def ask_top_rated(self) -> None:
        """The movie and show libraries' Top Rated, for the banner, away from
        the window's thread: Home shows the newest at once, and the mix once
        they come. A library that doesn't answer gives none."""
        session = self.session
        ids = [lib["id"] for lib in self.win.libraries if lib.get("kind") in ("movies", "shows")][:TOP_RATED_LIBRARIES]
        if not ids:
            return

        def row(library_id):
            def ask():
                try:
                    hubs = session.get("/api/libraries/%d/hubs" % library_id).get("hubs", [])
                except api.ApiError:
                    return []
                return next((hub.get("items") or [] for hub in hubs if hub.get("key") == "top_rated:%d" % library_id), [])

            return ask

        self.win.later(lambda: [item for found in api.together(*[row(i) for i in ids]) for item in found or ()], self.took_top_rated)

    def took_top_rated(self, found: list) -> None:
        win = self.win
        if found == win.top_rated:
            return
        win.top_rated = found
        if win.screen is not self or not self.banner:
            return
        on, turn = self.hero, self.turn
        self.pick()
        self.place_dashes()
        if self.hero is not on:
            self.draw_hero()
            if not self.in_rows:
                win.prop("pley.backdrop", tiles.backdrop(self.session.base, self.hero))
        if self.turn != turn or self.clock_timer is None:
            # Its dash is another, which fills from the start, so its time
            # starts over; or the banner has titles to turn now.
            self.wind()
        self.ask_details()

    def ask_details(self) -> None:
        """Each featured title's details, ahead, so turning to one shows it
        whole."""
        session = self.session
        wanted = [f["item"]["id"] for f in self.featured if session.cached(f["item"]["id"]) is None]
        if wanted:
            self.win.later(lambda: [session.detail(i) for i in wanted], lambda _: None)

    def instead(self):
        if self.model:
            return None
        win = self.win
        if not win.libraries and livetv.shown(win.live):
            # Live TV alone on this server, or for this profile: it is Home
            # (its recordings, without channels).
            live = Live(win)
            try:
                live.load()
            except api.ApiError as e:
                kodi.log("Live TV as Home: %s" % e.message, xbmc.LOGWARNING)
            if live.alone is not None:
                return live.alone
            if live.lineup.get("total"):
                return live
        if not win.libraries:
            return Notice(win, T("no_libraries"), T("no_libraries_body"), retry=self)
        scanning = any(lib.get("scanning") for lib in win.libraries)
        return Notice(win, T("scanning") if scanning else T("nothing_yet"), T("nothing_yet_body"), retry=self)

    # ------------------------------------------------------------- drawing

    def show(self, filled: bool) -> None:
        win = self.win
        banner = kodi.setting_now(BANNER)
        if banner != self.banner:
            # Turned on or off while a page or the settings covered Home.
            self.banner = banner
            self.pick()
            filled = False
            self.in_rows = False
        if not filled:
            self.rows.fill(self.model)
            self.draw_hero()
            if self.banner:
                self.ask_top_rated()
                self.ask_details()
        win.visible(L.HOME_HERO, self.hero is not None)
        if self.in_rows and filled and self.last_focus:
            found = self.rows.find(self.last_focus)
            if found:
                self.rows_mode(found[0])
                win.setFocusId(self.last_focus)
                return
        if self.hero is None:
            return self.at_rows()
        self.hero_mode()

    def at_rows(self, take_focus: bool = True) -> None:
        """Without a hero Home opens on its rows: the first row's header where
        a focused row's comes, focus on its first tile, and the info block and
        backdrop telling of it."""
        if not self.model:
            return
        self.rows_mode(0)
        if take_focus:
            self.rows.focus(0)
        self.tell(self.model[0]["items"][0])

    def draw_hero(self) -> None:
        win = self.win
        self.place_dashes()
        if self.hero is None:
            return
        detail = self.session.cached(self.hero["id"])
        info = about(self.hero, detail)
        label = self.featured[self.turn]["label"] if self.featured else ""
        win.put(L.HOME_LABEL, kodi.upper(label))
        win.visible(L.HOME_LABEL, bool(label))
        ids = {"title": L.HOME_TITLE, "context": L.HOME_CONTEXT, "meta": L.HOME_META, "left": L.HOME_LEFT, "summary": L.HOME_SUMMARY}
        gaps = {"context": 20, "meta": 16, "left": 20, "summary": 20, "buttons": 40}
        if label:
            # Under its label, and the buttons stay where they are as it turns.
            top = hero_lines(win, ids, info, gaps, title_top=L.HOME_FEATURED_TITLE_Y, buttons_at=L.HOME_FEATURED_BUTTONS_Y)
        else:
            top = hero_lines(win, ids, info, gaps)
        win.place(L.HOME_BUTTONS_BOX, L.GUTTER, top)
        win.put(L.HOME_PLAY, T("resume") if info["progress"] else T("play"))
        win.visible(L.button_box(L.HOME_FROM_START), info["progress"])
        # Movies and shows go on My List, the rest is marked watched.
        listable = self.hero.get("kind") in tiles.LISTABLE
        listed = bool((detail or {}).get("in_watchlist"))
        win.visible(L.button_box(L.HOME_WATCHED), not listable and not info["watched"])
        win.visible(L.button_box(L.HOME_UNWATCHED), not listable and info["watched"])
        win.visible(L.button_box(L.HOME_ADD_TO_LIST), listable and not listed)
        win.visible(L.button_box(L.HOME_IN_LIST), listable and listed)
        if detail is None:
            hero = self.hero
            win.later(lambda: self.session.detail(hero["id"]), lambda _: self.hero is hero and self.draw_hero())

    def place_dashes(self) -> None:
        """A dash for each title the banner features, the one on longer, at the
        top right of the hero; none for a hero that stays."""
        win = self.win
        count = len(self.featured)
        shown = self.hero is not None and count > 1
        win.visible(L.HOME_DASHES_BOX, shown)
        if not shown:
            return
        span = L.DASH_LONG + (count - 1) * (L.DASH_SHORT + L.DASH_GAP)
        start = L.DASHES_END - span
        x = start
        for i in range(L.HOME_DASH_SLOTS):
            win.visible(L.HOME_DASH + i, i < count)
            if i >= count:
                continue
            width = L.DASH_LONG if i == self.turn else L.DASH_SHORT
            win.place(L.HOME_DASH + i, x, (L.DASHES_BOX[3] - L.DASH_HEIGHT) // 2)
            for track in (L.HOME_DASH_TRACK + i, L.HOME_DASH_TRACK_LIT + i):
                win.c(track).setWidth(width)
            x += width + L.DASH_GAP
        win.prop("pley.dash.on", str(self.turn))
        # The dashes take focus from just before the left chevron to the box's end.
        win.place(L.HOME_CHEVRON_LEFT, start - L.DASH_GAP - L.CHEVRON, (L.DASHES_BOX[3] - L.CHEVRON) // 2)
        left = start - L.DASH_GAP - 2 * L.CHEVRON
        win.place(L.HOME_DASHES, left, 0)
        win.c(L.HOME_DASHES).setWidth(L.DASHES_BOX[2] - left)

    def hero_mode(self, take_focus: bool = True) -> None:
        win = self.win
        self.in_rows = False
        win.prop("pley.mode", "hero")
        win.prop("pley.scrim", "hero")
        win.visible(L.HOME_HERO, True)
        if self.hero is not None:
            win.prop("pley.backdrop", tiles.backdrop(self.session.base, self.hero))
        self.rows.place(None, 768)
        if take_focus:
            win.setFocusId(L.HOME_PLAY)
        self.wind()

    def rows_mode(self, i: int) -> None:
        self.in_rows = True
        self.row_at = i
        self.stop_clock()
        self.win.prop("pley.mode", "rows")
        self.win.prop("pley.scrim", "rows")
        self.rows.place(i, 0)

    # --------------------------------------------------------- the turns

    def turning(self) -> bool:
        return not self.in_rows and len(self.featured) > 1 and self.win.screen is self and not self.win.closing

    def wind(self) -> None:
        """The title on has TURN seconds again, and its dash fills from the
        start; then the next one comes on, unless a key comes first."""
        self.stop_clock()
        if not self.turning():
            return
        self.clock = "b" if self.clock == "a" else "a"
        self.win.prop("pley.dash.clock", self.clock)
        token = self.clock_token

        def ring():
            if token != self.clock_token or self.win.closing:
                return
            if not self.win.in_front():
                # Under the player, a dialog or another window, the title
                # waits; it turns once Home is seen again.
                arm()
                return
            self.win.post(lambda: token == self.clock_token and self.turn_by(1))

        def arm():
            timer = threading.Timer(TURN, ring)
            timer.daemon = True
            self.clock_timer = timer
            timer.start()

        arm()

    def stop_clock(self) -> None:
        self.clock_token += 1
        if self.clock_timer is not None:
            self.clock_timer.cancel()
            self.clock_timer = None

    def turn_by(self, by: int) -> None:
        """To the title `by` after the one on (before it, below 0), round the
        ends. Focus on the hero's buttons goes back to Play, whose neighbors
        may not be there for the next title; on the dashes it stays."""
        if len(self.featured) < 2 or self.win.screen is not self:
            return
        self.turn = (self.turn + by) % len(self.featured)
        self.hero = self.featured[self.turn]["item"]
        self.draw_hero()
        self.win.prop("pley.backdrop", tiles.backdrop(self.session.base, self.hero))
        if self.win.getFocusId() in HOME_HERO_BUTTONS:
            self.win.setFocusId(L.HOME_PLAY)
        self.wind()

    def pressed(self) -> None:
        # Each key starts the title's time over, and its dash with it.
        if self.clock_timer is not None and self.turning():
            self.wind()

    def follow_setting(self) -> None:
        if kodi.setting_now(BANNER) != self.banner:
            self.refresh()

    # ------------------------------------------------------------- focus

    def first(self) -> int:
        if self.hero is None and self.model:
            return L.slot_list(L.HOME_ROWS, 0, self.model[0]["shape"])
        return L.HOME_PLAY

    def focused(self, control_id: int) -> None:
        found = self.rows.find(control_id)
        if found is not None:
            entering = not self.in_rows
            self.rows_mode(found[0])
            if entering:
                # From the hero, the info block says at once what focus is on.
                self.rested(control_id)
            else:
                self.rested_later(control_id)
        elif control_id in HOME_HERO_BUTTONS and self.in_rows and self.hero is not None:
            self.hero_mode()

    def moved(self, control_id: int, action: int) -> None:
        if control_id == L.HOME_DASHES and action in (LEFT, RIGHT):
            return self.turn_by(-1 if action == LEFT else 1)
        found = self.rows.find(control_id)
        if found is None:
            return
        if action == UP and found[0] == 0 and self.win.getFocusId() == control_id and self.hero is not None:
            # Up from the first row: back to the hero (its group was hidden,
            # so Kodi couldn't move there itself).
            self.win.visible(L.HOME_HERO, True)
            return self.hero_mode()
        self.rested_later(control_id)

    def rested_later(self, control_id: int) -> None:
        self.win.rest(lambda: self.rested(control_id))

    def rested(self, control_id: int) -> None:
        found = self.rows.selected(control_id)
        if found is None or self.win.getFocusId() != control_id:
            return
        self.tell(found[2])

    def tell(self, item: dict) -> None:
        """The info block and the backdrop about `item`, the tile focus is on."""
        if item.get("kind") == "seeall":
            return
        self.about_id = item["id"]
        self.draw_info(item, self.session.cached(item["id"]))
        self.win.prop("pley.backdrop", tiles.backdrop(self.session.base, item))
        if self.session.cached(item["id"]) is None:
            self.win.later(lambda: self.session.detail(item["id"]), lambda detail: self.about_id == item["id"] and self.draw_info(item, detail))

    def draw_info(self, item: dict, detail) -> None:
        """The info block over the rows (TvInfoBlock)."""
        win = self.win
        info = about(item, detail)
        win.put(L.HOME_INFO_TITLE, info["title"])
        win.meta(L.HOME_INFO_META, meta_parts(item, detail, lead=info["context"]))
        win.text(L.HOME_INFO_SUMMARY, clamp(info["summary"], 27, L.TEXT_WIDTH, 2))

    def leave(self) -> None:
        super().leave()
        self.stop_clock()

    def back(self) -> bool:
        if self.in_rows and self.hero is not None:
            # Back from the rows: to the hero (TvHome's BackHandler). Without
            # one, to the rail, as from any page of rows.
            self.win.visible(L.HOME_HERO, True)
            self.hero_mode()
            return True
        return False

    # ------------------------------------------------------------- actions

    def click(self, control_id: int) -> None:
        win = self.win
        if control_id == L.HOME_DASHES:
            return self.turn_by(1)
        if control_id == L.HOME_PLAY and self.hero:
            return win.play(self.hero)
        if control_id == L.HOME_FROM_START and self.hero:
            return win.play(self.hero, from_start=True)
        if control_id == L.HOME_INFO and self.hero:
            return win.open_item(self.hero)
        if control_id in (L.HOME_WATCHED, L.HOME_UNWATCHED, L.HOME_ADD_TO_LIST, L.HOME_IN_LIST) and self.hero:
            try:
                if control_id in (L.HOME_WATCHED, L.HOME_UNWATCHED):
                    win.set_watched(self.hero, control_id == L.HOME_WATCHED)
                else:
                    win.set_listed(self.hero, control_id == L.HOME_ADD_TO_LIST)
            except api.ApiError as e:
                win.toast(T("server_error") % e.message, 6)
            return
        found = self.rows.selected(control_id)
        if found is not None:
            win.open_item(found[2])

    def menu(self, control_id: int) -> None:
        found = self.rows.selected(control_id)
        if found is not None and found[2].get("kind") != "seeall":
            self.win.tile_menu(found[2], continue_watching=found[1]["key"].startswith("continue"))

    def resume(self) -> None:
        self.refresh()
        if self.banner:
            self.ask_top_rated()

    def refresh(self) -> None:
        win = self.win
        focus = win.getFocusId()
        found = self.rows.selected(focus)
        banner = self.banner
        self.load_again()
        if not self.model:
            return
        in_rail = win.focus_in_rail()
        if self.banner != banner:
            # Home banner turned on or off: Home as it opens now, focus kept
            # in the rail when it is there.
            self.in_rows = False
            self.rows.fill(self.model)
            self.draw_hero()
            win.visible(L.HOME_HERO, self.hero is not None)
            if self.banner:
                self.ask_top_rated()
                self.ask_details()
            if self.hero is None:
                return self.at_rows(take_focus=not in_rail)
            return self.hero_mode(take_focus=not in_rail)
        self.rows.fill(self.model)
        self.draw_hero()
        if self.in_rows and found is not None:
            # Focus stays on the tile, or its neighbor when it went.
            i, row, item = found
            at = next((n for n, r in enumerate(self.model) if r["key"] == row["key"]), None)
            if at is None:
                return self.at_rows() if self.hero is None else self.hero_mode()
            ids = [x.get("id") for x in self.model[at]["items"]]
            position = ids.index(item.get("id")) if item.get("id") in ids else min(win.c(focus).getSelectedPosition(), len(ids) - 1)
            self.rows_mode(at)
            self.rows.focus(at, max(position, 0))
        elif self.hero is None:
            # Focus in the rail, or elsewhere: the rows stay where they were.
            self.rows_mode(min(self.row_at, len(self.model) - 1))
        elif not self.in_rows:
            # Focus in the rail stays there.
            self.hero_mode(take_focus=not in_rail)


class Item(Screen):
    """An item's page (TvItemScreen): the title over its backdrop, its
    buttons, then a show's or season's episodes, Extras, Cast & Crew and
    More Like This; once focus leaves the buttons, an info block about the
    page, or the focused episode."""

    name = "item"
    backdrop = True

    def __init__(self, win: Window, item_id: int, summary=None):
        super().__init__(win)
        self.item_id = item_id
        self.summary = summary
        self.rows = Rows(win, L.ITEM_ROWS, L.ITEM_SLOTS, ("poster", "landscape", "episode", "person", "square"))
        self.detail = {}
        # An artist's albums, an album's tracks, an audiobook's parts.
        self.children = []
        # The chapters of an audiobook in one file (books.playable_chapters).
        self.chapters = []
        self.seasons = []
        self.season = None
        self.episodes = []
        self.on_deck = None
        self.related = []
        self.area = "hero"
        self.episode_about = None
        self.playable = True
        self.model = []
        self.first_y = 800
        # The hero's buttons, and whether each shows (draw).
        self.buttons = {}
        self.first_button = L.ITEM_PLAY
        # A show's TMDB title, as GET /api/items/{id}/request says it
        # (asked once the page has drawn): More's Request more seasons.
        self.asking = None

    # -- loading

    def load(self) -> None:
        s = self.session
        known = (self.summary or {}).get("kind")
        if known:
            # The tile said what it is: its details come with the rest.
            detail = None
            kind = known
            parent = (self.summary or {}).get("parent_id")
        else:
            detail = s.detail(self.item_id, fresh=True)
            kind = detail["kind"]
            parent = detail.get("parent_id")
        calls = []
        if detail is None:
            calls.append(("detail", lambda: s.detail(self.item_id, fresh=True)))
        if kind == "show":
            calls.append(("seasons", lambda: s.get("/api/items/%d/children" % self.item_id, summaries=1).get("items", [])))
            calls.append(("on_deck", lambda: s.get("/api/items/%d/on-deck" % self.item_id).get("item")))
        elif kind == "season":
            calls.append(("episodes", lambda: s.get("/api/items/%d/children" % self.item_id, summaries=1).get("items", [])))
            calls.append(("on_deck", lambda: s.get("/api/items/%d/on-deck" % self.item_id).get("item")))
        elif kind == "episode" and parent:
            calls.append(("episodes", lambda: s.get("/api/items/%d/children" % parent, summaries=1).get("items", [])))
        elif kind in MUSIC_PAGES:
            calls.append(("children", lambda: s.get("/api/items/%d/children" % self.item_id).get("items", [])))
        elif kind == "audiobook":
            # Its parts, and the one Play goes on in.
            calls.append(("children", lambda: playback.book_parts(s, self.item_id)))
            calls.append(("on_deck", lambda: s.get("/api/items/%d/on-deck" % self.item_id).get("item")))
        if kind in ("movie", "show"):
            calls.append(("related", lambda: s.get("/api/items/%d/related" % self.item_id).get("items", [])))
        answers = dict(zip([name for name, _ in calls], api.together(*[call for _, call in calls]))) if calls else {}
        self.detail = detail or answers["detail"]
        self.related = answers.get("related") or []
        self.on_deck = answers.get("on_deck")
        self.children = answers.get("children") or []
        if kind == "artist":
            self.children = newest_first(self.children)
        self.chapters = []
        if kind == "audiobook" and len(self.children) == 1:
            # A book in one file is gone through by its chapters.
            files = s.detail(self.children[0]["id"]).get("files") or []
            self.chapters = books.playable_chapters(files[0] if files else None)
        if kind == "show":
            self.seasons = answers.get("seasons") or []
            wanted = (self.on_deck or {}).get("parent_id")
            self.season = next((x for x in self.seasons if x["id"] == wanted), self.seasons[0] if self.seasons else None)
            self.episodes = s.get("/api/items/%d/children" % self.season["id"], summaries=1).get("items", []) if self.season else []
        else:
            self.episodes = answers.get("episodes") or []
        self.model = self.rows_model()

    def rows_model(self) -> list:
        d = self.detail
        rows = []
        if d["kind"] == "artist" and self.children:
            rows.append({"key": "albums", "title": T("albums"), "shape": "square", "items": self.children})
        if d["kind"] == "album" and self.children:
            rows.append({"key": "tracks", "title": T("tracks_row"), "shape": "episode", "items": self.children})
        if d["kind"] == "audiobook" and self.chapters:
            base = self.session.base
            chapters = [dict(chapter, at=at) for at, chapter in enumerate(self.chapters)]
            rows.append({"key": "chapters", "title": T("book_chapters"), "shape": "episode", "items": chapters, "tile": lambda c: chapter_tile(base, d, c)})
        elif d["kind"] == "audiobook" and self.children:
            rows.append({"key": "parts", "title": T("book_parts"), "shape": "episode", "items": self.children})
        if self.episodes:
            title = words.season_title((self.season or {}).get("title"), (self.season or {}).get("index"))
            if d["kind"] in ("season", "episode"):
                title = words.season_title(None, self.episodes[0].get("parent_index"))
            rows.append({"key": "episodes", "title": "" if len(self.seasons) > 1 else title, "shape": "episode", "items": self.episodes})
        extras = d.get("extras") or []
        if extras:
            rows.append({"key": "extras", "title": T("extras"), "shape": "landscape", "items": extras})
        credits = cast_and_crew(d)
        if credits:
            crew = any(c.get("job") for c in credits)
            cast = any(not c.get("job") for c in credits)
            episode = d["kind"] == "episode"
            if not crew:
                title = T("guest_stars") if episode else T("cast")
            elif not cast:
                title = T("crew")
            else:
                title = T("cast_and_crew")
            rows.append({"key": "cast", "title": title, "shape": "person", "items": credits})
        if self.related:
            rows.append({"key": "related", "title": T("more_like_this"), "shape": "poster", "items": self.related})
        return rows

    # -- drawing

    def primary(self) -> tuple:
        """(label, item to play, resumes): Resume, Play, "Resume S1 · E3"."""
        d = self.detail
        if d["kind"] in ("movie", "episode", "extra"):
            return (T("resume") if words.in_progress(d) else T("play")), d, words.in_progress(d)
        if d["kind"] in MUSIC_PAGES:
            return (T("play"), d, False) if self.children else (T("unavailable"), None, False)
        if d["kind"] == "audiobook":
            if not self.children:
                return T("unavailable"), None, False
            return books.play_label(d, self.children), d, books.started(d, self.children)
        target = self.on_deck
        if not target:
            return T("unavailable"), None, False
        label = words.episode_label(target.get("parent_index"), target.get("index"))
        if words.in_progress(target):
            return T("resume_episode") % label, target, True
        return T("play_episode") % label, target, False

    def show(self, filled: bool) -> None:
        if not filled:
            self.rows.fill(self.model)
            self.draw()
        self.win.prop("pley.backdrop", tiles.backdrop(self.session.base, self.detail))
        if filled and self.last_focus and self.area != "hero":
            self.restore()
        else:
            self.hero_mode()
        if not filled:
            self.ask_about()

    def ask_about(self) -> None:
        """Once the page has drawn, never before: what of a show may still
        be asked for, where this profile may ask."""
        d = self.detail
        if d.get("kind") != "show" or not requests.may_ask(self.win.requests_summary(ask=False)):
            self.asking = None
            return

        def took(found):
            if self.detail is d:
                self.asking = found if isinstance(found, dict) else None

        # 404: the show has no TMDB match, and nothing to ask for.
        self.win.later(lambda: self.session.get("/api/items/%d/request" % d["id"]), took)

    def draw(self) -> None:
        win, d = self.win, self.detail
        kind = d["kind"]
        show_title = d.get("grandparent_title") if kind == "episode" else d.get("parent_title") if kind == "season" else None
        context = ""
        if kind == "episode":
            context = " · ".join(p for p in (words.episode_label(d.get("parent_index"), d.get("index")), d.get("title")) if p)
        elif kind == "season" and show_title:
            context = d.get("title") or words.season_title(None, d.get("index"))
        elif kind == "album":
            context = d.get("parent_title") or ""
        music = kind in MUSIC_PAGES
        book = kind == "audiobook"
        label, target, resumes = self.primary()
        genres = list(d.get("genres") or [])
        info = {
            "title": show_title or d.get("title"),
            "context": context,
            "meta": self.meta_line(),
            "left": words.time_left(words.state(target).get("position_ms"), target.get("duration_ms")) if resumes and target else "",
            "bar": None,
            "genres": " · ".join(genres),
            "summary": (d.get("summary") or "").strip(),
            "credits": credits_line(d),
        }
        if book:
            # Who wrote it under its title, who reads it at the foot, and
            # how far the profile is in it, with a bar (BookView's).
            info.update(context=books.byline(d), left=books.progress(d, self.children, self.on_deck), credits=books.read_by(d))
            if resumes:
                info["bar"] = books.fraction(d, self.children)
            if self.playing_part() is not None:
                # Kodi plays it: Play pauses it, or plays it on.
                label = T("resume") if xbmc.getCondVisibility("Player.Paused") else T("pause")
        ids = {
            "title": L.ITEM_TITLE,
            "context": L.ITEM_CONTEXT,
            "meta": L.ITEM_META,
            "left": L.ITEM_LEFT,
            "bar": L.ITEM_BAR,
            "genres": L.ITEM_GENRES,
            "summary": L.ITEM_SUMMARY,
            "credits": L.ITEM_CREDITS,
        }
        gaps = {"context": 16, "meta": 24, "left": 16, "bar": 12, "genres": 12, "summary": 20, "credits": 16, "buttons": 44}
        top = hero_lines(win, ids, info, gaps)
        win.place(L.ITEM_BUTTONS_BOX, L.GUTTER, top)
        self.first_y = top + L.BUTTON + L.BUTTON_LABEL_ROOM + 16 + L.ROW_GAP
        win.put(L.ITEM_PLAY, label)
        self.playable = target is not None
        win.c(L.ITEM_PLAY).setEnabled(self.playable)
        watched = books.finished(self.children) if book else bool(words.state(d).get("watched"))
        # A book is finished, not watched.
        win.put(L.button_label(L.ITEM_WATCHED), T("mark_finished") if book else T("mark_watched"))
        win.put(L.button_label(L.ITEM_UNWATCHED), T("mark_unfinished") if book else T("mark_unwatched"))
        listable = kind in ("movie", "show")
        # Music is played and added to playlists; it isn't marked watched.
        shown = {
            L.ITEM_PLAY: self.playable,
            L.ITEM_SHUFFLE: music and self.playable,
            L.ITEM_FROM_START: resumes,
            L.ITEM_WATCHED: not music and not watched,
            L.ITEM_UNWATCHED: not music and watched,
            L.ITEM_ADD_TO_LIST: listable and not d.get("in_watchlist"),
            L.ITEM_IN_LIST: listable and bool(d.get("in_watchlist")),
            L.ITEM_TRAILER: self.trailer() is not None,
            L.ITEM_ADD_TO_PLAYLIST: kind in PLAYLIST_KINDS,
            L.ITEM_MORE: bool(self.more_actions()),
        }
        for button, on in shown.items():
            if button != L.ITEM_PLAY:
                win.visible(L.button_box(button), on)
        self.buttons = shown
        # Where focus goes on the hero: Play, else the first button there is.
        self.first_button = next((b for b in HERO_BUTTONS if shown.get(b)), L.ITEM_PLAY)
        # Season tabs, for a show of more than one season.
        tabs = win.c(L.ITEM_SEASONS)
        tabs.reset()
        if len(self.seasons) > 1:
            entries = []
            for season in self.seasons:
                li = xbmcgui.ListItem(words.season_title(season.get("title"), season.get("index")), offscreen=True)
                li.select(season is self.season)
                entries.append(li)
            tabs.addItems(entries)
            tabs.selectItem(self.seasons.index(self.season) if self.season in self.seasons else 0)
            tabs.setVisible(True)
        else:
            tabs.setVisible(False)
        # The episodes row starts on the one to watch (or this episode).
        if self.episodes:
            current = self.item_id if kind == "episode" else (self.on_deck or {}).get("id")
            ids_ = [e["id"] for e in self.episodes]
            if current in ids_:
                win.c(L.slot_list(L.ITEM_ROWS, 0, "episode")).selectItem(ids_.index(current))
        # A book's parts start on the one Play goes on in, its chapters on
        # the one it is in.
        at = self.book_place() if book else 0
        if at > 0:
            win.c(L.slot_list(L.ITEM_ROWS, 0, "episode")).selectItem(at)

    def book_place(self) -> int:
        """The part Play goes on in, or the chapter of a book in one file
        the profile is in."""
        if self.chapters:
            part = self.children[0]
            return max(books.chapter_at(self.chapters, playback.resume_at(part)), 0)
        ids_ = [p.get("id") for p in self.children]
        current = (self.on_deck or {}).get("id")
        return ids_.index(current) if current in ids_ else 0

    def playing_part(self):
        """The part of this book Kodi's music player has (None: another
        book, other music, or none)."""
        return playback.playing_part(self.children) if self.detail.get("kind") == "audiobook" else None

    def meta_line(self) -> list:
        d = self.detail
        if d["kind"] == "audiobook":
            found = books.meta(d, self.children)
        elif d["kind"] in MUSIC_PAGES:
            found = words.music_meta(d, self.children)
        else:
            found = words.item_meta(d, self.seasons)
        return found[: L.META_PIECES]

    def trailer(self):
        return next((x for x in self.detail.get("extras") or [] if x.get("extra_type") == "trailer"), None)

    def more_actions(self) -> list:
        d = self.detail
        actions = []
        summary = (d.get("summary") or "").strip()
        if summary and lines(summary, 30, L.TEXT_WIDTH, 4) > 3 or d.get("tagline"):
            actions.append((T("full_summary"), self.full_summary))
        if d["kind"] == "episode" and d.get("grandparent_id"):
            actions.append((T("go_to_show"), lambda: self.win.open(Item(self.win, d["grandparent_id"]))))
        if d["kind"] == "episode" and d.get("parent_id"):
            actions.append((T("go_to_season"), lambda: self.win.open(Item(self.win, d["parent_id"]))))
        if d["kind"] == "season" and d.get("parent_id"):
            actions.append((T("go_to_show"), lambda: self.win.open(Item(self.win, d["parent_id"]))))
        if d["kind"] == "album" and d.get("parent_id"):
            actions.append((T("go_to_artist"), lambda: self.win.open(Item(self.win, d["parent_id"]))))
        if self.asking is not None and self.asking.get("askable") != []:
            # The plugin's picker (null: TMDB's seasons weren't known yet).
            title = d.get("title") or ""
            actions.append((T("request_more_seasons"), lambda: run_plugin(route="more_seasons", id=d["id"], title=title)))
        if d["kind"] != "audiobook":
            # Books aren't rated (docs/API.md).
            actions.append((T("your_rating"), self.rate))
        return actions

    def rate(self) -> None:
        """Your rating (the web's StarRating): five stars, halves allowed,
        0 to 10 on the server; Not rated clears it."""
        d = self.detail
        saved = words.state(d).get("rating")
        values = [None] + list(range(1, 11))
        labels = [T("not_rated")] + [words.stars(v) for v in values[1:]]
        at = values.index(round(saved)) if saved and round(saved) in values else 0
        chosen = xbmcgui.Dialog().select(T("your_rating"), labels, preselect=at)
        if chosen < 0 or values[chosen] == (round(saved) if saved else None):
            return
        self.session.client.put("/api/items/%d/rating" % d["id"], {"rating": values[chosen]})
        d.setdefault("user_state", {})["rating"] = values[chosen]
        self.win.toast(T("saved"))

    def full_summary(self) -> None:
        d = self.detail
        text = "\n\n".join(p for p in (d.get("tagline"), d.get("summary")) if p)
        xbmcgui.Dialog().textviewer(d.get("title") or "", text)

    def hero_mode(self) -> None:
        win = self.win
        self.area = "hero"
        win.prop("pley.mode", "hero")
        win.prop("pley.scrim", "item")
        win.visible(L.ITEM_HERO, True)
        self.rows.place(None, self.first_y)
        self.place_tabs(self.first_y)
        win.setFocusId(self.first_button)

    def place_tabs(self, episodes_y: int) -> None:
        if len(self.seasons) > 1 and self.rows.rows and self.rows.rows[0]["key"] == "episodes":
            self.win.place(L.ITEM_SEASONS, L.GUTTER, episodes_y - 32)

    def rows_mode(self, i: int) -> None:
        win = self.win
        win.prop("pley.mode", "rows")
        win.prop("pley.scrim", "rows")
        row = self.rows.rows[i]
        if row["key"] == "episodes":
            self.area = "episodes"
            # The episodes under the info block, as the spec puts them (y = 272 dp).
            self.rows.place(None, 468)
            self.place_tabs(468)
        else:
            self.area = "rows"
            self.rows.place(i, 0)
            self.win.place(L.ITEM_SEASONS, L.GUTTER, -2 * L.HEIGHT)
            self.draw_info(None)

    def draw_info(self, episode) -> None:
        """The info block: the page's title and metadata, then the focused
        episode's title, its line and summary, or the page's summary."""
        win, d = self.win, self.detail
        kind = d["kind"]
        show_title = d.get("grandparent_title") if kind == "episode" else d.get("parent_title") if kind == "season" else None
        win.put(L.ITEM_INFO_TITLE, show_title or d.get("title"))
        if episode is not None:
            win.meta(L.ITEM_INFO_META, self.meta_line())
            win.put(L.ITEM_INFO_EPISODE, episode.get("title"))
            line = " · ".join(p for p in (words.episode_long_label(episode.get("parent_index"), episode.get("index")), words.runtime(episode.get("duration_ms"))) if p)
            win.put(L.ITEM_INFO_LINE, line)
            win.visible(L.ITEM_INFO_EPISODE, True)
            win.visible(L.ITEM_INFO_LINE, True)
            win.place(L.ITEM_INFO_SUMMARY, L.GUTTER, 326)
            win.text(L.ITEM_INFO_SUMMARY, clamp(episode.get("summary") or "", 30, L.TEXT_WIDTH, 2))
        else:
            win.meta(L.ITEM_INFO_META, self.meta_line())
            win.visible(L.ITEM_INFO_EPISODE, False)
            win.visible(L.ITEM_INFO_LINE, False)
            win.place(L.ITEM_INFO_SUMMARY, L.GUTTER, 216)
            win.text(L.ITEM_INFO_SUMMARY, clamp(d.get("summary") or "", 30, L.TEXT_WIDTH, 2))

    def restore(self) -> None:
        found = self.rows.find(self.last_focus)
        if found is None:
            return self.hero_mode()
        self.rows_mode(found[0])
        self.win.setFocusId(self.last_focus)

    def first(self) -> int:
        return L.ITEM_PLAY

    def focused(self, control_id: int) -> None:
        if control_id == L.ITEM_SEASONS:
            self.rows_mode(0)
            self.draw_info(None)
            return
        found = self.rows.find(control_id)
        if found is not None:
            self.rows_mode(found[0])
            if found[1]["key"] == "episodes":
                self.win.rest(lambda: self.rested(control_id))
            return
        if control_id in HERO_BUTTONS:
            if self.area != "hero":
                self.hero_mode()
                self.win.setFocusId(control_id)

    def rested(self, control_id: int) -> None:
        found = self.rows.selected(control_id)
        if found is not None and found[1]["key"] == "episodes" and self.win.getFocusId() == control_id:
            self.draw_info(found[2])

    def moved(self, control_id: int, action: int) -> None:
        if control_id == L.ITEM_SEASONS and action in (LEFT, RIGHT):
            return self.win.rest(self.pick_season)
        found = self.rows.find(control_id)
        if found is None:
            if control_id == L.ITEM_SEASONS and action == UP:
                self.up_to_hero()
            return
        if action == UP and self.win.getFocusId() == control_id:
            # Up from the first row there is (the hero's group was hidden).
            if found[0] == 0 and len(self.seasons) <= 1:
                return self.up_to_hero()
        if found[1]["key"] == "episodes":
            self.win.rest(lambda: self.rested(control_id))

    def up_to_hero(self) -> None:
        self.win.visible(L.ITEM_HERO, True)
        self.hero_mode()

    def pick_season(self) -> None:
        tabs = self.win.c(L.ITEM_SEASONS)
        at = tabs.getSelectedPosition()
        if not (0 <= at < len(self.seasons)) or self.seasons[at] is self.season:
            return
        self.season = self.seasons[at]
        for n in range(tabs.size()):
            tabs.getListItem(n).select(n == at)
        self.episodes = self.session.get("/api/items/%d/children" % self.season["id"], summaries=1).get("items", [])
        self.model = self.rows_model()
        self.rows.fill(self.model)
        self.place_tabs(468)
        self.rows.place(None, 468)

    def back(self) -> bool:
        if self.area != "hero":
            self.up_to_hero()
            return True
        return False

    def click(self, control_id: int) -> None:
        win, d = self.win, self.detail
        try:
            if control_id == L.ITEM_PLAY and self.playing_part() is not None:
                # The book plays in Kodi: Play pauses it, or plays it on.
                self.toggle_pause()
            elif control_id == L.ITEM_PLAY:
                _, target, _ = self.primary()
                if target is not None:
                    win.play(target)
            elif control_id == L.ITEM_SHUFFLE:
                win.play_music(d, shuffle=True, tracks=self.children if d["kind"] == "album" else None)
            elif control_id == L.ITEM_FROM_START:
                _, target, _ = self.primary()
                if target is not None:
                    win.play(target, from_start=True)
            elif control_id in (L.ITEM_WATCHED, L.ITEM_UNWATCHED):
                win.set_watched(d, control_id == L.ITEM_WATCHED)
            elif control_id in (L.ITEM_ADD_TO_LIST, L.ITEM_IN_LIST):
                win.set_listed(d, control_id == L.ITEM_ADD_TO_LIST)
            elif control_id == L.ITEM_TRAILER and self.trailer():
                win.play(self.trailer(), from_start=True)
            elif control_id == L.ITEM_ADD_TO_PLAYLIST:
                win.add_to_playlist(d)
            elif control_id == L.ITEM_MORE:
                actions = self.more_actions()
                chosen = xbmcgui.Dialog().contextmenu([name for name, _ in actions]) if actions else -1
                if chosen >= 0:
                    actions[chosen][1]()
            elif control_id == L.ITEM_SEASONS:
                self.pick_season()
            else:
                found = self.rows.selected(control_id)
                if found is not None:
                    _, row, item = found
                    if row["key"] == "episodes":
                        win.open(Item(win, item["id"], item))
                    elif row["key"] == "tracks":
                        # The album plays on from the track.
                        win.play_music(d, at=self.children.index(item), tracks=self.children)
                    elif row["key"] == "parts":
                        self.play_part(item)
                    elif row["key"] == "chapters":
                        self.play_chapter(item)
                    else:
                        win.open_item(item)
        except api.ApiError as e:
            win.toast(T("server_error") % e.message, 6)

    def play_part(self, part: dict) -> None:
        """A part of the book: the part Kodi plays pauses or plays on;
        another plays the book from it, where it was left in it."""
        if self.playing_part() is part:
            return self.toggle_pause()
        self.win.play_parts(self.children, self.children.index(part), playback.resume_at(part))

    def play_chapter(self, chapter: dict) -> None:
        """A chapter of a book in one file: from its start, the part Kodi
        plays moved there."""
        if self.playing_part() is not None:
            xbmc.Player().seekTime(chapter["start_ms"] / 1000.0)
            if xbmc.getCondVisibility("Player.Paused"):
                self.toggle_pause()
            return
        self.win.play_parts(self.children, 0, int(chapter["start_ms"]))

    def toggle_pause(self) -> None:
        """The book Kodi plays pauses, or plays on, and Play says what it
        does next."""
        paused = xbmc.getCondVisibility("Player.Paused")
        xbmc.Player().pause()
        self.win.put(L.ITEM_PLAY, T("pause") if paused else T("resume"))

    def menu(self, control_id: int) -> None:
        found = self.rows.selected(control_id)
        if found is not None and found[1]["key"] not in ("cast", "parts", "chapters"):
            self.win.tile_menu(found[2])

    def refresh(self) -> None:
        focus = self.win.getFocusId()
        area = self.area
        self.load_again()
        self.rows.fill(self.model)
        self.draw()
        if area == "hero":
            self.hero_mode()
            if focus and focus != L.ITEM_PLAY:
                self.win.setFocusId(self.button_now(focus))
        else:
            self.last_focus = focus
            self.restore()
        self.ask_about()

    def button_now(self, control_id: int) -> int:
        """Where focus goes back to on the hero: `control_id`, or, for a
        button that went, the one in its place (Mark unwatched for Mark
        watched), else the first. Kodi keeps focus on a hidden control,
        where nothing shows it."""
        if self.buttons.get(control_id, True):
            return control_id
        twin = TWIN_BUTTONS.get(control_id)
        return twin if self.buttons.get(twin) else self.first_button


def cast_and_crew(detail: dict) -> list:
    """Cast, then the directors, creators and writers (as people with a job)."""
    jobs = {"director": T("director"), "creator": T("creator"), "writer": T("writer")}
    found = [dict(c) for c in detail.get("cast") or []]
    for credit in detail.get("crew") or []:
        if credit.get("role") in jobs:
            entry = dict(credit)
            entry["job"] = jobs[credit["role"]]
            found.append(entry)
    return found[:40]


def credits_line(detail: dict) -> str:
    """"Directed by Lena Okafor · Starring Idris Vale, Maren Holt"."""
    crew = detail.get("crew") or []
    makers = [c for c in crew if c.get("role") == "director"] or [c for c in crew if c.get("role") == "creator"]
    stars = (detail.get("cast") or [])[:3]
    parts = []
    if makers:
        made = T("directed_by") if makers[0].get("role") == "director" else T("created_by")
        parts.append("%s %s" % (color(made, themes.color("muted")), ", ".join(c["name"] for c in makers[:2])))
    if stars:
        parts.append("%s %s" % (color(T("starring"), themes.color("muted")), ", ".join(c["name"] for c in stars)))
    return color(" · ", themes.color("subtle")).join(parts)


class Library(Screen):
    """A library (TvLibraryScreen): Recommended (its rows), Library (every
    title, sorted and filtered, in a grid; Titles in a mixed one) and
    Collections."""

    name = "library"
    backdrop = False

    def __init__(self, win: Window, library: dict, rail_key):
        super().__init__(win)
        self.library = library
        self.rail = rail_key or library_rail(win.libraries, library["id"], livetv.shown(win.live))
        # It opens on the tab it was last left on, on this Kodi, for this
        # server and profile (as on Android TV, Samsung and LG); on Library
        # the first time, and when that tab isn't the library's.
        key = self.remembered_as()
        kept = kodi.remembered(key, "all") if key else "all"
        self.tab = kept if kept in self.tabs() else "all"
        self.sort = "title"
        self.descending = False
        self.watched = None  # all, False: unwatched, True: watched
        self.genre = None
        self.year = None
        # Tokens of QUALITY_FILTERS' words ("4k", "dolby_vision"), or None.
        self.resolution = None
        self.dynamic_range = None
        self.items = []
        self.total = 0
        self.collections = None
        # Collections' categories, in their order, and the Category filter
        # (categories.py); it starts afresh each time the library opens.
        self.categories = []
        self.category = categories.ALL
        # The groups shown on the Collections tab: as rows when there are
        # several, else the one's collections in the grid.
        self.groups = []
        self.hubs = None
        self.rows = Rows(win, L.LIBRARY_ROWS, L.LIBRARY_SLOTS, ("poster", "landscape", "square"))
        self.filters = None
        self.loading = False

    def tabs(self) -> tuple:
        """Recommended, Library and Collections; music and audiobooks have
        no Collections."""
        if self.library.get("kind") in SQUARE_KINDS:
            return ("recommended", "all")
        return ("recommended", "all", "collections")

    def remembered_as(self):
        """Where this library's tab is remembered: the server, the profile
        and the library (None without a profile: nothing is kept)."""
        server = kodi.setting("server_id") or kodi.setting("server_url")
        profile = self.win.me.get("id")
        if not server or profile is None:
            return None
        return "library_tab/%s/%s/%s" % (server, profile, self.library["id"])

    @property
    def shape(self) -> str:
        return "square" if self.library.get("kind") in SQUARE_KINDS else "grid"

    def sorts(self) -> tuple:
        return KIND_SORTS.get(self.library.get("kind"), SORTS)

    def query(self, offset: int) -> dict:
        q = {"sort": self.sort, "order": "desc" if self.descending else "asc", "offset": offset, "limit": PAGE}
        if self.watched is not None:
            q["watched"] = "true" if self.watched else "false"
        if self.genre:
            q["genre"] = self.genre
        if self.year:
            q["year"] = self.year
        if self.resolution:
            q["resolution"] = self.resolution
        if self.dynamic_range:
            q["dynamic_range"] = self.dynamic_range
        return q

    @property
    def filtered(self) -> bool:
        return self.watched is not None or bool(self.genre or self.year or self.resolution or self.dynamic_range)

    @property
    def badged(self) -> bool:
        """Whether the grid's posters carry their quality badges ("4K",
        "DV"): only where they say something, sorted by bitrate or filtered
        by resolution or dynamic range (as on the other apps)."""
        return self.sort == "bitrate" or bool(self.resolution or self.dynamic_range)

    def tile(self, item: dict) -> xbmcgui.ListItem:
        """A title of the grid; sorted by bitrate, its line under the poster
        is its bitrate and size."""
        return tiles.tile(self.session.base, item, self.shape, quality=self.badged, bitrate=self.sort == "bitrate")

    def quality_words(self) -> str:
        """The resolution and dynamic range chosen, as the Filter chip says
        them while on, in the posters' short words: "4K", "4K · DV"."""
        chosen = [words.RESOLUTIONS.get(self.resolution or ""), words.chip_ranges().get(self.dynamic_range or "")]
        return " · ".join(w for w in chosen if w)

    def chips(self) -> list:
        """(chip, whether it is on, its label when on) for Filter (on with a
        resolution or dynamic range chosen), Unwatched, Genre and Year."""
        return [
            (L.LIBRARY_FILTER, bool(self.resolution or self.dynamic_range), self.quality_words()),
            (L.LIBRARY_UNWATCHED, self.watched is False, T("unwatched")),
            (L.LIBRARY_GENRE, bool(self.genre), self.genre or ""),
            (L.LIBRARY_YEAR, bool(self.year), str(self.year or "")),
        ]

    def refocus(self, chip: int) -> None:
        """Focus back on [chip], or its twin where that is the one shown."""
        on = next(on for c, on, _ in self.chips() if c == chip)
        self.win.setFocusId(chip + 100 if on else chip)

    def smart_filter(self) -> str:
        """The filters and sort as a smart playlist's filter, in Plex's
        syntax (SmartFilter.of): what Save as… saves."""
        parts = []
        if self.genre:
            parts.append(("genre", self.genre))
        if self.year:
            parts.append(("year", str(self.year)))
        # Plex's own field, and Pley's for the dynamic range.
        if self.resolution:
            parts.append(("resolution", self.resolution))
        if self.dynamic_range:
            parts.append(("dynamicRange", self.dynamic_range))
        if self.watched is not None:
            parts.append(("unwatched", "0" if self.watched else "1"))
        field = PLEX_SORTS[self.sort]
        parts.append(("sort", field + ":desc" if self.descending else field))
        return "&".join("%s=%s" % (quote_plus(k), quote_plus(v)) for k, v in parts)

    def load(self) -> None:
        lib = self.library["id"]
        if self.tab == "all":
            page = self.session.get("/api/libraries/%d/items" % lib, **self.query(0))
            self.items = page.get("items", [])
            self.total = page.get("total", len(self.items))
        elif self.tab == "recommended":
            hubs = self.session.get("/api/libraries/%d/hubs" % lib).get("hubs", [])
            self.hubs = [
                {"key": h["key"], "title": h["title"], "shape": tiles.row_shape(h, self.library.get("kind")), "items": h["items"], "see_all": tiles.see_all_of(h) if h.get("collection_ids") else None}
                for h in hubs
                if h.get("items")
            ]
        else:
            found, self.categories = api.together(
                lambda: self.session.get("/api/libraries/%d/collections" % lib),
                lambda: categories.listed(self.session),
            )
            self.collections = found.get("collections", [])

    def collection_groups(self) -> list:
        """The Collections tab's groups, filtered by Category."""
        every = categories.groups(self.collections or [], self.categories)
        self.category = categories.chosen(self.category, every)
        return categories.shown(self.collections or [], self.categories, self.category)

    def collection_chips(self) -> list:
        """(chip, whether it is shown, whether it is on, its label when on)
        for Category: where there are several to choose between, or one is
        chosen; never without collections."""
        every = categories.groups(self.collections or [], self.categories)
        found = next((c for c, _ in every if categories.key(c) == self.category), None)
        category_words = categories.title(found) if found is not None else ""
        return [
            (L.LIBRARY_CATEGORY, bool(self.collections) and (len(every) > 1 or self.category != categories.ALL), self.category != categories.ALL, category_words),
        ]

    def show(self, filled: bool) -> None:
        win = self.win
        win.put(L.LIBRARY_TITLE, self.library.get("name"))
        win.prop("pley.library.tab", self.tab)
        for tab, id_ in (("recommended", L.LIBRARY_RECOMMENDED), ("all", L.LIBRARY_ALL), ("collections", L.LIBRARY_COLLECTIONS)):
            offered = tab in self.tabs()
            win.visible(id_, offered and tab != self.tab)
            win.visible(id_ + 100, offered and tab == self.tab)
        if not filled:
            self.draw()
        if filled and self.last_focus:
            win.setFocusId(self.last_focus)
        else:
            win.setFocusId(self.first())

    def draw(self) -> None:
        win = self.win
        win.prop("pley.library.all", T("titles") if self.library.get("mixed") else T("library"))
        for shape in L.GRID_SHAPES:
            win.visible(L.grid_list(L.LIBRARY_GRID, shape), False)
        win.put(L.LIBRARY_EMPTY, "")
        # The chips row: the Library tab's, or the Collections tab's.
        # (Sort's twin is its descending chip.)
        hidden = (L.LIBRARY_CATEGORY,)
        if self.tab == "collections":
            # A category chosen that has gone since (deleted, emptied) is
            # let go before its chip is labeled.
            self.category = categories.chosen(self.category, categories.groups(self.collections or [], self.categories))
            hidden = (L.LIBRARY_SORT, L.LIBRARY_FILTER, L.LIBRARY_UNWATCHED, L.LIBRARY_GENRE, L.LIBRARY_YEAR)
            for chip, offered, on, text in self.collection_chips():
                win.visible(chip, offered and not on)
                win.visible(chip + 100, offered and on)
                win.put(chip + 100, text)
        for chip in hidden:
            win.visible(chip, False)
            win.visible(chip + 100, False)
        if self.tab == "all":
            sort_name = T(SORT_NAMES[self.sort])
            win.visible(L.LIBRARY_SORT, not self.descending)
            win.visible(L.LIBRARY_SORT_DOWN, self.descending)
            for control in (L.LIBRARY_SORT, L.LIBRARY_SORT_DOWN):
                win.put(control, sort_name)
            # Music and audiobooks only sort (TvLibraryScreen's chips); a
            # filter that is on shows its twin, with a check.
            music = self.library.get("kind") in SQUARE_KINDS
            win.put(L.LIBRARY_FILTER, T("filter"))
            for chip, on, text in self.chips():
                win.visible(chip, not music and not on)
                win.visible(chip + 100, not music and on)
                win.put(chip + 100, text)
            noun = library_noun(self.library)
            every = self.library.get("item_count")
            if self.filtered and every is not None and every >= self.total:
                # "23 of 342 movies"
                win.put(L.LIBRARY_COUNT, kodi.counted("count_of_" + noun, every) % (kodi.number(self.total), kodi.number(every)))
            else:
                win.put(L.LIBRARY_COUNT, kodi.count(noun, self.total))
            grid = win.c(L.grid_list(L.LIBRARY_GRID, self.shape))
            grid.reset()
            grid.addItems([self.tile(item) for item in self.items])
            win.visible(L.grid_list(L.LIBRARY_GRID, self.shape), bool(self.items))
            if not self.items:
                win.put(L.LIBRARY_EMPTY, T("no_matches") if self.filtered else T("library_empty"))
        elif self.tab == "recommended":
            self.rows.fill(self.hubs or [])
            self.rows.place(None, self.rows_top())
            if not self.hubs:
                win.put(L.LIBRARY_EMPTY, T("nothing_yet"))
        else:
            self.draw_collections()

    def draw_collections(self) -> None:
        """The Collections tab: by category, a row each (as the web's
        headings), or in the grid when one group shows, or more than the
        rows the page holds (the Category chip still picks one)."""
        win = self.win
        self.groups = self.collection_groups()
        if len(self.groups) > L.LIBRARY_SLOTS:
            self.groups = [(None, sorted((c for _, found in self.groups for c in found), key=lambda c: (c.get("title") or "").lower()))]
        count = sum(len(found) for _, found in self.groups)
        win.put(L.LIBRARY_COUNT, kodi.count("collections", count) if self.collections else "")
        single = self.groups[0][1] if len(self.groups) == 1 else []
        grid = win.c(L.grid_list(L.LIBRARY_GRID, "grid"))
        grid.reset()
        grid.addItems([collection_tile(self.session.base, c) for c in single])
        win.visible(L.grid_list(L.LIBRARY_GRID, "grid"), bool(single))
        base = self.session.base
        self.rows.fill(
            [
                {
                    "key": "category:%s" % categories.key(category),
                    "title": "%s  %s" % (categories.title(category), color(kodi.number(len(found)), themes.color("muted"))),
                    "shape": "poster",
                    "items": found,
                    "tile": lambda c: collection_tile(base, c),
                    "see_all": None,
                }
                for category, found in self.groups
            ]
            if len(self.groups) > 1
            else []
        )
        self.rows.place(None, self.rows_top())
        if not self.collections:
            win.put(L.LIBRARY_EMPTY, T("no_collections"))

    def first(self) -> int:
        if self.tab == "recommended" and self.hubs:
            return L.slot_list(L.LIBRARY_ROWS, 0, self.hubs[0]["shape"])
        grid = L.grid_list(L.LIBRARY_GRID, self.shape if self.tab == "all" else "grid")
        if self.tab == "all" and self.items:
            return grid
        if self.tab == "collections" and self.groups:
            if len(self.groups) == 1:
                return grid
            return L.slot_list(L.LIBRARY_ROWS, 0, "poster")
        return L.LIBRARY_ALL + (100 if self.tab == "all" else 0)

    def focused(self, control_id: int) -> None:
        """Rows below the screen's edge come up as focus reaches them, the
        ones above out of sight."""
        if self.tab == "all":
            return
        found = self.rows.find(control_id)
        if found is not None:
            self.rows.place(found[0] or None, self.rows_top(), self.rows_top())

    def rows_top(self) -> int:
        """Where the rows start: under the tabs on Recommended, under the
        chips on Collections."""
        return 200 if self.tab == "recommended" else 272

    def switch(self, tab: str) -> None:
        if tab == self.tab:
            return
        before, self.tab = self.tab, tab
        try:
            self.load()
        except api.ApiError as e:
            # The page stays on the tab it shows, and this one can be tried again.
            self.tab = before
            return self.win.toast(T("server_error") % e.message, 6)
        key = self.remembered_as()
        if key:
            kodi.remember(key, tab)
        self.show(False)

    def reload(self) -> None:
        try:
            self.load()
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        self.draw()

    def click(self, control_id: int) -> None:
        win = self.win
        tabs = {L.LIBRARY_RECOMMENDED: "recommended", L.LIBRARY_ALL: "all", L.LIBRARY_COLLECTIONS: "collections"}
        if control_id in tabs or control_id - 100 in tabs:
            return self.switch(tabs.get(control_id) or tabs[control_id - 100])
        if control_id in (L.LIBRARY_SORT, L.LIBRARY_SORT_DOWN):
            sorts = self.sorts()
            names = [T(SORT_NAMES[s]) for s in sorts]
            chosen = xbmcgui.Dialog().select(T("sort_by"), names, preselect=sorts.index(self.sort) if self.sort in sorts else 0)
            if chosen < 0:
                return
            if sorts[chosen] == self.sort:
                self.descending = not self.descending
            else:
                self.sort = sorts[chosen]
                self.descending = self.sort not in ("title",)
            self.reload()
            return win.setFocusId(L.LIBRARY_SORT_DOWN if self.descending else L.LIBRARY_SORT)
        if control_id in (L.LIBRARY_FILTER, L.LIBRARY_FILTER_ON):
            if self.filter_menu():
                self.refocus(L.LIBRARY_FILTER)
            return
        if control_id in (L.LIBRARY_UNWATCHED, L.LIBRARY_UNWATCHED_ON):
            self.watched = None if self.watched is False else False
            self.reload()
            return self.refocus(L.LIBRARY_UNWATCHED)
        if control_id in (L.LIBRARY_GENRE, L.LIBRARY_GENRE_ON):
            self.pick_genre()
            return self.refocus(L.LIBRARY_GENRE)
        if control_id in (L.LIBRARY_YEAR, L.LIBRARY_YEAR_ON):
            self.pick_year()
            return self.refocus(L.LIBRARY_YEAR)
        if control_id in (L.LIBRARY_CATEGORY, L.LIBRARY_CATEGORY_ON):
            return self.pick_category()
        if self.tab == "collections":
            found = self.rows.selected(control_id)
            if found is not None:
                return win.open(Grid.collection(win, found[2]))
        if self.tab == "recommended":
            found = self.rows.selected(control_id)
            if found is not None:
                win.open_item(found[2])
            return
        grid = win.c(control_id) if control_id in [L.grid_list(L.LIBRARY_GRID, s) for s in L.GRID_SHAPES] else None
        if grid is None:
            return
        at = grid.getSelectedPosition()
        if self.tab == "all" and 0 <= at < len(self.items):
            win.open_item(self.items[at])
        elif self.tab == "collections" and len(self.groups) == 1 and 0 <= at < len(self.groups[0][1]):
            win.open(Grid.collection(win, self.groups[0][1][at]))

    def pick_category(self) -> None:
        """Category: all, then each one the library's collections are in,
        in order, Other last."""
        every = categories.groups(self.collections or [], self.categories)
        choices = [categories.ALL] + [categories.key(c) for c, _ in every]
        names = [T("all_categories")] + [categories.title(c) for c, _ in every]
        current = choices.index(self.category) if self.category in choices else 0
        chosen = xbmcgui.Dialog().select(T("category"), names, preselect=current)
        if chosen >= 0:
            self.category = choices[chosen]
            self.draw()
        self.refocus_collection_chip(L.LIBRARY_CATEGORY)

    def refocus_collection_chip(self, chip: int) -> None:
        """Focus back on [chip], or its twin where that is the one shown;
        on the page's first when it is no longer offered."""
        for c, offered, on, _ in self.collection_chips():
            if c == chip and offered:
                return self.win.setFocusId(chip + 100 if on else chip)
        self.win.setFocusId(self.first())

    def filter_menu(self) -> bool:
        """Filter (TvLibraryPanel's): which titles to show, the genre, the
        year, the resolution and the dynamic range; then Clear filters and
        Save as… Whether the page stays, with what was chosen (Save as…
        opens the playlist it makes)."""
        shows = ((None, T("all")), (False, T("unwatched")), (True, T("mark_watched_short")))
        entries, actions = [], []
        for watched, name in shows:
            li = xbmcgui.ListItem(name, offscreen=True)
            li.select(self.watched is watched)
            entries.append(li)
            actions.append(lambda watched=watched: self.show_watched(watched))

        def entry(text, action):
            entries.append(xbmcgui.ListItem(text, offscreen=True))
            actions.append(action)

        # Kodi's select list draws one label: the value goes in it.
        entry(T("label_value") % (T("genre"), self.genre or T("any_genre")), self.pick_genre)
        entry(T("label_value") % (T("year"), self.year or T("any_year")), self.pick_year)
        try:
            listed = self.filter_options()
        except api.ApiError:
            # Without them; Genre's and Year's pickers say what is wrong.
            listed = {}
        # The resolution and the dynamic range where the library's titles
        # differ in them (the server lists two or more), or one is chosen,
        # so it can be changed or cleared. Music has none.
        quality = QUALITY_FILTERS.items() if self.library.get("kind") != "music" else ()
        for field, (key, named) in quality:
            names = named()
            value = getattr(self, field)
            if value or named_tokens(listed.get(key), names):
                entry(T("label_value") % (T(field), names.get(value) or T("any_" + field)), lambda field=field: self.pick_quality(field))
        if self.filtered:
            entry(T("clear_filters"), self.clear_filters)
            entry(T("save_as"), self.save_as)
        current = next(i for i, (watched, _) in enumerate(shows) if self.watched is watched)
        chosen = xbmcgui.Dialog().select(T("filter"), entries, preselect=current)
        if chosen < 0:
            return False
        actions[chosen]()
        return actions[chosen] != self.save_as

    def show_watched(self, watched) -> None:
        self.watched = watched
        self.reload()

    def clear_filters(self) -> None:
        self.watched, self.genre, self.year, self.resolution, self.dynamic_range = None, None, None, None, None
        self.reload()

    def filter_options(self) -> dict:
        if self.filters is None:
            self.filters = self.session.get("/api/libraries/%d/filters" % self.library["id"])
        return self.filters

    def pick_genre(self) -> None:
        try:
            options = self.filter_options().get("genres") or []
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        current = options.index(self.genre) + 1 if self.genre in options else 0
        chosen = xbmcgui.Dialog().select(T("genre"), [T("any_genre")] + options, preselect=current)
        if chosen >= 0:
            self.genre = options[chosen - 1] if chosen else None
            self.reload()

    def pick_year(self) -> None:
        try:
            options = [str(y) for y in self.filter_options().get("years") or []]
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        current = options.index(str(self.year)) + 1 if str(self.year) in options else 0
        chosen = xbmcgui.Dialog().select(T("year"), [T("any_year")] + options, preselect=current)
        if chosen >= 0:
            self.year = int(options[chosen - 1]) if chosen else None
            self.reload()

    def pick_quality(self, field: str) -> None:
        """Resolution or Dynamic range: none, then what the library's titles
        have, best first ("4K", "1080p"; "HDR", "Dolby Vision")."""
        key, named = QUALITY_FILTERS[field]
        names = named()
        try:
            options = named_tokens(self.filter_options().get(key), names)
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        value = getattr(self, field)
        current = options.index(value) + 1 if value in options else 0
        chosen = xbmcgui.Dialog().select(T(field), [T("any_" + field)] + [names[o] for o in options], preselect=current)
        if chosen >= 0:
            setattr(self, field, options[chosen - 1] if chosen else None)
            self.reload()

    def save_as(self) -> None:
        """Save these filters: a smart playlist of this library that keeps
        up with it by itself; it opens once made."""
        title = xbmcgui.Dialog().input(T("save_filters")).strip()
        if not title:
            return
        body = {"title": title, "smart_filter": self.smart_filter(), "library_id": self.library["id"]}
        try:
            made = self.session.client.post("/api/playlists", body)
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        self.win.open(Playlist(self.win, made))

    def moved(self, control_id: int, action: int) -> None:
        if self.tab != "all" or control_id != L.grid_list(L.LIBRARY_GRID, self.shape) or self.loading:
            return
        at = self.win.c(control_id).getSelectedPosition()
        if at >= len(self.items) - 3 * 7 and len(self.items) < self.total:
            self.more()

    def more(self) -> None:
        """The next titles, before focus reaches the grid's end."""
        self.loading = True
        offset = len(self.items)
        lib = self.library["id"]

        def done(page):
            self.loading = False
            found = page.get("items", [])
            if not found or len(self.items) != offset:
                return
            self.items += found
            # Kodi selects the first tile again as it takes more of them:
            # focus goes back to the one it was on.
            grid = self.win.c(L.grid_list(L.LIBRARY_GRID, self.shape))
            at = grid.getSelectedPosition()
            grid.addItems([self.tile(item) for item in found])
            grid.selectItem(at)

        def failed():
            # Asked again as focus moves on.
            self.loading = False

        self.win.later(lambda: self.session.get("/api/libraries/%d/items" % lib, **self.query(offset)), done, failed)

    def menu(self, control_id: int) -> None:
        if self.tab == "all" and control_id == L.grid_list(L.LIBRARY_GRID, self.shape):
            at = self.win.c(control_id).getSelectedPosition()
            if 0 <= at < len(self.items):
                self.win.tile_menu(self.items[at])
        elif self.tab == "recommended":
            found = self.rows.selected(control_id)
            if found is not None and found[2].get("kind") != "seeall":
                self.win.tile_menu(found[2], continue_watching=found[1]["key"].startswith("continue"))

    def refresh(self) -> None:
        win = self.win
        focus = win.getFocusId()
        at = win.c(focus).getSelectedPosition() if focus in [L.grid_list(L.LIBRARY_GRID, s) for s in L.GRID_SHAPES] else -1
        found = self.rows.selected(focus) if self.tab != "all" else None
        in_row = win.c(focus).getSelectedPosition() if found is not None else -1
        self.load_again()
        self.draw()
        if found is not None:
            return self.keep_row(found, in_row)
        if at >= 0:
            shown = self.items if self.tab == "all" else self.groups[0][1] if len(self.groups) == 1 else []
            if self.tab == "collections" and not shown:
                # The collections are rows now, or gone: not the hidden grid.
                return win.setFocusId(self.first())
            win.setFocusId(focus)
            win.c(focus).selectItem(min(at, max(len(shown) - 1, 0)))

    def keep_row(self, found: tuple, at: int) -> None:
        """Focus back on the row it was on (by its key), placed as it was,
        and on the same tile, or its neighbor when it went: drawing again
        put the rows back from the top. The page's first when the row went."""
        _, row, item = found
        i = next((n for n, r in enumerate(self.rows.rows) if r["key"] == row["key"]), None)
        if i is None:
            return self.win.setFocusId(self.first())
        now = self.rows.rows[i]
        ids = [x.get("id") for x in now["items"]]
        last = len(ids) - (0 if now.get("see_all") is not None else 1)
        if item.get("kind") == "seeall":
            at = last
        elif item.get("id") in ids:
            at = ids.index(item.get("id"))
        self.rows.place(i or None, self.rows_top(), self.rows_top())
        self.rows.focus(i, max(min(at, last), 0))


def chapter_tile(base: str, book: dict, chapter: dict) -> xbmcgui.ListItem:
    """A chapter of a book in one file: its number and name, where it
    starts, and the book's cover."""
    at = chapter["at"]
    li = xbmcgui.ListItem("%d. %s" % (at + 1, books.chapter_title(chapter, at)), words.clock(chapter["start_ms"]) or "0:00", offscreen=True)
    found = tiles.picture(base, book, "episode")
    if found:
        li.setArt({"tile": found})
    tiles.placeholder(li, book.get("title") or "", "audiobook")
    li.setProperty("kind", "chapter")
    return li


def collection_line(collection: dict) -> str:
    """What a collection's page says under its name: its category (none for
    Other), then its summary."""
    return " · ".join(part for part in (categories.said(collection), collection.get("summary")) if part)


def collection_tile(base: str, collection: dict) -> xbmcgui.ListItem:
    li = xbmcgui.ListItem(collection.get("title") or "", kodi.count("titles", collection["item_count"]) if collection.get("item_count") is not None else "", offscreen=True)
    # Without a poster of its own, the server sends its titles' (a redirect).
    url = collection.get("poster_url") or "/api/collections/%d/images/poster" % collection["id"]
    found = image(base, url, tiles.WIDTHS["grid"])
    if found:
        li.setArt({"tile": found})
    tiles.placeholder(li, collection.get("title") or "")
    return li


class Search(Screen):
    """Search (TvSearchScreen): the field, then what was found, by kind;
    where this profile may ask, Discover after them: titles
    the libraries don't have, looked for beside their search and never
    waited for, their row coming once they do, or saying why TMDB refused."""

    name = "search"
    rail = "search"

    def __init__(self, win: Window):
        super().__init__(win)
        self.query = ""
        self.found = []
        # The Discover row's titles (None: not looked for, or on their way), why TMDB
        # refused (requests.problem), whether they are on their way, and the
        # searches made (an older one's titles come too late).
        self.tmdb = None
        self.refused = None
        self.looking = False
        self.asked = 0
        self.rows = Rows(win, L.SEARCH_ROWS, L.SEARCH_SLOTS, ("poster", "episode", "person", "square", "channel"))

    def show(self, filled: bool) -> None:
        win = self.win
        win.put(L.SEARCH_FIELD, self.query or color(T("search_hint"), themes.color("muted")))
        if not filled:
            self.draw()
        win.setFocusId(self.last_focus if filled and self.last_focus else L.SEARCH_FIELD)

    def model(self) -> list:
        """The libraries' rows, then Discover (in a slot of its own)."""
        return self.found + ([self.tmdb_row()] if self.tmdb or self.refused else [])

    def tmdb_row(self) -> dict:
        """The Discover row, its See all opening Discover's results for the
        words. TMDB refused: why, in its
        title, and Try again where it may help; else See all, where the
        results' page says more."""
        base = self.session.base
        row = {
            "key": "tmdb",
            "title": T("discover"),
            "shape": "poster",
            "items": self.tmdb or [],
            "tile": lambda title: tiles.discover(base, title, tmdb_caption(title)),
            "see_all": self.query,
        }
        if self.refused:
            title, _, retry = self.refused
            row["title"] += " · " + color(title, themes.color("danger"))
            if retry:
                row["see_all_label"] = T("try_again")
        return row

    def draw(self) -> None:
        self.rows.fill(self.model())
        self.place(self.focused_row())
        self.say()

    def focused_row(self):
        found = self.rows.find(self.win.getFocusId())
        return found[0] if found is not None else None

    def say(self) -> None:
        """What the page says over its rows: what to look for; that nothing
        was found; that the libraries have nothing, over Discover."""
        if not self.query:
            title, body = T("search_empty"), T("search_empty_body")
        elif self.found:
            title, body = "", ""
        elif self.tmdb or self.refused or self.looking:
            title, body = T("nothing_in_libraries"), ""
        else:
            title, body = T("nothing_found_for") % self.query, ""
        self.win.put(L.SEARCH_EMPTY_TITLE, title)
        self.win.put(L.SEARCH_EMPTY_BODY, body)

    def top(self) -> int:
        """Where the rows start: under the field (not an info block), or
        under "Nothing in your libraries matches"."""
        return 320 if self.query and not self.found else 200

    def place(self, focused=None) -> None:
        """The rows down from the top; with row `focused` focused, from it,
        the ones above out of sight."""
        y = self.top()
        for i, row in enumerate(self.rows.rows):
            group = L.slot(L.SEARCH_ROWS, i)
            if focused is not None and i < focused:
                self.win.place(group, 0, -2 * L.HEIGHT)
                continue
            self.win.place(group, 0, y)
            y += L.row_height(L.SHAPES[row["shape"]]) + L.ROW_GAP

    def search(self, query: str, again: bool = False) -> None:
        """What `query` finds; `again`: the same search, the Discover row kept
        until its titles come again."""
        self.query = query.strip()
        self.found = []
        self.asked += 1
        self.looking = False
        asks = bool(self.query) and requests.may_ask(self.win.requests_summary(ask=False))
        if not again or not asks:
            self.tmdb = None
            self.refused = None
        if self.query:
            if asks:
                self.look_on_tmdb()
            try:
                answer = self.session.get("/api/search", q=self.query, limit=api.SEARCH_LIMIT, summaries=1)
            except api.ApiError:
                # The page stays as it was: the Discover row's titles aren't put under it.
                self.asked += 1
                raise
            items = answer.get("items", [])
            by_kind = lambda kinds: [i for i in items if i.get("kind") in kinds]  # noqa: E731
            for title, kinds, shape in (
                (T("movies"), ("movie",), "poster"),
                (T("shows"), ("show", "season"), "poster"),
                (T("episodes"), ("episode",), "episode"),
                (T("music"), ("artist", "album", "track"), "square"),
                (T("audiobooks"), ("audiobook",), "square"),
            ):
                found = by_kind(kinds)
                if found:
                    self.found.append({"key": title, "title": title, "shape": shape, "items": found})
            # The rows in the order the server first lists their kinds: it puts
            # the titles whose names were typed before those found by their
            # summary, so the show named comes before movies about it.
            self.found.sort(key=lambda row: items.index(row["items"][0]))
            # After the titles, Live TV's channels, by name, number or what's
            # on (a server with Live TV open to this profile), then people,
            # as on the other apps; the closest matches first in each.
            channels = answer.get("channels") or []
            if channels:
                self.found.append({"key": "channels", "title": T("live_tv"), "shape": "channel", "items": channels})
            people = answer.get("people") or []
            if people:
                self.found.append({"key": "people", "title": T("people"), "shape": "person", "items": people})
        self.win.put(L.SEARCH_FIELD, self.query or color(T("search_hint"), themes.color("muted")))
        self.draw()

    def look_on_tmdb(self) -> None:
        """GET /api/discover/search?missing=1, beside the libraries' search,
        for the words as the server takes them."""
        asked, query = self.asked, requests.search_text(self.query)
        self.looking = True

        def look():
            try:
                return self.session.get("/api/discover/search", q=query, missing=1)
            except api.ApiError as e:
                if e.code in AWAY:
                    raise
                # Refused (TMDB away, its key, no access): said in the Discover row.
                return e

        def took(answer, found=None):
            if asked != self.asked:
                return
            refused = answer if isinstance(answer, api.ApiError) else None
            if found is None:
                found = [] if refused else [t for t in (answer or {}).get("results") or [] if isinstance(t, dict)]
            self.looking = False
            self.tmdb = found[:FOUND_SHOWN]
            self.refused = None
            if refused is not None:
                manage = requests.manages(self.win.requests_summary(ask=False))
                self.refused = requests.problem(refused, T, manage, now=time.time())
            if self.win.owner.get(self.name) is self:
                # Drawn even under another page: Back finds it there.
                self.came()

        # No answer (the server or the service away): the libraries' rows alone.
        self.win.later(look, took, lambda: took(None, []))

    def came(self) -> None:
        """The Discover row's titles (or its refusal) came: their row after the
        libraries', theirs and focus left as they are."""
        rows = self.rows.rows
        at = next((i for i, row in enumerate(rows) if row["key"] == "tmdb"), None)
        if at is not None and self.tmdb:
            # Searched again (something was asked for): its badges anew.
            listed = self.win.c(L.slot_list(L.SEARCH_ROWS, at, "poster"))
            position = listed.getSelectedPosition()
            rows[at] = self.tmdb_row()
            self.rows.fill_slot(at)
            if position > 0:
                listed.selectItem(min(position, len(self.tmdb)))
        elif at is not None:
            return self.draw()
        elif not self.tmdb and not self.refused:
            # Nothing found there.
            return self.say()
        else:
            # The last slot is kept for it: the libraries fill the others at most.
            self.rows.append(self.tmdb_row())
        self.place(self.focused_row())
        self.say()

    def click(self, control_id: int) -> None:
        win = self.win
        if control_id == L.SEARCH_FIELD:
            typed = xbmcgui.Dialog().input(T("search"), defaultt=self.query)
            if typed is None:
                return
            try:
                self.search(typed)
            except api.ApiError as e:
                return win.toast(T("server_error") % e.message, 6)
            if self.found:
                self.rows.focus(0)
            return
        found = self.rows.selected(control_id)
        if found is not None and found[1]["key"] == "channels":
            # A channel plays, the others found queued: Next and Previous.
            channels = found[1]["items"]
            return play_channels(self.session.base, channels, next(i for i, c in enumerate(channels) if c is found[2]))
        if found is not None and found[1]["key"] == "tmdb":
            return self.open_title(found[2])
        if found is not None:
            item = dict(found[2])
            if found[1]["key"] == "people":
                item["kind"] = "person"
            win.open_item(item)

    def open_title(self, title: dict) -> None:
        """A title found on TMDB: the library's page where one has it, else
        its main action (the plugin's); See all: Discover's
        results for the same words, in Kodi's lists; Try again: TMDB is
        asked again, the row as it is until it answers."""
        if title.get("kind") == "seeall":
            if self.refused and self.refused[2]:
                return self.look_on_tmdb()
            return self.win.leave_for_listing(route="discover_search", q=self.query)
        if title.get("item_id") and title.get("status") in ("library", "partial"):
            return self.win.open(Item(self.win, title["item_id"]))
        run_plugin(route="title", kind="show" if title.get("kind") == "show" else "movie", tmdb=title.get("tmdb_id"))

    def focused(self, control_id: int) -> None:
        found = self.rows.find(control_id)
        if found is not None:
            self.place(found[0])
        elif control_id == L.SEARCH_FIELD:
            self.place()

    def menu(self, control_id: int) -> None:
        found = self.rows.selected(control_id)
        if found is None or found[1]["key"] in ("people", "channels"):
            return
        title = found[2]
        if found[1]["key"] != "tmdb":
            return self.win.tile_menu(title)
        if title.get("kind") == "show" and title.get("item_id") and title.get("status") == "partial":
            # OK opens the library's seasons; more of them are asked for here.
            tmdb = title.get("tmdb_id")
            self.win.choose([(T("request_more_seasons"), lambda: run_plugin(route="title", kind="show", tmdb=tmdb, more=1))])

    def refresh(self) -> None:
        if not self.query:
            return
        focus = self.win.getFocusId()
        at = self.win.c(focus).getSelectedPosition() if self.rows.find(focus) is not None else 0
        self.search(self.query, again=True)
        if at > 0 and self.rows.find(focus) is not None:
            # Focus stays on the tile it was on (a title just asked for).
            self.win.c(focus).selectItem(at)


def tmdb_caption(title: dict) -> str:
    """Under a TMDB title's poster: its badge, else its year and kind."""
    words_, tint = requests.badge(title, T)
    # In the theme shown: requests.py's colors are Kodi's lists'.
    badge = requests.colored(words_, themes.color(requests.STAGE_TOKENS.get(tint, "muted")) if tint else None)
    if badge:
        return badge
    year = str(title["year"]) if title.get("year") else ""
    return " · ".join(p for p in (year, T("show") if title.get("kind") == "show" else T("movie")) if p)


class Grid(Screen):
    """A page of tiles: playlists, a playlist, collections, a collection,
    a person's titles."""

    name = "grid"

    def __init__(self, win: Window, title: str, loader, shape: str = "grid", rail=None, opener=None, empty: str = "", subtitle: str = "", menu_for=None):
        super().__init__(win)
        self.title = title
        self.loader = loader
        self.shape = shape
        self.rail = rail
        self.opener = opener
        self.empty = empty
        self.subtitle = subtitle
        # An entry's actions, when they aren't a title's (playlists').
        self.menu_for = menu_for
        self.entries = []
        self.items = []

    @classmethod
    def playlists(cls, win: Window):
        def load():
            return win.session.get("/api/playlists").get("playlists", [])

        def tile(playlist):
            li = xbmcgui.ListItem(playlist.get("title") or "", kodi.count("items", playlist.get("item_count", 0)), offscreen=True)
            artwork = playlist.get("artwork") or []
            if artwork:
                li.setArt({"tile": image(win.session.base, artwork[0], tiles.WIDTHS["wide"])})
            # A playlist of music takes music's glyph, one of video the logo's play.
            tiles.placeholder(li, playlist.get("title") or "", "track" if playlist.get("kind") == "audio" else None)
            return li

        def menu_for(playlist):
            return [(T("rename_playlist"), lambda: win.rename_playlist(playlist)), (T("delete_playlist"), lambda: win.delete_playlist(playlist))]

        return cls(win, T("playlists"), (load, tile), "wide", "playlists", lambda p: win.open(Playlist(win, p)), T("no_playlists"), menu_for=menu_for)

    @classmethod
    def collections(cls, win: Window):
        def load():
            found = []
            videos = [lib for lib in win.libraries if lib.get("kind") in ("movies", "shows")]
            answers = api.together(*[lambda lib=lib: win.session.get("/api/libraries/%d/collections" % lib["id"]) for lib in videos]) if videos else []
            for answer in answers:
                found += answer.get("collections", [])
            return sorted(found, key=lambda c: (c.get("title") or "").lower())

        return cls(win, T("collections"), (load, lambda c: collection_tile(win.session.base, c)), "grid", "collections", lambda c: win.open(Grid.collection(win, c)), T("no_collections"))

    @classmethod
    def collection(cls, win: Window, collection: dict):
        """A collection: its titles, its category and summary under its name
        (as the server answers them: a row's See all knows only its id)."""

        def load():
            found = win.session.get("/api/collections/%d" % collection["id"], summaries=1)
            page.title = found.get("title") or page.title
            page.subtitle = collection_line(found)
            return found.get("items", [])

        page = cls(win, collection.get("title") or "", (load, None), "grid", opener=win.open_item, subtitle=collection_line(collection))
        return page

    @classmethod
    def merged(cls, win: Window, ids: list, title: str):
        """A Home row of several collections of one title, one a library's
        (the web's merged collection page): all their titles, and the
        libraries they come from under its name."""

        def load():
            found = win.session.get("/api/collections/merged", ids=",".join(str(i) for i in ids), summaries=1)
            items = found.get("items", [])
            page.title = found.get("title") or page.title
            names = {lib["id"]: lib.get("name") for lib in win.libraries}
            libraries = [names[c["library_id"]] for c in found.get("collections", []) if names.get(c.get("library_id"))]
            page.subtitle = " · ".join([kodi.count("titles", len(items))] + libraries)
            return items

        page = cls(win, title, (load, None), "grid", opener=win.open_item)
        return page

    @classmethod
    def person(cls, win: Window, person: dict):
        def load():
            found = win.session.get("/api/people/%d" % int(person["id"]))
            return [credit["item"] for credit in found.get("credits", [])]

        return cls(win, person.get("name") or person.get("title") or "", (load, None), "grid", opener=win.open_item, subtitle=T("known_for"))

    def load(self) -> None:
        self.entries = self.loader[0]()
        if self.shape == "wide" and self.loader[1] is None and self.entries:
            kinds = {e.get("kind") for e in self.entries}
            self.shape = "wide" if kinds <= {"episode", "extra"} else "square" if kinds <= {"track", "album", "artist"} else "grid"

    def show(self, filled: bool) -> None:
        win = self.win
        win.put(L.GRID_TITLE, self.title)
        win.put(L.GRID_SUBTITLE, clamp(self.subtitle, 27, 1500, 1))
        if not filled:
            self.draw()
        if filled and self.last_focus:
            win.setFocusId(self.last_focus)
        elif self.entries:
            win.setFocusId(L.grid_list(L.GRID_LISTS, self.shape))
        else:
            # Nothing on the page takes focus: the rail, on the page's entry.
            win.focus_rail()

    def draw(self) -> None:
        win = self.win
        for shape in L.GRID_SHAPES:
            win.visible(L.grid_list(L.GRID_LISTS, shape), False)
        grid = win.c(L.grid_list(L.GRID_LISTS, self.shape))
        grid.reset()
        make = self.loader[1] or (lambda item: tiles.tile(self.session.base, item, self.shape))
        grid.addItems([make(entry) for entry in self.entries])
        grid.setVisible(bool(self.entries))
        win.put(L.GRID_EMPTY, "" if self.entries else self.empty)

    def click(self, control_id: int) -> None:
        if control_id != L.grid_list(L.GRID_LISTS, self.shape):
            return
        at = self.win.c(control_id).getSelectedPosition()
        if 0 <= at < len(self.entries) and self.opener:
            self.opener(self.entries[at])

    def menu(self, control_id: int) -> None:
        if control_id != L.grid_list(L.GRID_LISTS, self.shape):
            return
        at = self.win.c(control_id).getSelectedPosition()
        if not 0 <= at < len(self.entries):
            return
        if self.menu_for is not None:
            self.win.choose(self.menu_for(self.entries[at]))
            try:
                self.refresh()
            except api.ApiError as e:
                self.win.toast(T("server_error") % e.message, 6)
        elif self.loader[1] is None:
            self.win.tile_menu(self.entries[at])

    def refresh(self) -> None:
        focus = self.win.getFocusId()
        grid = L.grid_list(L.GRID_LISTS, self.shape)
        at = self.win.c(grid).getSelectedPosition() if focus == grid else -1
        self.load_again()
        self.draw()
        if at >= 0 and self.entries:
            self.win.setFocusId(grid)
            self.win.c(grid).selectItem(min(at, len(self.entries) - 1))
        elif at >= 0:
            # The last one went: focus mustn't stay on the hidden grid.
            self.win.focus_rail()


class Playlist(Grid):
    """A playlist (the web's PlaylistPage): its titles, a music playlist's
    tracks playing on from the one chosen. A title's menu edits the
    playlist too: Move up, Move down and Remove from playlist (not a smart
    playlist's, which fills itself), Rename playlist and Delete playlist."""

    def __init__(self, win: Window, playlist: dict):
        super().__init__(win, playlist.get("title") or "", (self.fetch, None), "wide", opener=win.open_item)
        self.playlist = playlist
        self.listed = []

    def fetch(self) -> list:
        found = self.session.get("/api/playlists/%d" % self.playlist["id"], summaries=1)
        self.take(found)
        return self.entries

    def take(self, found: dict) -> None:
        """The playlist as the server answered it."""
        self.playlist = found
        self.title = found.get("title") or self.title
        self.listed = found.get("entries") or []
        self.entries = [e["item"] for e in self.listed]
        self.empty = T("smart_playlist_empty") if found.get("smart_filter") else T("playlist_empty")

    def click(self, control_id: int) -> None:
        if control_id != L.grid_list(L.GRID_LISTS, self.shape):
            return
        at = self.win.c(control_id).getSelectedPosition()
        if not 0 <= at < len(self.entries):
            return
        if self.playlist.get("kind") == "audio":
            return self.win.play_music(self.playlist, at=at, tracks=self.entries)
        self.win.open_item(self.entries[at])

    def menu(self, control_id: int) -> None:
        if control_id != L.grid_list(L.GRID_LISTS, self.shape):
            return
        at = self.win.c(control_id).getSelectedPosition()
        if not 0 <= at < len(self.entries):
            return
        edits = []
        if not self.playlist.get("smart_filter"):
            if at > 0:
                edits.append((T("move_up"), lambda: self.move(at, at - 1)))
            if at + 1 < len(self.entries):
                edits.append((T("move_down"), lambda: self.move(at, at + 1)))
            edits.append((T("remove_from_playlist"), lambda: self.remove(at)))
        edits += [(T("rename_playlist"), self.rename), (T("delete_playlist"), self.delete)]
        self.win.tile_menu(self.entries[at], extra=edits)

    def move(self, at: int, to: int) -> None:
        ids = [e["entry_id"] for e in self.listed]
        ids.insert(to, ids.pop(at))
        self.redraw(self.session.client.put("/api/playlists/%d/order" % self.playlist["id"], {"entry_ids": ids}), to)

    def remove(self, at: int) -> None:
        self.session.client.delete("/api/playlists/%d/items/%d" % (self.playlist["id"], self.listed[at]["entry_id"]))
        self.redraw(None, at)

    def redraw(self, found, at: int) -> None:
        """The playlist as it is now (`found`, else asked again), focus on
        `at` (or the one before, past its end)."""
        if found and "entries" in found:
            self.take(found)
        else:
            self.load()
        self.draw()
        grid = L.grid_list(L.GRID_LISTS, self.shape)
        if self.entries:
            self.win.setFocusId(grid)
            self.win.c(grid).selectItem(min(at, len(self.entries) - 1))
        else:
            self.win.focus_rail()

    def rename(self) -> None:
        title = self.win.rename_playlist(self.playlist)
        if title:
            self.title = self.playlist["title"] = title
            self.win.put(L.GRID_TITLE, title)

    def delete(self) -> None:
        if self.win.delete_playlist(self.playlist):
            self.win.back()
            if isinstance(self.win.screen, Grid):
                # The playlists, without this one.
                self.win.screen.refresh()


class Live(Screen):
    """Live TV (livetv.py), as the web lays it out: the
    categories (Recordings, while there are some, Search, Favorites,
    Recently watched, All channels, then the groups, those of a region
    gathered under it), the channels of the one focus rests on by number
    with what's on now, and beside them the focused channel's program now and next. Channels come
    a page at a time as the list is scrolled: a lineup can have tens of
    thousands. A channel plays in Kodi's player with its category's
    channels in the queue, so Next and Previous change channel within it.
    Menu and Info: its favorite and schedule; number keys go to a channel.
    Recordings opens its own page over this one; without channels, Live TV
    is that page alone (`alone`), and nothing of the lineup is asked for."""

    name = "live"
    rail = "live"
    # What's on is redrawn this often near focus; a channel whose
    # program ended is asked for again.
    TICK = 30
    # Number keys typed this close together make one number.
    TYPING = 1.5
    # Rows either side of focus kept up to date.
    AROUND = 20
    # The next page is asked for this close to the end of those in.
    AHEAD = 30

    def __init__(self, win: Window):
        super().__init__(win)
        self.lineup = {}
        # The category shown: ("all"|"favorites"|"recent"|"group"|"search", group or query).
        key = self.remembered_as()
        kept = kodi.remembered(key, "all") if key else "all"
        kind, _, group = kept.partition(":")
        self.category = (kind, group or None) if kind in ("all", "favorites", "recent", "group") else ("all", None)
        self.entries = []
        self.open_regions = set()
        # The channels in the list: those from `offset` in the category, of `total`.
        self.offset = 0
        self.total = 0
        self.shown = []
        self.asked = 0
        self.loading = False
        self.timer = None
        self.typed = ""
        self.typed_timer = None
        # The recordings, in this page's place, where there are no channels.
        self.alone = None

    def remembered_as(self):
        """Where the category is remembered: the server and the profile, as
        a library's tab (the web keeps its own in the browser)."""
        server = kodi.setting("server_id") or kodi.setting("server_url")
        profile = self.win.me.get("id")
        if not server or profile is None:
            return None
        return "live_tab/%s/%s" % (server, profile)

    # ------------------------------------------------------------ the server

    @property
    def group(self):
        """The group shown, when it is one: names in it leave out its region."""
        return self.category[1] if self.category[0] == "group" else None

    def page(self, offset: int = 0, around=None, category=None) -> dict:
        kind, value = category or self.category
        if kind == "search":
            return livetv.browse(self.session.client, "all", query=value, offset=offset, around=around)
        return livetv.browse(self.session.client, kind, value if kind == "group" else None, offset=offset, around=around)

    def load(self) -> None:
        if livetv.opens(self.win.live) == "recordings":
            alone = Recordings(self.win)
            alone.load()
            # Once it loaded, as Home shows it in its place: not when the
            # server didn't answer.
            self.alone = alone
            return
        self.lineup = livetv.groups(self.session.client)
        self.settle()
        self.take(self.page())

    def take(self, found: dict) -> None:
        self.offset, self.total, self.shown = found["offset"], found["total"], list(found["channels"])

    def settle(self) -> None:
        """All channels where the category went (the last favorite gone, a
        group hidden)."""
        kind, group = self.category
        names = {g["name"] for g in self.lineup.get("groups") or []}
        if (kind == "group" and group not in names) or (kind in ("favorites", "recent") and not self.lineup.get(kind)):
            self.category = ("all", None)

    def instead(self):
        if self.alone is not None:
            return self.alone
        if self.lineup.get("total"):
            return None
        admin = bool(self.win.me.get("is_admin"))
        notice = Notice(self.win, T("no_channels"), T("no_channels_admin" if admin else "no_channels_body"), retry=self)
        notice.rail = "live"
        return notice

    # --------------------------------------------------------------- drawing

    def show(self, filled: bool) -> None:
        win = self.win
        if not filled:
            self.draw_categories(select=True)
            self.draw()
        elif self.has_recordings() != self.lists_recordings():
            # They came or went while another page covered this one.
            self.draw_categories()
        self.wait()
        if filled and self.last_focus:
            win.setFocusId(self.last_focus)
        else:
            win.setFocusId(self.first())

    def first(self) -> int:
        return L.LIVE_LIST if self.shown else L.LIVE_CATEGORIES

    def has_recordings(self) -> bool:
        return "recordings" in livetv.views(self.win.live)

    def lists_recordings(self) -> bool:
        """Whether Recordings is atop the categories drawn."""
        return bool(self.entries) and self.entries[0]["key"] == ("recordings", None)

    def category_entries(self) -> list:
        """The categories as the list shows them: a region's groups after
        it while it is open (and while one of them is shown)."""
        lineup = self.lineup
        search = {"key": ("search", None), "label": T("search_channels"), "count": None}
        out = [{"key": ("recordings", None), "label": T("recordings"), "count": None}] if self.has_recordings() else []
        out.append(search)
        if self.category[0] == "search":
            # What was looked for, marked as the category shown.
            search.update(key=self.category, label=T("quoted") % self.category[1], count=self.total)
            # The groups whose names match, to go to (the web's).
            for group in livetv.matching_groups(lineup.get("groups") or [], self.category[1]):
                out.append({"key": ("group", group["name"]), "label": livetv.group_name(group), "count": group.get("count"), "inner": True})
        if lineup.get("favorites"):
            out.append({"key": ("favorites", None), "label": T("favourites"), "count": lineup["favorites"]})
        if lineup.get("recent"):
            out.append({"key": ("recent", None), "label": T("recently_watched"), "count": lineup["recent"]})
        out.append({"key": ("all", None), "label": T("all_channels"), "count": lineup.get("total") or 0})
        for entry in livetv.group_tree(lineup.get("groups") or []):
            if entry["kind"] == "group":
                group = entry["group"]
                out.append({"key": ("group", group["name"]), "label": livetv.group_name(group), "count": group.get("count")})
                continue
            region = entry["region"]
            opened = region in self.open_regions
            out.append({"key": ("region", region), "label": region, "count": entry["count"], "region": True, "open": opened})
            if opened:
                for group in entry["groups"]:
                    out.append({"key": ("group", group["name"]), "label": group.get("label") or group["name"], "count": group.get("count"), "inner": True})
        return out

    def draw_categories(self, select: bool = False) -> None:
        """The categories' list, the one shown marked; `select`: focus on it."""
        win = self.win
        found = win.c(L.LIVE_CATEGORIES)
        at = found.getSelectedPosition()
        if select and self.group:
            # The region of the group shown opens with it.
            region = next((g.get("region") for g in self.lineup.get("groups") or [] if g["name"] == self.group), None)
            if region:
                self.open_regions.add(region)
        listed = self.lists_recordings()
        self.entries = self.category_entries()
        if at >= 0 and self.lists_recordings() != listed:
            # Recordings came atop the categories, or went: the others move
            # by one, and focus with them.
            at += -1 if listed else 1
            # It was on Recordings, gone: on the category shown.
            select = select or at < 0
        items = []
        for entry in self.entries:
            li = xbmcgui.ListItem(entry["label"], "{:,}".format(entry["count"]) if entry["count"] is not None else "", offscreen=True)
            li.setProperty("chosen", "1" if entry["key"] == self.category else "")
            li.setProperty("region", ("open" if entry.get("open") else "closed") if entry.get("region") else "")
            li.setProperty("inner", "1" if entry.get("inner") else "")
            items.append(li)
        found.reset()
        found.addItems(items)
        keys = [e["key"] for e in self.entries]
        if select and self.category in keys:
            found.selectItem(keys.index(self.category))
        elif 0 <= at < len(items):
            found.selectItem(at)

    def draw(self, keep=None) -> None:
        """The category's channels in; `keep`: the channel to stay on."""
        win = self.win
        began = time.perf_counter()
        now = time.time()
        found = win.c(L.LIVE_LIST)
        found.reset()
        found.addItems([channel_row(self.session.base, channel, now, None, self.group) for channel in self.shown])
        ids = [c["id"] for c in self.shown]
        if keep in ids:
            found.selectItem(ids.index(keep))
        kind, value = self.category
        if kind == "group":
            heading = livetv.group_name(next((g for g in self.lineup.get("groups") or [] if g["name"] == value), {"label": value}))
        else:
            heading = {"all": T("all_channels"), "favorites": T("favourites"), "recent": T("recently_watched")}.get(kind) or T("quoted") % value
        win.put(L.LIVE_HEADING, heading)
        win.put(L.LIVE_COUNT, kodi.count("channels", self.total) if self.total else "")
        win.put(L.LIVE_EMPTY, "" if self.shown else T("nothing_found") if kind == "search" else T("no_channels"))
        kodi.log("Live TV: %d of %d channels drawn in %d ms" % (len(self.shown), self.total, (time.perf_counter() - began) * 1000), xbmc.LOGDEBUG)

    def focused_channel_id(self):
        channel = self.selected()
        return channel["id"] if channel else None

    def selected(self):
        at = self.win.c(L.LIVE_LIST).getSelectedPosition()
        return self.shown[at] if 0 <= at < len(self.shown) else None

    def refresh(self) -> None:
        """What changed on the server (back from playing, an event): the
        categories' counts, and the channels in the list from where they
        start, focus kept on its channel."""
        keep = self.focused_channel_id()
        self.lineup = livetv.groups(self.session.client)
        before = self.category
        self.settle()
        count = max(len(self.shown), livetv.PAGE)
        found = self.page(0 if before != self.category else self.offset)
        if count > livetv.PAGE and before == self.category:
            more = livetv.browse(self.session.client, *self.browse_args(), offset=self.offset + livetv.PAGE, limit=min(count - livetv.PAGE, 400))
            found["channels"] = found["channels"] + more["channels"]
        self.win.wait_for_kodi()
        self.take(found)
        self.draw_categories()
        self.draw(keep=keep)

    def browse_args(self) -> tuple:
        kind, value = self.category
        if kind == "search":
            return ("all", None, value)
        return (kind, value if kind == "group" else None, None)

    def leave(self) -> None:
        super().leave()
        if self.timer is not None:
            self.timer.cancel()
            self.timer = None

    # --------------------------------------------------------- time passes

    def around(self) -> range:
        """The rows near focus: the ones seen, and those a few presses away."""
        at = max(self.win.c(L.LIVE_LIST).getSelectedPosition(), 0)
        return range(max(0, at - self.AROUND), min(len(self.shown), at + self.AROUND + 1))

    def freshen(self, fetch: bool = True) -> None:
        """What's on now in the rows near focus, as time passed; with
        `fetch`, the channels among them whose program ended asked for
        again (what comes after it)."""
        rows = self.around()
        now = time.time()
        if fetch:
            ended = [self.shown[i] for i in rows if (self.shown[i].get("now") or {}).get("stop", now + 1) <= now]
            if ended:
                client = self.session.client
                for channel, fresh in zip(ended, api.together(*[lambda c=c: livetv.channel(client, c["id"]) for c in ended])):
                    if isinstance(fresh, dict):
                        channel.update(fresh)
        found = self.win.c(L.LIVE_LIST)
        for at in rows:
            channel_row(self.session.base, self.shown[at], now, found.getListItem(at), self.group)

    def wait(self) -> None:
        """What's on is redrawn in TICK seconds, while this page shows."""
        if self.timer is not None:
            self.timer.cancel()
        self.timer = threading.Timer(self.TICK, lambda: self.win.post(self.tick))
        self.timer.daemon = True
        self.timer.start()

    def tick(self) -> None:
        if self.win.closing or self.win.screen is not self:
            return
        try:
            if xbmc.getCondVisibility("Player.HasVideo"):
                # Under the player: redrawn as the window shows again.
                return
            self.freshen()
        except api.ApiError as e:
            kodi.log("Live TV: %s" % e.message, xbmc.LOGWARNING)
        finally:
            self.wait()

    # -------------------------------------------------------------- moving

    def focused(self, control_id: int) -> None:
        if control_id == L.LIVE_CATEGORIES:
            self.win.rest(self.rested_on_category)

    def moved(self, control_id: int, action: int) -> None:
        if control_id == L.LIVE_CATEGORIES:
            # The channels follow focus once it rests.
            self.win.rest(self.rested_on_category)
        elif control_id == L.LIVE_LIST:
            self.win.rest(lambda: self.win.screen is self and self.rested_on_channel())

    def rested_on_category(self) -> None:
        if self.win.screen is not self or self.win.getFocusId() != L.LIVE_CATEGORIES:
            return
        at = self.win.c(L.LIVE_CATEGORIES).getSelectedPosition()
        if 0 <= at < len(self.entries) and self.entries[at]["key"][0] in ("all", "favorites", "recent", "group"):
            self.choose(self.entries[at]["key"])

    def choose(self, category: tuple, then=None) -> None:
        """Shows `category`'s first page, asked for away from the window's
        thread (a newer choice wins); `then()` once it is in."""
        if category == self.category and self.shown:
            if then:
                then()
            return
        self.asked += 1
        asked = self.asked

        def done(found):
            if asked != self.asked or self.win.screen is not self:
                return
            self.category = category
            key = self.remembered_as()
            if key and category[0] != "search":
                kodi.remember(key, category[0] + (":" + category[1] if category[1] else ""))
            self.take(found)
            self.draw_categories()
            self.draw()
            if then:
                then()

        self.win.later(lambda: self.page(category=category), done, lambda: self.win.toast(T("page_failed"), 5))

    def rested_on_channel(self) -> None:
        """Near the end of the channels in, the next page; near the start
        of a list that began further on, the page before."""
        at = self.win.c(L.LIVE_LIST).getSelectedPosition()
        if self.loading or at < 0:
            return
        if at >= len(self.shown) - self.AHEAD and self.offset + len(self.shown) < self.total:
            self.load_more(self.offset + len(self.shown), before=False)
        elif at < self.AHEAD and self.offset > 0:
            self.load_more(max(0, self.offset - livetv.PAGE), before=True)
        self.freshen()

    def load_more(self, offset: int, before: bool) -> None:
        self.loading = True
        category = self.category
        limit = (self.offset - offset) if before else livetv.PAGE

        def done(found):
            self.loading = False
            if category != self.category or self.win.screen is not self:
                return
            found_list = self.win.c(L.LIVE_LIST)
            now = time.time()
            if before:
                at = found_list.getSelectedPosition()
                self.shown = found["channels"] + self.shown
                self.offset = found["offset"]
                found_list.reset()
                found_list.addItems([channel_row(self.session.base, c, now, None, self.group) for c in self.shown])
                found_list.selectItem(at + len(found["channels"]))
            else:
                at = found_list.getSelectedPosition()
                self.shown += found["channels"]
                found_list.addItems([channel_row(self.session.base, c, now, None, self.group) for c in found["channels"]])
                # Kodi's list goes back to its start as items are added.
                found_list.selectItem(at)

        def failed():
            self.loading = False

        kind, value, query = self.browse_args()
        self.win.later(lambda: livetv.browse(self.session.client, kind, value, query, offset, limit), done, failed)

    # ------------------------------------------------------------ actions

    def click(self, control_id: int) -> None:
        if control_id == L.LIVE_CATEGORIES:
            at = self.win.c(L.LIVE_CATEGORIES).getSelectedPosition()
            if not 0 <= at < len(self.entries):
                return
            kind, value = self.entries[at]["key"]
            if kind == "region":
                # Opened or closed where it is.
                self.open_regions.symmetric_difference_update({value})
                return self.draw_categories()
            if kind == "search":
                return self.search()
            if kind == "recordings":
                return self.win.open(Recordings(self.win))
            return self.choose((kind, value), then=lambda: self.shown and self.win.setFocusId(L.LIVE_LIST))
        if control_id == L.LIVE_LIST:
            at = self.win.c(L.LIVE_LIST).getSelectedPosition()
            if 0 <= at < len(self.shown):
                self.watch(at)

    def search(self) -> None:
        query = (xbmcgui.Dialog().input(T("search_channels"), defaultt=self.category[1] if self.category[0] == "search" else "") or "").strip()
        if query:
            self.choose(("search", query), then=lambda: self.win.setFocusId(L.LIVE_LIST if self.shown else L.LIVE_CATEGORIES))

    def watch(self, at: int) -> None:
        """Plays the channel at `at`, its category's channels around it in
        Kodi's queue."""
        play_channels(self.session.base, self.shown, at, self.group)

    def menu(self, control_id: int) -> None:
        if control_id != L.LIVE_LIST:
            return
        channel = self.selected()
        if channel is None:
            return
        at = self.win.c(L.LIVE_LIST).getSelectedPosition()
        favourite = bool(channel.get("favorite"))
        self.win.choose(
            [
                (T("watch"), lambda: self.watch(at)),
                (T("remove_favourite" if favourite else "add_favourite"), lambda: self.set_favourite(channel, not favourite)),
                (T("schedule"), lambda: self.schedule(channel)),
            ]
        )

    def info(self, control_id: int) -> None:
        channel = self.selected() if control_id == L.LIVE_LIST else None
        if channel is not None:
            self.schedule(channel)

    def set_favourite(self, channel: dict, favourite: bool) -> None:
        livetv.set_favorite(self.session.client, channel["id"], favourite)
        channel["favorite"] = favourite
        self.lineup = livetv.groups(self.session.client)
        if self.category[0] == "favorites":
            # The channel leaves the list (or the list goes, the last one).
            self.settle()
            self.take(self.page())
            self.draw_categories()
            self.draw()
            return self.win.setFocusId(self.first())
        self.draw_categories()
        at = next((i for i, c in enumerate(self.shown) if c is channel), -1)
        if at >= 0:
            channel_row(self.session.base, channel, time.time(), self.win.c(L.LIVE_LIST).getListItem(at), self.group)

    def schedule(self, channel: dict, start=None) -> None:
        """The channel's programs, SCHEDULE_HOURS at a time, in Kodi's
        list: what's on watches the channel, the rest say what they are,
        Later shows the hours after."""
        now = time.time()
        start = start or now
        logo = livetv.logo(self.session.base, channel)
        called = livetv.name(channel, self.group)
        programs, at = None, 0
        while True:
            if programs is None:
                try:
                    programs = livetv.schedule(self.session.client, channel["id"], start)
                except api.ApiError as e:
                    return self.win.toast(T("server_error") % e.message, 6)
                if start > now:
                    programs = [p for p in programs if p["start"] >= start]
                if not programs:
                    return self.win.toast(T("nothing_scheduled") % called, 5)
                at = 0
            entries = [schedule_entry(p, now, logo) for p in programs] + [xbmcgui.ListItem(T("later"), offscreen=True)]
            chosen = xbmcgui.Dialog().select(called, entries, preselect=at, useDetails=True)
            if chosen < 0:
                return
            if chosen == len(programs):
                start, programs = max(p["stop"] for p in programs), None
                continue
            program, at = programs[chosen], chosen
            if livetv.airing(program, time.time()):
                ids = [c["id"] for c in self.shown]
                if channel["id"] in ids:
                    return self.watch(ids.index(channel["id"]))
                return play_channels(self.session.base, [channel], 0)
            # Its details; back from them, the schedule as it was.
            xbmcgui.Dialog().textviewer(livetv.headline(program), program_text(channel, program, now, self.group))

    def number(self, digit: int) -> None:
        """Number keys typed together make a channel's number (the web
        player's), shown as they are typed; focus goes to it."""
        self.typed = (self.typed + str(digit))[-5:]
        self.win.toast(self.typed, self.TYPING + 1)
        if self.typed_timer is not None:
            self.typed_timer.cancel()
        self.typed_timer = threading.Timer(self.TYPING, lambda: self.win.post(self.go_to_typed))
        self.typed_timer.daemon = True
        self.typed_timer.start()

    def go_to_typed(self) -> None:
        """The channel of the number typed: in the category shown, else in
        All channels; its page asked for, and focus on it."""
        typed, self.typed = self.typed, ""
        if not typed or self.win.screen is not self:
            return
        try:
            category = self.category if self.category[0] != "search" else ("all", None)
            kind, value = category
            found = livetv.by_number(livetv.browse(self.session.client, kind, value if kind == "group" else None, typed, limit=50)["channels"], typed)
            if found is None and kind != "all":
                category = ("all", None)
                found = livetv.by_number(livetv.browse(self.session.client, "all", query=typed, limit=50)["channels"], typed)
            if found is None:
                return self.win.toast(T("no_channel_numbered") % typed)
            self.category = category
            self.take(self.page(around=found["id"]))
        except api.ApiError as e:
            return self.win.toast(T("server_error") % e.message, 6)
        self.draw_categories(select=True)
        self.draw(keep=found["id"])
        self.win.setFocusId(L.LIVE_LIST)
        self.freshen(fetch=False)


class Recordings(Screen):
    """Live TV's Recordings (recordings.py): Recently recorded, Shows and
    Films, a row each of wide tiles, as every app has them. A recording
    plays from where it was stopped (never its item page, which isn't one
    to open); a show opens its episodes, newest first. Nothing recorded, or
    a list that didn't load, is said on the page, the latter with Try again."""

    name = "recordings"
    rail = "live"

    def __init__(self, win: Window):
        super().__init__(win)
        self.found = []
        self.model = recordings.rows([])
        # Why the recordings didn't load, while they didn't.
        self.error = None
        self.rows = Rows(win, L.RECORDINGS_ROWS, L.RECORDINGS_SLOTS, ("landscape",))

    def load(self) -> None:
        try:
            found = recordings.fetch(self.session.client)
        except api.ApiError as e:
            if e.code in ("unreachable", "another_device", "signed_out"):
                # The window's own notices say these, as for any page.
                raise
            kodi.log("recordings: %s %s" % (e.code, e.message), xbmc.LOGWARNING)
            if self.model["empty"]:
                # What is listed stays; the next change shows.
                self.error = e.message or T("recordings_didnt_load")
            return
        self.take(found)

    def take(self, found: list) -> None:
        """The recordings as the server listed them."""
        self.error = None
        self.found = found
        self.model = recordings.rows(found)

    def row_model(self) -> list:
        """The rows that have something in them, in every app's order."""
        base = self.session.base
        now = time.time()
        made = [
            ("recent", T("recently_recorded"), self.model["recent"], lambda r: recording_tile(base, r, now)),
            ("shows", T("recorded_shows"), self.model["shows"], lambda show: show_tile(base, show)),
            ("films", T("recorded_films"), self.model["films"], lambda r: recording_tile(base, r, now)),
        ]
        if self.error:
            return []
        return [{"key": key, "title": title, "shape": "landscape", "items": items, "tile": tile, "see_all": None} for key, title, items, tile in made if items]

    def show(self, filled: bool) -> None:
        self.win.put(L.RECORDINGS_TITLE, T("recordings"))
        if not filled:
            self.draw()
        self.win.setFocusId(self.last_focus if filled and self.last_focus else self.first())
        if filled:
            # Back from a show's page: what was watched there plays from
            # where it was stopped once the server says where, unless the
            # list was read again meanwhile.
            before = self.found
            self.win.later(
                lambda: recordings.fetch(self.session.client),
                lambda found: self.win.screen is self and self.found is before and self.read_again(found),
            )

    def draw(self) -> None:
        win = self.win
        self.rows.fill(self.row_model())
        self.rows.place(None, L.RECORDINGS_TOP)
        if self.error:
            title, body = T("recordings_didnt_load"), self.error
        elif self.model["empty"]:
            title, body = T("nothing_recorded"), T("nothing_recorded_hint")
        else:
            title, body = "", ""
        win.put(L.RECORDINGS_EMPTY_TITLE, title)
        win.put(L.RECORDINGS_EMPTY_BODY, body)
        win.put(L.RECORDINGS_RETRY, T("try_again"))
        win.visible(L.RECORDINGS_RETRY, bool(self.error))

    def first(self) -> int:
        if self.rows.rows:
            return L.slot_list(L.RECORDINGS_ROWS, 0, "landscape")
        if self.error:
            return L.RECORDINGS_RETRY
        return self.win.rail_entry(self.rail)

    def focused(self, control_id: int) -> None:
        """Rows below the screen's edge come up as focus reaches them."""
        found = self.rows.find(control_id)
        if found is not None:
            self.rows.place(found[0] or None, L.RECORDINGS_TOP, L.RECORDINGS_TOP)

    def refresh(self) -> None:
        """The recordings as they are now (back from playing, the server's
        live_recordings_changed)."""
        self.load_again()
        self.redraw()

    def read_again(self, found: list) -> None:
        self.take(found)
        self.redraw()

    def redraw(self) -> None:
        """The rows drawn again, focus staying on its recording or show, or
        its neighbor when it went."""
        focus = self.win.getFocusId()
        found = self.rows.find(focus)
        key, at, was = None, 0, None
        if found is not None:
            key, items = found[1]["key"], found[1]["items"]
            at = max(min(self.win.c(focus).getSelectedPosition(), len(items) - 1), 0)
            was = items[at]
        self.draw()
        keys = [row["key"] for row in self.rows.rows]
        if key in keys:
            i = keys.index(key)
            field = "group" if key == "shows" else "id"
            ids = [x.get(field) for x in self.rows.rows[i]["items"]]
            self.rows.focus(i, ids.index(was.get(field)) if was.get(field) in ids else min(at, len(ids) - 1))
            self.focused(L.slot_list(L.RECORDINGS_ROWS, i, "landscape"))
        elif found is not None or focus == L.RECORDINGS_RETRY:
            # Its row went, or the retry with the failure: the page's first.
            self.win.setFocusId(self.first())

    def click(self, control_id: int) -> None:
        if control_id == L.RECORDINGS_RETRY:
            try:
                return self.refresh()
            except api.ApiError as e:
                return self.win.toast(T("server_error") % e.message, 6)
        found = self.rows.selected(control_id)
        if found is None:
            return
        _, row, picked = found
        if row["key"] == "shows":
            return self.win.open(RecordedShow(self.win, picked))
        play_recording(self.win, picked)


class RecordedShow(Grid):
    """A recorded show (recordings.py): its episodes, newest first, in wide
    rows; one chosen plays from where it was stopped. Its last one deleted,
    it closes, back to Recordings."""

    def __init__(self, win: Window, show: dict):
        self.group = show["group"]
        base = win.session.base
        super().__init__(
            win,
            show["title"],
            (self.fetch, lambda r: episode_tile(base, r)),
            "wide",
            rail="live",
            opener=lambda r: play_recording(win, r),
            subtitle=recordings.episodes(show["count"]),
        )

    def fetch(self) -> list:
        show = recordings.show_of(recordings.fetch(self.session.client), self.group)
        if show is None:
            return []
        self.title, self.subtitle = show["title"], recordings.episodes(show["count"])
        return show["episodes"]

    def show(self, filled: bool) -> None:
        if not self.entries:
            # Deleted as it was opened.
            return self.win.back()
        super().show(filled)

    def refresh(self) -> None:
        grid = L.grid_list(L.GRID_LISTS, self.shape)
        at = self.win.c(grid).getSelectedPosition() if self.win.getFocusId() == grid else -1
        was = self.entries[at]["id"] if 0 <= at < len(self.entries) else None
        self.load_again()
        if not self.entries:
            return self.win.back()
        self.draw()
        if at >= 0:
            # On its episode, wherever a new one before it moved it, or in
            # its place when it went.
            ids = [r["id"] for r in self.entries]
            self.win.setFocusId(grid)
            self.win.c(grid).selectItem(ids.index(was) if was in ids else min(at, len(ids) - 1))
        self.win.put(L.GRID_TITLE, self.title)
        self.win.put(L.GRID_SUBTITLE, self.subtitle)


def play_recording(win: Window, recording: dict) -> None:
    """Plays a recording's item from where it was stopped (recordings.start_ms),
    in Kodi's player, as a title plays; never through its item page."""
    start = recordings.start_ms(recording)
    try:
        li = playback.prepare(win.session.client, win.session.base, recording["item_id"], start, None, kind=recordings.KIND)
    except api.ApiError as e:
        return win.toast(T("server_error") % e.message, 6)
    if start:
        li.setProperty("StartOffset", "%.3f" % (start / 1000.0))
    xbmc.Player().play(li.getPath(), li)


def recorded(base: str, li: "xbmcgui.ListItem", recording: dict) -> "xbmcgui.ListItem":
    """What every recording's tile shows: its picture over the placeholder,
    how far it was watched, or the watched tick."""
    found = recordings.picture(base, recording, tiles.WIDTHS["landscape"])
    if found:
        li.setArt({"tile": found})
    tiles.placeholder(li, recording.get("title") or "", "movie" if recording.get("film") else "show")
    li.setProperty("id", str(recording["id"]))
    li.setProperty("kind", "recording")
    if recordings.resumes(recording):
        # ListItem.IsResumable and .PercentPlayed draw the progress bar.
        li.getVideoInfoTag().setResumePoint(recordings.start_ms(recording) / 1000.0, recording["duration_ms"] / 1000.0)
    elif recording.get("watched"):
        li.setProperty("state", "watched")
    return li


def recording_tile(base: str, recording: dict, now=None) -> "xbmcgui.ListItem":
    """A recording in Recently recorded or Films: its title, and its
    episode, its own title, or its channel and day under it."""
    li = xbmcgui.ListItem(recording.get("title") or "", recordings.line(recording, now), offscreen=True)
    return recorded(base, li, recording)


def show_tile(base: str, show: dict) -> "xbmcgui.ListItem":
    """A recorded show: its newest recording's picture, its title, how many
    episodes, and those not watched as the count badge, or the watched tick."""
    latest = show["latest"]
    li = xbmcgui.ListItem(show["title"], recordings.episodes(show["count"]), offscreen=True)
    found = recordings.picture(base, latest, tiles.WIDTHS["landscape"])
    if found:
        li.setArt({"tile": found})
    tiles.placeholder(li, show["title"], "show")
    li.setProperty("kind", "recorded_show")
    if show["unwatched"]:
        li.setProperty("count", str(show["unwatched"]))
        li.setProperty("countsize", str(min(len(str(show["unwatched"])), 3)))
    else:
        li.setProperty("state", "watched")
    return li


def episode_tile(base: str, recording: dict, now=None) -> "xbmcgui.ListItem":
    """A recorded show's episode: its number and own title (else its title),
    and its channel and day."""
    title = recordings.numbered(recording) or recording.get("title") or ""
    li = xbmcgui.ListItem(title, recordings.aired(recording, now), offscreen=True)
    return recorded(base, li, recording)


def play_channels(base: str, channels: list, at: int, group=None) -> None:
    """Plays channel `at` of `channels`, those around it in Kodi's queue."""
    queue, start = livetv.queue(base, channels, at, time.time(), group)
    xbmc.Player().play(queue, startpos=start)


def channel_tile(base: str, channel: dict, now: float) -> "xbmcgui.ListItem":
    """A channel among search's rows: its logo, number and name, what's on
    and how far into it."""
    current = livetv.on_now(channel, now)
    li = xbmcgui.ListItem(livetv.name(channel), livetv.headline(current) if current else livetv.nothing_on(channel), offscreen=True)
    found = livetv.logo(base, channel)
    if found:
        li.setArt({"tile": found})
    li.setProperty("id", str(channel["id"]))
    li.setProperty("kind", "channel")
    if current:
        li.getVideoInfoTag().setResumePoint(max(1.0, now - current["start"]), float(current["stop"] - current["start"]))
    return li


def channel_row(base: str, channel: dict, now: float, li=None, group=None) -> "xbmcgui.ListItem":
    """A channel in Live TV's list (skin.live_row), and what the panel beside
    it says of it (skin.live_page), as `li`'s labels, picture and
    properties; a new item without `li`. In `group`, its name leaves out
    the group's region."""
    li = li if li is not None else xbmcgui.ListItem(offscreen=True)
    current = livetv.on_now(channel, now)
    later = livetv.up_next(channel, now)
    li.setLabel(livetv.name(channel, group))
    li.setLabel2(livetv.headline(current) if current else livetv.nothing_on(channel))
    li.setArt({"thumb": livetv.logo(base, channel) or ""})
    called = livetv.short_name(channel, group)
    li.setProperty("short", channel.get("number") or called[:3])
    li.setProperty("id", str(channel["id"]))
    li.setProperty("favorite", "1" if channel.get("favorite") else "")
    tag = li.getVideoInfoTag()
    if current:
        # The progress bar: ListItem.PercentPlayed, as a tile's.
        tag.setResumePoint(max(1.0, now - current["start"]), float(current["stop"] - current["start"]))
        li.setProperty("when", " · ".join(p for p in (livetv.span(current), livetv.left(current, now)) if p))
        airs = ["%s · %s" % (livetv.day(current["start"], now), livetv.span(current)), livetv.episode(current)] + livetv.badges(current)
        li.setProperty("title", livetv.headline(current))
        li.setProperty("airs", " · ".join(p for p in airs if p))
        li.setProperty("description", (current.get("description") or "").strip())
        li.setProperty("picture", image(base, current.get("image"), livetv.PICTURE_WIDTH) or "")
    else:
        tag.setResumePoint(0.0, 0.0)
        li.setProperty("when", "")
        li.setProperty("title", livetv.name(channel, group))
        li.setProperty("airs", livetv.nothing_on(channel))
        li.setProperty("description", "")
        li.setProperty("picture", "")
    li.setProperty("next", "%s  %s" % (livetv.clock(later["start"]), livetv.headline(later)) if later else "")
    return li


def schedule_entry(program: dict, now: float, logo=None) -> "xbmcgui.ListItem":
    """A program in a channel's schedule: when, its title, and its time
    and episode under it, beside the channel's logo."""
    when = T("on_now") if livetv.airing(program, now) else "%s %s" % (livetv.day(program["start"], now), livetv.clock(program["start"]))
    under = " · ".join(p for p in [livetv.span(program), livetv.episode(program)] + livetv.badges(program) if p)
    li = xbmcgui.ListItem("%s  ·  %s" % (when, livetv.headline(program)), under, offscreen=True)
    if logo:
        li.setArt({"icon": logo, "thumb": logo})
    return li


def program_text(channel: dict, program: dict, now: float, group=None) -> str:
    """A program still to come, in Kodi's text viewer."""
    line = " · ".join(
        p for p in ["%s · %s" % (livetv.day(program["start"], now), livetv.span(program)), livetv.episode(program)] + livetv.badges(program) if p
    )
    parts = ["[B]%s[/B]" % livetv.name(channel, group), line]
    if program.get("description"):
        parts += ["", program["description"].strip()]
    if program.get("categories"):
        parts += ["", ", ".join(program["categories"])]
    return "\n".join(parts)


class Libraries(Screen):
    """Every library (TvLibrariesScreen): the rail shows the first four or
    five, and Libraries opens this page. A card for each in the profile's order:
    its kind's icon, its name, how much it holds, and "Scanning…" while the
    server scans it. Sort libraries sorts them as the profile's menu does;
    a card's menu opens it, moves it, or goes back to the server's order."""

    name = "libraries"

    @property
    def rail(self) -> str:
        return "libraries" if L.RAIL_ALL_LIBRARIES in rail_entries(len(self.win.libraries), livetv.shown(self.win.live)) else "home"

    def load(self) -> None:
        # How much each holds, and which the server is scanning, as of now.
        self.win.take_libraries(self.session.get("/api/libraries"))

    def instead(self):
        if self.win.libraries:
            return None
        return Notice(self.win, T("no_libraries"), T("no_libraries_body"), retry=Home(self.win))

    def show(self, filled: bool) -> None:
        if not filled:
            self.draw()
        self.win.setFocusId(self.last_focus if filled and self.last_focus else self.first())

    def first(self) -> int:
        return L.LIBRARIES_LIST

    def draw(self) -> None:
        win = self.win
        cards = win.c(L.LIBRARIES_LIST)
        cards.reset()
        cards.addItems([library_card(lib) for lib in win.libraries])
        win.put(L.LIBRARIES_SORT, T("sort_libraries"))
        win.visible(L.LIBRARIES_SORT, len(win.libraries) > 1)

    def refresh(self) -> None:
        cards = self.win.c(L.LIBRARIES_LIST)
        at = cards.getSelectedPosition()
        self.draw()
        if self.win.libraries:
            cards.selectItem(min(max(at, 0), len(self.win.libraries) - 1))

    def chosen(self):
        at = self.win.c(L.LIBRARIES_LIST).getSelectedPosition()
        return at if 0 <= at < len(self.win.libraries) else None

    def click(self, control_id: int) -> None:
        win = self.win
        if control_id == L.LIBRARIES_SORT:
            return win.sort_libraries()
        at = self.chosen() if control_id == L.LIBRARIES_LIST else None
        if at is not None:
            win.open(Library(win, win.libraries[at], None))

    def menu(self, control_id: int) -> None:
        win = self.win
        at = self.chosen() if control_id == L.LIBRARIES_LIST else None
        if at is None:
            return
        library = win.libraries[at]
        actions = [(T("open"), lambda: win.open(Library(win, library, None)))]
        if len(win.libraries) > 1:
            if at > 0:
                actions.append((T("move_up"), lambda: self.move(at, at - 1)))
            if at + 1 < len(win.libraries):
                actions.append((T("move_down"), lambda: self.move(at, at + 1)))
            actions.append((T("server_order"), win.use_server_order))
        chosen = xbmcgui.Dialog().contextmenu([name for name, _ in actions])
        if chosen >= 0:
            actions[chosen][1]()

    def move(self, at: int, to: int) -> None:
        ids = [lib["id"] for lib in self.win.libraries]
        ids.insert(to, ids.pop(at))
        if self.win.save_order(ids):
            # Focus goes with the card.
            self.win.c(L.LIBRARIES_LIST).selectItem(to)


def library_card(library: dict) -> "xbmcgui.ListItem":
    """A library's card on the Libraries page: its name, how much it holds
    (and that the server is scanning it), its kind's icon."""
    line = library_count(library)
    if library.get("scanning"):
        line = "%s · %s" % (line, T("scanning_now")) if line else T("scanning_now")
    li = xbmcgui.ListItem(library.get("name") or "", line, offscreen=True)
    li.setProperty("icon", LIBRARY_ICONS.get(library_kind(library), "icon-folder.png"))
    return li


class Profiles(Screen):
    """"Who's watching?" (TvProfilesScreen): the household's profiles, the
    one in use first in focus. Another one is switched to at once, with its
    PIN (Kodi's number dialog) when it has one; one that needs its password
    is signed in to again with a code. `gate`: Kodi's start, where going on
    as a profile with a PIN asks it too, and Back leaves pley."""

    name = "profiles"

    def __init__(self, win: Window, household: list, gate: bool = False):
        super().__init__(win)
        self.household = household
        self.gate = gate

    def show(self, filled: bool) -> None:
        win = self.win
        faces = win.c(L.PROFILES_LIST)
        if not filled:
            faces.reset()
            faces.addItems([profile_face(self.session.base, p, self.win.me) for p in self.household])
            win.place(L.PROFILES_LIST, L.profiles_left(len(self.household)) - L.PROFILE_MARGIN, L.PROFILES_TOP - L.PROFILE_MARGIN)
            faces.selectItem(next((i for i, p in enumerate(self.household) if p.get("current")), 0))
            win.put(L.PROFILES_NOTE, "")
        win.setFocusId(L.PROFILES_LIST)

    def first(self) -> int:
        return L.PROFILES_LIST

    def back(self) -> bool:
        if self.gate:
            self.win.close()
            return True
        return False

    def click(self, control_id: int) -> None:
        if control_id != L.PROFILES_LIST:
            return
        at = self.win.c(control_id).getSelectedPosition()
        if 0 <= at < len(self.household):
            self.pick(self.household[at])

    def pick(self, profile: dict) -> None:
        self.say("")
        if profile.get("current"):
            if self.gate and profiles.needs_pin(profile, self.win.me):
                return self.with_pin(profile, confirm=True)
            return self.done(switched=False)
        needs = profile.get("needs")
        if needs == "none":
            return self.switch(profile, None)
        if needs == "pin":
            return self.with_pin(profile)
        if needs == "password":
            return self.sign_in_as(profile)
        self.say(T("profile_locked"))

    def with_pin(self, profile: dict, confirm: bool = False, problem: str = "") -> None:
        """Its PIN, typed in Kodi's number dialog (hidden), then sent. After
        a wrong one, or too many, the dialog asks again, its heading saying
        why: it has no line of its own for that."""
        heading = T("pin_of") % (profile.get("name") or "")
        pin = xbmcgui.Dialog().numeric(0, "%s %s" % (problem, heading) if problem else heading, "", True)
        if not pin:
            return
        if not (profiles.PIN_MIN <= len(pin) <= profiles.PIN_MAX and pin.isdigit()):
            return self.say(T("pin_digits"))
        self.switch(profile, pin, confirm)

    def switch(self, profile: dict, pin, confirm: bool = False) -> None:
        win = self.win
        try:
            profiles.switch(self.session.client, profile["id"], pin)
        except api.ApiError as e:
            if confirm and e.code == "invalid_request":
                # The server can't check the PIN of the profile in use: on.
                return self.done(switched=False)
            if e.code == "browser":
                return self.sign_in_as(profile)
            if e.code == "wrong_pin" and not pin:
                # The list was older than the profile's new PIN.
                return self.with_pin(profile)
            if e.code == "signed_out":
                return win.failed(e, Home(win))
            name = kodi.setting("server_name") or kodi.setting("server_url")
            if e.code in ("wrong_pin", "throttled"):
                return self.with_pin(profile, confirm, profiles.refusal(e, T, name))
            return self.say(profiles.refusal(e, T, name))
        self.done(switched=True)

    def sign_in_as(self, profile: dict) -> None:
        """A profile that needs its password: only a sign-in with a code,
        approved where it is typed, can choose it."""
        name = profile.get("name") or ""
        if xbmcgui.Dialog().yesno(name, T("needs_password") % (name, name), nolabel=T("cancel"), yeslabel=T("sign_in")):
            self.win.leave_for("sign_in")

    def done(self, switched: bool) -> None:
        kodi.set_property(profiles.GATE, "1")
        if switched:
            self.win.switched()
        else:
            self.win.go(Home(self.win))
        if self.win.first == "appearance" and isinstance(self.win.screen, Home):
            # Asked for from the add-on's settings as Kodi started.
            self.win.open(Appearance(self.win))
        self.win.first = None

    def say(self, words_: str) -> None:
        self.win.put(L.PROFILES_NOTE, words_)


def profile_face(base: str, profile: dict, me: dict) -> xbmcgui.ListItem:
    """A face on "Who's watching?": the name, the picture or the initial on
    the name's placeholder, and a lock for a PIN (`me`: who the add-on is,
    for the one in use)."""
    name = profile.get("name") or ""
    li = xbmcgui.ListItem(name, offscreen=True)
    circle, initial, ink = themes.avatar(name, profile.get("avatar_color"))
    li.setProperty("circle", circle)
    li.setProperty("initial", initial)
    li.setProperty("ink", ink)
    found = image(base, profile.get("avatar_url"), 256)
    if found:
        li.setArt({"tile": found})
    if profiles.needs_pin(profile, me):
        li.setProperty("locked", "1")
    return li


# What a theme's preview is drawn with (skin.theme_preview), from its palette.
PREVIEW_COLORS = ("bg", "surface", "border", "accent", "fg-15", "fg-80", "muted-50", "surface-3", "fg-10")


class Appearance(Screen):
    """Appearance (TvAppearanceScreen; docs/THEMES.md, "In every app"): the
    nine themes as small previews of Pley in their colors, each in the
    accent shown, five to a row with their names and captions, then the
    accents, Default (the theme's own) first, each a swatch in the color it
    gives the theme shown. What is in use is marked; focus starts on its
    theme, and Up and Down between the themes and the accents land on what
    is in use. A pick shows at once and is kept for the profile on this
    Kodi."""

    name = "appearance"
    rail = "profile"

    def __init__(self, win: Window):
        super().__init__(win)
        self.at = None  # where focus was, to land on what is in use

    def choices(self) -> list:
        """The accents' ids, the theme's own ("") first."""
        return [""] + themes.accent_ids()

    def show(self, filled: bool) -> None:
        self.draw()
        self.at = L.APPEARANCE_THEMES
        self.win.setFocusId(L.APPEARANCE_THEMES)

    def draw(self) -> None:
        win = self.win
        theme, accent = win.pick
        for title, hint, words_ in ((L.APPEARANCE_THEME, L.APPEARANCE_THEME_HINT, "appearance_hint"), (L.APPEARANCE_ACCENT, L.APPEARANCE_ACCENT_HINT, "accent_hint")):
            # The hint after its section's name, on the same line.
            name = T("theme") if title == L.APPEARANCE_THEME else T("accent")
            win.place(hint, L.GUTTER + int(text_width(name, 30)) + 32, win.c(title).getY())
            win.put(hint, T(words_))
        cards = win.c(L.APPEARANCE_THEMES)
        cards.reset()
        items = []
        for id_ in themes.theme_ids():
            li = xbmcgui.ListItem(T("theme_" + id_), T("theme_about_" + id_), offscreen=True)
            colors = themes.palette(id_, accent)
            for color_ in PREVIEW_COLORS:
                li.setProperty("c." + color_, colors[color_])
            li.setProperty("glow", themes.backdrop(id_))
            li.setProperty("sidebar", themes.sidebar(id_))
            li.setProperty("picked", "1" if id_ == theme else "")
            items.append(li)
        cards.addItems(items)
        cards.selectItem(themes.theme_ids().index(theme))
        on = themes.palette(theme, accent)
        for i, choice in enumerate(self.choices()):
            box, name, fill, edge, ring, swatch, swatch_edge, check_ring, check = L.accent_chip(i)
            text = T("accent_" + choice) if choice else T("accent_own")
            width = L.accent_chip_width(text_width(text, 30))
            for control in (box, name, fill, edge):
                win.c(control).setWidth(width)
            win.c(ring).setWidth(width + 24)
            picked = choice == accent
            # The one in use: filled with the accent, its words on it and a
            # check for its swatch; the others' swatch is the accent they
            # would give the theme shown.
            words_ = on["accent-fg"] if picked else on["fg"]
            win.c(name).setLabel(text, textColor=words_, focusedColor=words_)
            win.visible(fill, picked)
            win.visible(swatch, not picked)
            win.visible(swatch_edge, not picked)
            win.visible(check_ring, picked)
            win.visible(check, picked)
            win.c(swatch).setColorDiffuse(themes.palette(theme, choice)["accent"])
            win.c(check_ring).setColorDiffuse(themes.faded(words_, 0.6))
            win.c(check).setColorDiffuse(words_)

    def chip_of(self, control_id: int):
        for i in range(L.APPEARANCE_CHIPS):
            if L.accent_chip(i)[1] == control_id:
                return i
        return None

    def first(self) -> int:
        return L.APPEARANCE_THEMES

    def focused(self, control_id: int) -> None:
        win = self.win
        came, self.at = self.at, control_id
        theme, accent = win.pick
        if self.chip_of(control_id) is not None and self.chip_of(came) is None:
            # Down from the themes: to the accent in use.
            found = L.accent_chip(self.choices().index(accent))[1]
            if found != control_id:
                self.at = found
                win.setFocusId(found)
        elif control_id == L.APPEARANCE_THEMES and self.chip_of(came) is not None:
            # Up from the accents: to the theme in use.
            win.c(L.APPEARANCE_THEMES).selectItem(themes.theme_ids().index(theme))

    def click(self, control_id: int) -> None:
        win = self.win
        theme, accent = win.pick
        if control_id == L.APPEARANCE_THEMES:
            at = win.c(control_id).getSelectedPosition()
            ids = themes.theme_ids()
            if 0 <= at < len(ids) and ids[at] != theme:
                self.pick(ids[at], accent, control_id, at)
            return
        i = self.chip_of(control_id)
        if i is not None and self.choices()[i] != accent:
            self.pick(theme, self.choices()[i], control_id)

    def pick(self, theme: str, accent: str, focus: int, at: int = 0) -> None:
        """Shows a pick everywhere at once, this page too, focus where it was."""
        win = self.win
        win.choose_style(theme, accent)
        self.drawn_in = themes.shown()
        self.draw()
        if focus == L.APPEARANCE_THEMES:
            win.c(focus).selectItem(at)
        win.setFocusId(focus)
        self.at = focus


class Notice(Screen):
    """A sentence instead of a page (TvHomeNotice): the server out of
    reach, nothing in the libraries yet."""

    name = "notice"

    def __init__(self, win: Window, title: str, body: str, retry=None, sign_in: bool = False):
        super().__init__(win)
        self.title = title
        self.body = body
        self.retry = retry
        self.sign_in = sign_in

    def show(self, filled: bool) -> None:
        win = self.win
        win.put(L.NOTICE_TITLE, self.title)
        win.put(L.NOTICE_BODY, self.body)
        first = T("sign_in") if self.sign_in else T("try_again")
        win.put(L.NOTICE_FIRST, first)
        win.put(L.NOTICE_SECOND, T("choose_server"))
        win.visible(L.NOTICE_FIRST, self.retry is not None or self.sign_in)
        win.setFocusId(L.NOTICE_FIRST if (self.retry is not None or self.sign_in) else L.NOTICE_SECOND)

    def first(self) -> int:
        return L.NOTICE_FIRST

    def click(self, control_id: int) -> None:
        win = self.win
        if control_id == L.NOTICE_FIRST and self.sign_in:
            return win.leave_for("sign_in")
        if control_id == L.NOTICE_FIRST and self.retry is not None:
            screen = type(self.retry)(win) if isinstance(self.retry, (Home, Search)) else self.retry
            win.stack = []
            win.screen = None
            if not win.libraries:
                # Nothing came at the start: started again, "Who's watching?" too.
                return win.start()
            return win.open(screen)
        if control_id == L.NOTICE_SECOND:
            win.leave_for("choose_server")


def run(plugin, base: str, screen: str = "") -> None:
    """Opens pley's window until it is closed. Choosing a server and signing
    in, asked from it, happen with it closed, and it opens again after
    when the add-on is signed in. `screen`: "appearance" opens on
    Appearance (from the add-on's settings) once inside the profile."""
    first = screen
    while True:
        # In the theme shown last, so a start straight into a profile is in
        # its pick from the first frame.
        themes.show_last()
        window = Window(L.WINDOW, kodi.addon_dir(), "default", "1080i")
        window.session = Session(base)
        window.plugin = plugin
        window.first = first
        first = None
        window.doModal()
        after, listing = window.after, window.listing
        del window
        kodi.clear_property(UI)
        kodi.clear_property(profiles.PICKING)
        if after == "choose_server":
            plugin.route_choose_server()
        elif after == "sign_in":
            plugin.route_sign_in()
        elif after == "sign_out":
            plugin.sign_out()
            return
        elif after == "listing":
            # Back from its top goes back to Kodi, as from the add-on's
            # other lists; pley's window opens again from the add-on.
            xbmc.executebuiltin("ActivateWindow(Videos,%s,return)" % listing)
            return
        else:
            return
        if not plugin.signed_in():
            return
