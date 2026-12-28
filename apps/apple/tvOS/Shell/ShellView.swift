import PleyPlayerViews
import PleyScreens
import SwiftUI

/// The signed-in app on Apple TV, laid out as the other TV apps are
/// (Android TV, Samsung, Roku): the rail down the left (`Rail`), with the
/// profile's picture, Search, Home, Discover (or Your requests, Requests
/// for managers) where requests are open to the account, Live TV when it
/// shows, the first six movie and show libraries, Libraries when there
/// are more, Listen (playlists and music), Now Playing while music has a
/// queue, and Settings at its foot (which holds the profile, the server,
/// Switch profile, History, Servers and Sign out, and the device's
/// settings). The page is beside it, and the backdrops reach under it.
/// Each entry keeps its own navigation; Menu goes back through it, then
/// to the rail, on the page's entry, then out of the app. The remote's
/// Play/Pause plays and pauses music from any page. Add to playlist and
/// New playlist are a panel down the right. News of requests ready to
/// watch pops up at the bottom right once the remote rests. While the
/// player is open VoiceOver reads only the player.
struct ShellView: View {
    @ObservedObject var app: AppModel
    @ObservedObject private var shell: ShellModel
    /// The rail's entry with the focus; `nil` while the page has it.
    @FocusState private var railFocus: ShellSection?
    /// The rail can't take the focus for a moment: at start, so the page
    /// has it once it shows, after an entry is chosen, so the focus goes
    /// to its page, and as a page is pushed or popped (tvOS moves it off
    /// what can't have it).
    @State private var railHeld = true
    @State private var holdTask: Task<Void, Never>?
    /// Made anew to hold it: the focus can't stay on a rail that is gone.
    @State private var railMade = 0
    /// Menu at a page's start opened the rail: Menu there leaves the app,
    /// as tvOS has it. Opened with Left, Menu closes it, back to the page.
    @State private var railByMenu = false

    init(app: AppModel) {
        self.app = app
        _shell = ObservedObject(wrappedValue: app.shell)
    }

    var body: some View {
        ZStack(alignment: .leading) {
            pages
                // Beside the closed rail, never under it: a navigation stack doesn't
                // keep to a safe area made for it, so the room is padding.
                .padding(.leading, Rail.pageStart)
                .focusSection()
                // Menu at a page's start goes to the rail, on the page's entry.
                .onExitCommand(perform: menuAtPageStart)
            Rail(app: app, shell: shell, focus: $railFocus, title: title(_:), symbol: symbol(_:), leave: leaveRail,
                 onMenu: menuOnRail)
                .id(railMade)
                .disabled(railHeld)
        }
        // Only while music has a queue: a handler here, even one that does
        // nothing, keeps Play/Pause from a video's tile.
        .onPlayPauseCommand(perform: shell.nowPlaying ? { app.music.toggle() } : nil)
        .overlay(alignment: .topTrailing) { ToastView(shell: shell) }
        .overlay(alignment: .bottomTrailing) { RequestNoticeView(app: app) }
        // While the server can't be reached, the screens show what was saved, and say so.
        .overlay(alignment: .bottom) { OfflineBanner(app: app) }
        .fullScreenCover(item: Binding(get: { shell.sheet }, set: { shell.sheet = $0 })) { sheet in
            ShellSheet(app: app, sheet: sheet)
        }
        .accessibilityHidden(app.player != nil || app.livePlayer != nil)
        .onAppear { holdRail(for: .seconds(2)) }
        // A page pushed or popped (Go to show, Back) has nothing to focus
        // while it loads: the rail, out of reach meanwhile, can't take it.
        .onChange(of: shell.path(for: shell.section)) { _, _ in holdRail(for: .seconds(2)) }
        // So does a page made anew in place of the one with the focus (a library's
        // title menu switching to another); one chosen on the rail holds it already.
        .onChange(of: shell.section) { _, _ in
            if !railHeld { holdRail(for: .seconds(2)) }
        }
        // Coming to the rail from the page, the focus lands on the page's entry.
        .onChange(of: railFocus) { before, now in
            if now == nil { railByMenu = false }
            let entry = shell.railEntry
            if before == nil, let now, now != entry, shell.sections.contains(entry) {
                railFocus = entry
            }
        }
    }

    /// The page showing, alone: a page kept out of sight while another
    /// shows can't take the focus again once it is shown (tvOS). Each
    /// entry's navigation is the shell's, so it comes back as it was left.
    private var pages: some View {
        stack(shell.section)
            .id(shell.section)
            .accessibilityIdentifier("shell.tab.\(shell.section.key)")
    }

    /// Menu at a page's start: the rail, on the page's entry; `nil` deeper
    /// in, where the page's navigation goes back. A press while the rail is
    /// held ends the hold, which only keeps tvOS from moving the focus there
    /// by itself: the rail takes the focus once it can.
    private var menuAtPageStart: (() -> Void)? {
        guard shell.path(for: shell.section).isEmpty else { return nil }
        return {
            guard shell.sections.contains(shell.railEntry) else { return }
            guard railHeld else {
                railByMenu = true
                railFocus = shell.railEntry
                return
            }
            holdTask?.cancel()
            railHeld = false
            Task { @MainActor in
                await Task.yield()
                railByMenu = true
                railFocus = shell.railEntry
            }
        }
    }

    /// Menu on the rail: back to the page when Left opened it; `nil` when
    /// Menu did, so tvOS leaves the app.
    private var menuOnRail: (() -> Void)? {
        railByMenu ? nil : { leaveRail() }
    }

    /// From the rail to the page chosen: the focus goes to the page's own
    /// first place (its Play, its first tile).
    private func leaveRail() {
        holdRail(for: .milliseconds(800))
    }

    /// Keeps the focus off the rail for `time`: tvOS moves it into the page.
    private func holdRail(for time: Duration) {
        railHeld = true
        // The rail made anew has no focus: a Menu that opened it is over.
        railByMenu = false
        railMade &+= 1
        holdTask?.cancel()
        holdTask = Task { @MainActor in
            try? await Task.sleep(for: time)
            guard !Task.isCancelled else { return }
            railHeld = false
        }
    }

    /// `section`'s navigation: its start, with the pages opened from it on top.
    private func stack(_ section: ShellSection) -> some View {
        NavigationStack(path: Binding(get: { shell.path(for: section) },
                                      set: { shell.setPath($0, for: section) })) {
            // Each page on the theme's background, not the stack's own.
            start(section)
                .themedPage()
                .navigationDestination(for: Screen.self) { screen in
                    ScreenView(app: app, screen: screen)
                        .themedPage()
                }
        }
    }

    @ViewBuilder private func start(_ section: ShellSection) -> some View {
        switch section {
        case .home: HomeView(app: app)
        case .libraries: LibrariesView(app: app)
        // Another library chosen under the tab is a page of its own, never the last one's.
        case .library(let id): LibraryView(app: app, libraryId: id).id(id)
        case .search: SearchView(app: app)
        // Listen holds the playlists, beside the music.
        case .playlists: ListenView(app: app)
        case .settings, .me: SettingsView(app: app)
        case .liveTv: LiveTvView(app: app)
        case .nowPlaying: NowPlayingScreen(app: app)
        case .requests:
            if shell.requestsEntry.discover {
                DiscoverView(app: app)
            } else {
                RequestsView(app: app)
            }
        }
    }

    /// A library's entry is its name.
    private func title(_ section: ShellSection) -> String {
        if case .library(let id) = section { return shell.libraryName(id) }
        if section == .requests { return ShellModel.requestsTitle(shell.requestsEntry) }
        return Self.title(section)
    }

    /// A library's entry shows its category.
    private func symbol(_ section: ShellSection) -> String {
        if case .library(let id) = section, let library = shell.libraries.first(where: { $0.id == id }) {
            return LibraryEntry.symbol(library.category)
        }
        if section == .requests { return shell.requestsEntry.discover ? "safari" : "list.bullet.rectangle" }
        return Self.symbol(section)
    }

    /// In the language shown.
    static func title(_ section: ShellSection) -> String {
        switch section {
        case .home: localized("Home")
        case .libraries: localized("Libraries")
        case .search: localized("Search")
        case .playlists: localized("Listen")
        case .me: localized("Me")
        case .settings: localized("Settings")
        case .liveTv: localized("Live TV")
        case .nowPlaying: localized("Now Playing")
        case .requests: localized("Requests")
        case .library: localized("Library")
        }
    }

    static func symbol(_ section: ShellSection) -> String {
        switch section {
        case .home: "house"
        case .libraries: "square.stack"
        case .search: "magnifyingglass"
        case .playlists: "headphones"
        case .me: "person.crop.circle"
        case .settings: "gearshape"
        case .liveTv: "tv"
        case .nowPlaying: "music.note"
        case .requests: "list.bullet.rectangle"
        case .library: "folder"
        }
    }
}

/// The page a `Screen` names.
struct ScreenView: View {
    let app: AppModel
    let screen: Screen

    var body: some View {
        switch screen {
        case .item(let id):
            ItemView(app: app, itemId: id)
        case .artist(let id):
            ArtistView(app: app, itemId: id)
        case .album(let id, let track):
            AlbumView(app: app, itemId: id, track: track)
        case .person(let id):
            PersonView(app: app, personId: id)
        case .library(let id, let view):
            LibraryView(app: app, libraryId: id, view: view)
        case .libraries:
            LibrariesView(app: app)
        case .collection(let id):
            CollectionView(app: app, collectionId: id)
        case .mergedCollection(let ids):
            MergedCollectionView(app: app, ids: ids)
        case .collections(let library):
            CollectionsPage(app: app, libraryId: library)
        case .playlist(let id):
            PlaylistView(app: app, playlistId: id)
        // Apple TV doesn't ask the server for audiobooks: a book's page is never opened here.
        case .book:
            StateView(kind: .empty(symbol: "book", text: BookWords.notFound, action: nil))
        case .history:
            HistoryView(app: app)
        case .diagnostics:
            DiagnosticsView(app: app)
        case .about:
            AboutView()
        // Apple TV has no downloads, and doesn't manage the server: their
        // screens are never opened here.
        case .settings, .trackDefaults, .downloads, .downloadSettings, .manageServer, .admin, .adminLibrary,
             .adminUser, .newUser, .newInvitation:
            SettingsView(app: app)
        case .discover:
            DiscoverView(app: app)
        case .discoverList(let list):
            DiscoverGridView(app: app, source: .list(list))
        case .discoverResults(let query):
            DiscoverGridView(app: app, source: .words(query))
        case .discoverTitle(let kind, let tmdbId, let pick):
            DiscoverTitleView(app: app, kind: kind, tmdbId: tmdbId, pick: pick)
        case .requests:
            RequestsView(app: app)
        case .liveTv:
            LiveTvView(app: app)
        case .recordingShow(let group):
            TVRecordingShowView(app: app, group: group)
        }
    }
}

/// "Pley is offline", at the foot of the screen while the server can't be
/// reached. It takes no focus: the app tries the server again by itself.
private struct OfflineBanner: View {
    @ObservedObject var app: AppModel

    var body: some View {
        if app.offline {
            Label(DownloadWords.offline, systemImage: "wifi.slash")
                .font(.callout)
                .padding(.horizontal, 32)
                .padding(.vertical, 16)
                .background(.regularMaterial, in: Capsule())
                .padding(.bottom, 40)
                .accessibilityIdentifier("offline.banner")
                .task { AccessibilityNotification.Announcement(DownloadWords.offline).post() }
        }
    }
}
