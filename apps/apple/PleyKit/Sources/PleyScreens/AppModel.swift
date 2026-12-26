import Combine
import CoreGraphics
import Foundation
import Network
import PleyAuth
import PleyCaps
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
import PleyPlayer
import PleyShelf
import PleySubtitles

/// The app's state above its screens: which server is open, who is signed
/// in, what shows, and what plays. Both apps' views follow `root`: the
/// servers (a navigation with a server's sign-in on top), "Who's watching?"
/// by itself, or the signed-in app, whose navigation is `shell`'s. One
/// playback at a time: starting another closes the one before, as on Android.
@MainActor
public final class AppModel: ObservableObject, SnapshotCache {
    /// What fills the window.
    public enum Root: Hashable, Sendable {
        /// Opening the server used last, at start.
        case starting
        /// The servers, with `signingIn` on top.
        case servers
        /// "Who's watching?", by itself.
        case profiles
        /// The signed-in app: `shell`'s sections.
        case signedIn
    }

    /// What the player needs beside the server: this install's client id,
    /// where late reports are kept, the quality picked and Automatic's
    /// ceilings as remembered, a clock and the engine. Tests replace them.
    public struct PlayerSetup {
        public var clientId: String
        /// `nil`: `Application Support/Pley`.
        public var lateReports: URL?
        /// The quality picked, per kind of network.
        public var quality: any QualityMemory
        /// Automatic's ceiling of the server at an origin.
        public var ceilings: (String) -> any CeilingMemory
        public var clock: any PlayerClock
        public var engines: @MainActor () -> any PlayerEngine
        /// The live player's engine.
        public var liveEngines: @MainActor () -> any LiveEngine
        /// The subtitle sync's offsets, per file and profile.
        public var subtitleOffsets: any SubtitleOffsets
        /// Music's output, made when music first plays.
        public var musicOutputs: @MainActor () -> any MusicOutput
        /// The system's Now Playing and remote commands.
        public var nowPlaying: @MainActor () -> any NowPlayingSystem
        /// A random number below its argument, for shuffling music.
        public var random: @Sendable (Int) -> Int
        /// What the profile's remotes call this device, read as each player starts.
        public var deviceName: @MainActor () -> String?
        /// What kind of device this is, as the event stream tells the profile's remotes.
        public var deviceKind: @MainActor () -> DeviceKind?

        public init(clientId: String = ClientID.current(), lateReports: URL? = nil,
                    quality: any QualityMemory = DefaultsQuality(),
                    ceilings: @escaping (String) -> any CeilingMemory = { DefaultsCeiling(origin: $0) },
                    clock: any PlayerClock = SystemPlayerClock(),
                    engines: @escaping @MainActor () -> any PlayerEngine = { AVPlayerEngine() },
                    liveEngines: @escaping @MainActor () -> any LiveEngine = { AVLiveEngine() },
                    subtitleOffsets: any SubtitleOffsets = DefaultsSubtitleOffsets(),
                    musicOutputs: @escaping @MainActor () -> any MusicOutput = { AVMusicOutput() },
                    nowPlaying: @escaping @MainActor () -> any NowPlayingSystem = { SystemNowPlaying() },
                    random: @escaping @Sendable (Int) -> Int = { Int.random(in: 0..<$0) },
                    deviceName: @escaping @MainActor () -> String? = { DeviceName.current },
                    deviceKind: @escaping @MainActor () -> DeviceKind? = { DeviceKind(rawValue: DeviceName.kind) }) {
            self.clientId = clientId
            self.lateReports = lateReports
            self.quality = quality
            self.ceilings = ceilings
            self.clock = clock
            self.engines = engines
            self.liveEngines = liveEngines
            self.subtitleOffsets = subtitleOffsets
            self.musicOutputs = musicOutputs
            self.nowPlaying = nowPlaying
            self.random = random
            self.deviceName = deviceName
            self.deviceKind = deviceKind
        }
    }

    @Published public private(set) var root: Root = .starting {
        didSet {
            followLanguage()
            followAppearance()
        }
    }
    /// The servers' navigation: a server's sign-in on top of the list.
    /// Bound to its `NavigationStack`, so Back pops it.
    @Published public var signingIn: [ServerEntry] = []
    /// "Who's watching?" was opened from the signed-in app (Switch profile),
    /// so it can go back without a choice.
    @Published public private(set) var profilesFromShell = false
    /// "Who's watching?" is Apple TV's start gate: going on as the profile
    /// in use asks for its PIN when it has one, as on Android TV.
    @Published public private(set) var profilesAtStart = false
    /// Who the app acts as on the open server, when signed in.
    @Published public private(set) var user: User? {
        didSet {
            followLanguage()
            followAppearance()
            readListening()
        }
    }
    /// The theme and accent the screens draw in (docs/THEMES.md): the
    /// profile's pick on this device while the app is inside it, Midnight
    /// in its own accent outside one (the servers, signing in, "Who's
    /// watching?"). At start, until the app knows who is signed in, the
    /// palette shown last, so a start inside a profile draws its pick from
    /// the first screen. The apps put it in their root's environment.
    @Published public private(set) var palette: Palette = .default
    /// How long the profile listened to audiobooks on this device, by day
    /// (Listen's Listening Time and Streak).
    @Published public private(set) var listening = ListeningLog()
    /// The language the app is shown in (docs/APPLE.md, "Languages"): the
    /// account's, else this device's, else the server's, else English. The
    /// apps put `locale` in their root's environment and remake their
    /// views when it changes.
    @Published public private(set) var language: Language = .english
    /// The locale the language is shown in: the device's own where the
    /// device is in that language (fr-CA keeps its dates), else
    /// the language alone.
    @Published public private(set) var locale = Locale(identifier: "en")
    /// The language picked on this device with the globe before signing
    /// in; `nil`: Automatic, the device's own.
    @Published public private(set) var pickedLanguage: Language?
    /// How dates and times are written on this device (Settings' Date
    /// format and Time format). The apps remake their views when it
    /// changes, as for the language, so every date shows the new way.
    @Published public private(set) var dateTimeFormats = DateTimeFormats()
    /// The open server's default Date format and Time format (`GET
    /// /api/server`), which this device's Automatic takes; the apps remake
    /// their views when it changes too.
    @Published public private(set) var serverFormats = DateTimeFormats()
    /// The server open, by the name it gave.
    @Published public private(set) var server: ServerEntry? {
        didSet {
            followAppearance()
            readListening()
        }
    }
    /// Where the open server signs apps in, as the session read it: `nil`
    /// until it has (a start without the network).
    @Published public private(set) var serverMetadata: ServerMetadata?
    /// Why the servers or sign-in show by themselves (a sign-in that ended,
    /// the last server not answering at start); the screen clears it.
    @Published public var notice: String?
    /// Goes up whenever Home's rows may have changed (a new sign-in, another profile).
    @Published public private(set) var homeVersion = 0
    /// The playback open, if any; the player screens show it.
    @Published public private(set) var player: PlaybackController?
    /// The video plays in Picture in Picture: the player screen is put
    /// away meanwhile, and the playback stays open.
    @Published public private(set) var pictureInPicture = false
    /// The playback the player screen shows: `player`, except while it
    /// plays in Picture in Picture.
    public var playerShown: PlaybackController? { pictureInPicture ? nil : player }
    /// The live player open, if any: one playback at a time, so it and `player` are never both open.
    @Published public private(set) var livePlayer: LivePlayerModel?
    /// Goes up whenever the profile's sessions may have changed (`sessions_changed`, the event
    /// stream connecting again, the app back in front): what lists them (the remote) reads them again.
    @Published public private(set) var sessionsVersion = 0
    /// The Mac: a playback a cast from another device asked for, which the
    /// app's window opens in a window of its own (`castOpened`), as its
    /// pages do. iPhone, iPad and Apple TV play it at once.
    @Published public private(set) var castOpening: CastOpening?
    /// What changed on the server last (its events, gathered for 0.3 s,
    /// and this app's own writes): the screens showing it read it again.
    @Published public private(set) var change: ServerChange?
    /// The scans running, by library.
    @Published public private(set) var scans: [Int: ScanStatus] = [:]
    /// The server can't be reached: the screens show what was saved of
    /// them, the banner says so, and the app tries again (`reconnect`).
    @Published public private(set) var offline = false

    public let session: SessionManager
    public let servers: ServerRepository
    public let images: ImageLoader
    public let transport: HTTPTransport
    /// The sign-in sheet, on iPhone, iPad and Mac; `nil` on Apple TV.
    public let authenticator: (any WebAuthenticator)?
    /// Starts a search of the local network.
    public let discover: @Sendable () -> AsyncStream<DiscoveryState>
    /// What this device plays, read once signed in, before anything plays.
    public let caps: DeviceCaps
    /// The players' report queue: it outlives each player, so a closed
    /// player's last report and the end of its session still go out.
    public let reporter = SessionReporter()
    public let playerSetup: PlayerSetup
    /// This device's settings.
    public let settings: AppSettings
    /// The signed-in app's sections and their navigation.
    public let shell: ShellModel
    /// The server's events, made into changes.
    public let serverEvents = ServerEvents()
    /// Live TV on the open server, shared by its pages, Search and the live player.
    public let live: LiveTvRepository
    /// Requests on the open server: the summary behind their ways in, and their news.
    public let requests: RequestsRepository
    /// Music, for the app's whole life: it plays on with no screen open.
    public private(set) lazy var music: MusicPlayback = makeMusic()
    /// The system's Now Playing: music, video or Live TV, whichever played last.
    public let nowPlaying: NowPlayingCenter
    #if os(iOS) || os(tvOS)
    /// The audio session: music's, a video's, or none.
    public let audio = AudioSessionController()
    #endif
    /// The item actions and the marks they made.
    public private(set) lazy var actions = ItemActionsModel(app: self)
    /// The profile's other devices and what plays on them: the remote, and
    /// "Play on…" (iPhone, iPad and Mac; Apple TV only takes casts).
    public private(set) lazy var remote = RemoteModel(app: self)
    /// The downloads (iPhone, iPad and Mac); none on Apple TV.
    public let downloads: any DownloadsService
    /// The screens as last read, per server and profile, for when the
    /// server can't be reached; `nil`: nothing is saved (tests).
    public let snapshots: SnapshotStore?
    /// Apple TV's Top Shelf: Home's Continue Watching, written for the
    /// extension; `nil` elsewhere, and on a build without App Groups.
    public let shelf: TopShelfWriter?
    /// A Top Shelf link that came before the app could act on it (at
    /// start, or while "Who's watching?" shows).
    private var shelfLink: ShelfLink?
    private var rootWatch: AnyCancellable?
    /// When the server is tried again after it couldn't be reached: then every minute.
    public static let reconnectDelays: [Double] = [2, 5, 15, 30]
    public static let reconnectEvery: Double = 60
    /// How long a try waits for the server's answer.
    public static let reconnectWait: Duration = .seconds(10)
    private var reconnectTask: Task<Void, Never>?
    /// The sign-in read for the downloads after a wake in the background.
    private var wake: Task<Void, Never>?
    /// The device's languages, the one it prefers first, and where the language shown goes (`ShownLanguage`).
    private let deviceLanguages: () -> [String]
    private let applyLanguage: (Language, Locale) -> Void
    /// Where the Date format and Time format go, and the server's default with them (`DateFormats`).
    private let applyFormats: (DateTimeFormats, DateTimeFormats) -> Void
    /// The open server's language, once `GET /api/server` answered (`known`); `code` is `nil` before one was chosen.
    private var serverLanguage: (known: Bool, code: String?) = (false, nil)
    /// The server answered the account's language with `404` or `405`: a
    /// Pley from before languages, whose Language row picks on this device.
    @Published private var languageRouteMissing = false
    private var started = false
    /// Wakes the reconnect loop when the network changes.
    private var paths: NWPathMonitor?
    /// The network changed since the last try.
    private var pathChanged = false
    /// The event stream of a server's API, naming this device as a
    /// receiver (the tests give their own).
    private let eventSignals: @Sendable (PleyAPI, EventReceiver?) -> AsyncStream<EventSignal>
    /// The receiver the event stream running names: it opens again when
    /// what the device takes changes (Live TV comes or goes).
    private var streamedReceiver: EventReceiver?
    private var receiverWatch: AnyCancellable?
    /// "Playing from …" for the playback a cast opens: its player says it
    /// as it starts (on the Mac, in the window it opens).
    private var pendingCastSaid: (opening: CastOpening, text: String)?
    /// Whether this is the Apple TV app, which asks "Who's watching?" at start.
    private let tv: Bool
    /// Whether the app is in the foreground: screens poll what moves only
    /// then, and the event stream runs then, or while music plays in the background.
    public private(set) var active = true
    private var eventsRunning = false

    private var listener: Task<Void, Never>?
    /// Counts playbacks asked for, so only the latest of two quick ones opens.
    private var plays = 0
    /// One queue of late reports per server and profile, shared by every
    /// sign-in and playback, so two never send the same report.
    private var late: [String: LateReports] = [:]
    /// What the video or the live player shows the system, as they change.
    private var playerWatch: AnyCancellable?
    private var liveWatch: AnyCancellable?
    private var requestsWatch: AnyCancellable?
    private var playersWatch: AnyCancellable?
    /// Requests' news waiting for the player to close: never over a video.
    private var heldNews: [RequestNews] = []
    /// The most news kept while a player shows.
    public static let heldNewsMax = 3
    /// The time between held news, one toast's time; shorter in tests.
    public var heldNewsGap: Double = ShellModel.toastSeconds
    /// The held news being told, one after another.
    private var heldNewsTask: Task<Void, Never>?
    /// Apple TV: requests' news waiting to pop up, oldest first. The shell
    /// shows the first once nothing else needs the remote, and takes it off
    /// (`noticeShown`).
    @Published public private(set) var notices: [RequestNews] = []
    /// What the system's Now Playing was told last of a video, to send only what changed.
    private var videoShown: (info: NowPlayingInfo, at: Int64)?
    /// The picture Now Playing shows for the music or video playing: its path and the image.
    private var artwork: (path: String, image: CGImage)?
    private var artworkTask: Task<Void, Never>?

    public var client: AppClient { session.client }

    public init(session: SessionManager, servers: ServerRepository, transport: HTTPTransport,
                authenticator: (any WebAuthenticator)?,
                discover: @escaping @Sendable () -> AsyncStream<DiscoveryState>,
                caps: DeviceCaps? = nil, playerSetup: PlayerSetup = PlayerSetup(),
                settings: AppSettings = AppSettings(), tv: Bool = ShellModel.isTV,
                downloads: (any DownloadsService)? = nil, snapshots: SnapshotStore? = nil,
                shelf: ((@escaping @Sendable (String, Int) async throws -> Data) -> TopShelfWriter?)? = nil,
                eventSignals: @escaping @Sendable (PleyAPI, EventReceiver?) -> AsyncStream<EventSignal> = {
                    EventStream(api: $0, receiver: $1).signals()
                },
                deviceLanguages: @escaping () -> [String] = { ["en-US"] },
                applyLanguage: @escaping (Language, Locale) -> Void = { _, _ in },
                applyFormats: @escaping (DateTimeFormats, DateTimeFormats) -> Void = { _, _ in }) {
        self.session = session
        self.deviceLanguages = deviceLanguages
        self.applyLanguage = applyLanguage
        self.applyFormats = applyFormats
        self.downloads = downloads ?? NoDownloads()
        self.snapshots = snapshots
        // The shelf reads the open server's pictures as they are.
        self.shelf = shelf? { [session] path, width in
            guard let api = await session.api else { throw PleyError.signedOut }
            return try await api.image(path: path, width: width)
        }
        self.servers = servers
        self.transport = transport
        self.authenticator = authenticator
        self.discover = discover
        self.caps = caps ?? DeviceCaps()
        self.playerSetup = playerSetup
        self.settings = settings
        self.tv = tv
        palette = settings.lastPalette
        shell = ShellModel(settings: settings, tv: tv)
        nowPlaying = NowPlayingCenter(system: playerSetup.nowPlaying())
        self.eventSignals = eventSignals
        live = LiveTvRepository { [session] in
            guard let api = await session.api else { throw PleyError.signedOut }
            return api
        }
        requests = RequestsRepository(api: { [session] in
            guard let api = await session.api else { throw PleyError.signedOut }
            return api
        }, settings: settings, tv: tv)
        // One loader for the app, always with the open server's API.
        images = ImageLoader { [session] path, width in
            guard let api = await session.api else { throw PleyError.signedOut }
            return try await api.image(path: path, width: width)
        }
        serverEvents.onChange = { [weak self] change in
            guard let self else { return }
            self.actions.followed(change)
            self.change = change
            if change.libraries || change.everything { self.loadLibraries() }
            if change.live || change.everything {
                self.loadLiveTv()
                self.live.refresh()
            } else if change.recordings {
                // Whether the profile has recordings may have changed, and with it whether Live TV shows.
                self.loadLiveTv()
            }
        }
        serverEvents.onScans = { [weak self] scans in self?.scans = scans }
        // A link waiting acts once the app shows what it can act on.
        rootWatch = $root.dropFirst().removeDuplicates().sink { [weak self] _ in
            Task { @MainActor in self?.settleShelfLink() }
        }
        live.cache = self
        requests.cache = self
        requests.onChange = { [weak self] change in self?.note(ServerChange(requests: change)) }
        serverEvents.onRequestChange = { [weak self] change in self?.requests.heard(change) }
        serverEvents.onRequestNews = { [weak self] news in self?.requests.heard(news) }
        serverEvents.onRequestsSettings = { [weak self] in self?.requests.settingsChanged() }
        serverEvents.onConnection = { [weak self] connected in self?.requests.setStreaming(connected) }
        requestsWatch = requests.$summary.sink { [weak self] summary in
            self?.shell.setRequestsEntry(.of(.of(summary)), known: summary != nil)
        }
        requests.onNews = { [weak self] news in self?.heard(news) }
        playersWatch = $player.combineLatest($livePlayer).sink { [weak self] player, live in
            guard player == nil, live == nil else { return }
            Task { @MainActor in self?.showHeldNews() }
        }
        serverEvents.onSessionStopped = { [weak self] id, message, byAdmin in
            self?.sessionStopped(id, message: message, byAdmin: byAdmin)
        }
        serverEvents.onLiveTakenOver = { [weak self] id, message in self?.livePlayer?.playback.takenOver(id, message: message) }
        serverEvents.onPlayerCommand = { [weak self] id, command in self?.playerCommand(id, command) }
        serverEvents.onCast = { [weak self] receiverId, target, from in
            self?.heardCast(receiverId, target, from: from)
        }
        // Live TV coming or going changes what this device takes from a remote: the stream says it again.
        receiverWatch = shell.$liveTv.map { $0?.available == true }.removeDuplicates().dropFirst()
            .sink { [weak self] _ in
                // `@Published` tells before it sets: read once it has.
                Task { @MainActor in self?.receiverMayHaveChanged() }
            }
        // In the background nothing shows the list: coming back to the front reads it.
        serverEvents.onSessionsChanged = { [weak self] in
            guard let self, self.active else { return }
            self.sessionsVersion += 1
        }
        #if os(iOS) || os(tvOS)
        audio.onPause = { [weak self] in
            self?.music.interrupted()
            self?.player?.pause()
        }
        audio.onResumeMusic = { [weak self] in self?.music.play() }
        #endif

        // The language shown last, before the server says which: nothing shows in another first.
        pickedLanguage = settings.pickedLanguage
        showLanguage(settings.lastLanguage ?? settings.pickedLanguage ?? Language.ofDevice(deviceLanguages()) ?? .english)
        dateTimeFormats = settings.dateTimeFormats
        applyFormats(dateTimeFormats, serverFormats)
    }

    /// The app as it runs: the Keychain, the system's sign-in sheet and
    /// Bonjour; `downloads` makes the downloads (iPhone, iPad and Mac) with
    /// the settings and the connection's gate.
    public static func live(downloads: ((AppSettings, ConnectionGate) -> any DownloadsService)? = nil) -> AppModel {
        let transport = HTTPTransport(userAgent: UserAgent.current)
        // Another network has every server prove itself again before its next token.
        NetworkChanges.shared.follow()
        let servers = ServerRepository()
        let session = SessionManager(transport: transport, servers: servers)
        let discovery = LocalServers(transport: transport)
        let settings = AppSettings()
        #if os(iOS) || os(macOS)
        // Settings' "Sign in privately", read at each sign-in.
        let authenticator: (any WebAuthenticator)? = SystemWebAuthenticator { settings.privateSignIn }
        let shelf: ((@escaping @Sendable (String, Int) async throws -> Data) -> TopShelfWriter?)? = nil
        #else
        let authenticator: (any WebAuthenticator)? = nil
        let shelf: ((@escaping @Sendable (String, Int) async throws -> Data) -> TopShelfWriter?)? = {
            TopShelfWriter.appGroup(images: $0)
        }
        #endif
        return AppModel(session: session, servers: servers, transport: transport, authenticator: authenticator,
                        discover: { discovery.browse() }, settings: settings,
                        downloads: downloads?(settings, transport.gate), snapshots: SnapshotStore(), shelf: shelf,
                        deviceLanguages: { ShownLanguage.deviceLanguages },
                        applyLanguage: { ShownLanguage.show($0, locale: $1) },
                        applyFormats: { DateFormats.show($0, server: $1) })
    }

    /// At start: opens the server used last when the app is signed in to
    /// it, and shows the servers otherwise.
    public func start() async {
        guard root == .starting, !started else { return }
        started = true
        // A wake for the downloads opens the session too: it finishes first.
        await wake?.value
        listen()
        guard let last = await servers.lastUsed() else {
            root = .servers
            return
        }
        do {
            switch try await session.open(origin: last.origin, id: last.id) {
            case .signedIn(let user):
                await opened(last.origin, id: last.id, name: last.name)
                await startAs(user)
            case .signedOut:
                downloads.signedIn(nil)
                root = .servers
            }
        } catch {
            // Out of reach: what was saved shows, while the app tries again.
            if LateReports.unreachable(error), await startOffline(last) { return }
            downloads.signedIn(nil)
            root = .servers
            notice = localized("\(last.name): \(describe(error))")
        }
    }

    /// iPhone and iPad: the system woke the app in the background for the
    /// downloads, and no window shows, so `start()` doesn't run. The
    /// downloads go on as the profile signed in last on the server used
    /// last, with the sign-in kept for it and without asking the server.
    public func wakeForDownloads() async {
        guard downloads.available, !started else { return }
        if wake == nil {
            wake = Task { [weak self] in await self?.scopeDownloadsAsLast() }
        }
        await wake?.value
    }

    private func scopeDownloadsAsLast() async {
        guard let last = await servers.lastUsed(), let profileId = settings.lastProfile(origin: last.origin),
              !started, await session.openSaved(origin: last.origin, id: last.id),
              let api = await session.api, let origin = await session.origin
        else { return }
        let tokens = await session.tokens
        let caps = caps
        downloads.signedIn(DownloadScope(origin: origin, profileId: profileId, api: api, tokens: tokens,
                                         caps: { await caps.warmUp().report }))
    }

    /// Starts on `last` without the server, as the profile used last, from
    /// its saved screens: when a sign-in is kept and its profile was saved.
    /// Apple TV's start gate needs the server, which checks a profile's PIN,
    /// so the app starts offline only where the gate would open Home.
    private func startOffline(_ last: SavedServer) async -> Bool {
        guard let snapshots, let profileId = settings.lastProfile(origin: last.origin),
              StartGate.decide(tv: tv, household: settings.household(origin: last.origin).map(\.id),
                               alwaysStartAs: settings.alwaysStartAs(origin: last.origin), current: profileId) == .home,
              let data = await snapshots.read(origin: last.origin, profileId: profileId, key: SnapshotKeys.me),
              let saved = try? PleyJSON.decoder.decode(User.self, from: data),
              await session.openSaved(origin: last.origin, id: last.id)
        else { return false }
        await opened(last.origin, id: last.id, name: last.name)
        user = saved
        homeVersion += 1
        signingIn = []
        root = .signedIn
        wentOffline()
        loadLibraries()
        loadLiveTv()
        await scopeDownloads()
        return true
    }

    /// Opens `entry`: Home when the app is signed in to it, its sign-in otherwise.
    public func open(_ entry: ServerEntry) async throws {
        let state = try await session.open(origin: entry.origin, id: entry.id)
        notice = nil
        let before = server?.origin
        await opened(entry.origin, id: entry.id, name: entry.name, saved: entry.saved, found: entry.found)
        // Another server isn't out of reach because this one was.
        if before != server?.origin { goOnline() }
        switch state {
        case .signedIn(let user):
            let another = before != server?.origin
            // Another server's pages don't belong to this one, nor its event stream.
            if another {
                music.stop()
                stopEvents()
                requests.reset()
                shell.reset()
                actions.reset()
            }
            // Coming in from the servers (a start that couldn't reach this
            // one, another server): Apple TV's start gate, as at start, so
            // the servers are no way past "Who's watching?" and a PIN.
            if another || self.user == nil {
                await startAs(user)
            } else {
                show(user, chooseProfile: false)
            }
        case .signedOut:
            user = nil
            root = .servers
            signingIn = [server ?? entry]
        }
    }

    /// A sign-in finished: Home, with "Who's watching?" first when the
    /// household has more than one profile.
    public func signedIn(_ user: User) async {
        notice = nil
        // The sign-in just reached the server.
        goOnline()
        let household = (try? await session.profiles?.profiles()) ?? []
        noteHousehold(household)
        music.stop()
        shell.reset()
        actions.reset()
        // A new token, perhaps on another server: its own stream.
        stopEvents()
        show(user, chooseProfile: household.count > 1)
    }

    /// The sign-in moved to another profile: Home, as that profile.
    public func profileChanged() async {
        await closePlayer()
        closeLivePlayer()
        music.stop()
        if let api = await session.api, let user = try? await api.me() {
            self.user = user
            signedInNow(user)
        }
        homeVersion += 1
        sessionsVersion += 1
        heldNews = []
        notices = []
        shell.reset()
        actions.reset()
        profilesFromShell = false
        profilesAtStart = false
        root = .signedIn
        // Another profile's token: its own stream.
        restartEvents()
    }

    /// Ends the sign-in on the open server; the servers show.
    public func signOut() async {
        await closePlayer()
        closeLivePlayer()
        music.stop()
        stopEvents()
        await session.signOut()
        // The downloads stay on the device, for when this profile signs in again.
        downloads.signedIn(nil)
        shelf?.clear()
        goOnline()
        user = nil
        requests.reset()
        heldNews = []
        notices = []
        shell.reset()
        actions.reset()
        root = .servers
        signingIn = []
    }

    /// Signs out of `entry` and removes it from the list.
    public func forget(_ entry: ServerEntry) async throws {
        try await session.forget(origin: entry.origin)
        // A server forgotten takes its downloads and saved screens with it.
        downloads.forgetServer(entry.origin)
        await snapshots?.clear(origin: entry.origin)
        shelf?.forget(origin: entry.origin)
        settings.setServerDateTimeFormats(DateTimeFormats(), origin: entry.origin)
        if server?.origin == entry.origin {
            goOnline()
            server = nil
            serverMetadata = nil
            showServerFormats(DateTimeFormats())
            user = nil
            requests.reset()
        }
    }

    /// Signs in again on the open server, for the scopes this sign-in came
    /// before (requests, approvals, managing the server): its sign-in shows
    /// over the servers, saying why (`notice`; requests' by default).
    /// Signing in brings the app back with the new scopes.
    public func signInAgain(notice: String? = nil) {
        guard let server else { return }
        Task { await closePlayer() }
        self.notice = notice ?? RequestWords.signInNotice
        root = .servers
        signingIn = [server]
    }

    /// Asks the server again who the profile is, after it stopped letting
    /// the app manage it (the role taken away elsewhere): Me then says so.
    public func recheckUser() async {
        if let api = await session.api, let fresh = try? await api.me() { user = fresh }
    }

    /// Signing in again was given up: the app as it was.
    public func cancelSignInAgain() {
        guard user != nil else { return }
        notice = nil
        signingIn = []
        root = .signedIn
    }

    /// The servers, keeping the sign-in; with `adding`, the address
    /// field is ready for a new one (the Mac's File → Add Server…).
    public func showServers(adding: Bool = false) {
        Task { await closePlayer() }
        root = .servers
        signingIn = []
        if adding { addingServer = true }
    }

    /// Set by Add Server…: the servers' address field takes the keys. The
    /// servers screen clears it once it has (`addingServerShown`).
    @Published public private(set) var addingServer = false

    public func addingServerShown() {
        addingServer = false
    }

    /// Whether Switch profile is offered: the sign-in has the `profiles`
    /// scope, and the household, as last seen, has more than one profile
    /// (or hasn't been seen yet).
    public var canSwitchProfile: Bool {
        guard let user, user.scopes.contains("profiles") else { return false }
        guard let origin = server?.origin else { return true }
        let household = settings.household(origin: origin)
        return household.isEmpty || household.count > 1
    }

    /// Back from a server's sign-in to the servers.
    public func closeSignIn() {
        signingIn = []
    }

    /// "Who's watching?", from the signed-in app (Switch profile).
    public func showProfiles() {
        guard user != nil else { return }
        profilesFromShell = true
        profilesAtStart = false
        root = .profiles
    }

    /// The profile as the server now says it is (after a change to its track defaults).
    func updated(_ user: User) {
        guard user.id == self.user?.id else { return }
        var user = user
        // The server's answer to a write may leave the token's scope out.
        if user.scope == nil { user.scope = self.user?.scope }
        self.user = user
    }

    /// The household as just read: kept, so the next start knows it
    /// without the network, and Settings can offer "Always start as".
    public func noteHousehold(_ profiles: [HouseholdProfile]) {
        guard let origin = server?.origin, !profiles.isEmpty else { return }
        // Switch Profile follows it.
        objectWillChange.send()
        settings.setHousehold(profiles.map { ($0.id, $0.name) }, origin: origin)
    }

    /// "Who's watching?" ends without a switch: the profile in use stays.
    public func keepProfile() {
        guard user != nil else { return }
        profilesFromShell = false
        profilesAtStart = false
        root = .signedIn
    }

    // MARK: Playing

    /// Plays `request` on the open server, after closing the playback
    /// before (its `stopped` report and `DELETE` go first). `nil` when
    /// signed out, or when another play was asked for meanwhile.
    @discardableResult
    public func play(_ request: PlayRequest) async -> PlaybackController? {
        plays += 1
        let asked = plays
        music.pauseForVideo()
        closeLivePlayer()
        await closePlayer()
        guard asked == plays, let user, let api = await session.api, let origin = await session.origin,
              asked == plays
        else { return nil }
        let environment = PlaybackEnvironment(
            api: api, caps: caps, clientId: playerSetup.clientId, reporter: reporter,
            late: lateReports(origin: origin, profileId: user.id), quality: playerSetup.quality,
            ceiling: playerSetup.ceilings(origin), clock: playerSetup.clock, engines: playerSetup.engines,
            subtitleOffsets: playerSetup.subtitleOffsets, profileId: user.id,
            autoplayNext: settings.autoplayNext, local: downloads.local, subtitleStyle: settings,
            deviceName: playerSetup.deviceName())
        let controller = PlaybackController(request: request, environment: environment)
        // Started first, so the screens get its AVPlayer with it.
        controller.start()
        if let said = castSaid(for: .video(request)) { controller.say(said) }
        player = controller
        follow(controller)
        return controller
    }

    /// Ends the playback open (`controller`, when given, only if it is
    /// still the one open): `stopped`, then `DELETE`, waiting for the
    /// reports 2 s at most.
    public func closePlayer(_ controller: PlaybackController? = nil) async {
        guard let current = player, controller == nil || controller === current else { return }
        player = nil
        pictureInPicture = false
        followBackground()
        playerWatch = nil
        videoShown = nil
        nowPlaying.release(.video)
        playbackChanged()
        await current.close()
    }

    /// Picture in Picture started: the player screen goes away, and the
    /// video goes on in its window.
    public func pictureInPictureStarted() {
        guard player != nil else { return }
        pictureInPicture = true
        followBackground()
    }

    /// Picture in Picture asks for the player back: it shows again.
    public func pictureInPictureRestored() {
        pictureInPicture = false
    }

    /// Picture in Picture closed with its ✕: the playback ends, as it would
    /// closing the player.
    public func pictureInPictureClosed() {
        guard pictureInPicture else { return }
        pictureInPicture = false
        followBackground()
        Task { await closePlayer() }
    }

    /// Opens the live player on `request`'s channel, closing what played
    /// before (a video, or another channel). `seen`: the channel as the
    /// list showed it, so its name shows at once.
    @discardableResult
    public func watchLive(_ request: LiveRequest, seen: LiveChannel? = nil) async -> LivePlayerModel? {
        plays += 1
        let asked = plays
        music.pauseForVideo()
        closeLivePlayer()
        await closePlayer()
        guard asked == plays, user != nil else { return nil }
        let playback = LivePlayback(live: live, clientId: playerSetup.clientId, clock: playerSetup.clock,
                                    engines: playerSetup.liveEngines, controls: LivePlayerModel.controls,
                                    deviceName: playerSetup.deviceName())
        let model = LivePlayerModel(request: request, live: live, playback: playback, seen: seen,
                                    toast: { [weak self] text in self?.shell.show(text) })
        if let said = castSaid(for: .live(request)) { model.showBanner(said) }
        livePlayer = model
        follow(model)
        return model
    }

    /// Closes the live player: its session ends at the server.
    public func closeLivePlayer() {
        guard let current = livePlayer else { return }
        livePlayer = nil
        liveWatch = nil
        nowPlaying.release(.live)
        playbackChanged()
        current.close()
    }

    /// Live TV's page for the server and profile open.
    public func liveTvModel() -> LiveTvModel {
        LiveTvModel(live: live, settings: settings, origin: server?.origin ?? "", profileId: user?.id ?? 0,
                    toast: { [weak self] text in self?.shell.show(text) })
    }

    /// The reports of this server and profile that couldn't go out before:
    /// one queue per file, whoever asks for it.
    func lateReports(origin: String, profileId: Int) -> LateReports {
        let key = LateReports.key(origin: origin, profileId: profileId)
        if let queue = late[key] { return queue }
        let queue = LateReports(origin: origin, profileId: profileId, directory: playerSetup.lateReports,
                                clock: playerSetup.clock)
        late[key] = queue
        return queue
    }

    // MARK: Music and Now Playing

    /// Plays `tracks` (music's, in the order given) from the one at
    /// `start`; with `shuffle`, in a random order that starts there. A
    /// video or Live TV playing closes first (on the Mac, its window). On
    /// Apple TV, the Now Playing tab shows.
    public func playMusic(_ tracks: [ItemSummary], start: Int = 0, shuffle: Bool = false) async {
        let first = tracks.indices.contains(start) ? start : 0
        let playable = tracks.enumerated().filter { $0.element.kind == .track }
        guard !playable.isEmpty, user != nil else { return }
        let from = playable.firstIndex { $0.offset >= first } ?? 0
        plays += 1
        closeLivePlayer()
        await closePlayer()
        music.play(tracks: playable.map(\.element), start: from, shuffle: shuffle)
        if tv { shell.select(.nowPlaying) }
    }

    /// Plays `book`'s `parts` (its children, in order) from the one at
    /// `start`, `atMs` into it, at the books' speed. A video or Live TV
    /// playing closes first.
    public func playBook(_ book: ItemSummary, parts: [ItemSummary], start: Int = 0, atMs: Int = 0) async {
        let playable = parts.filter { $0.kind == .part }
        guard !playable.isEmpty, user != nil else { return }
        let from = parts.indices.contains(start) ? playable.firstIndex { $0.id == parts[start].id } ?? 0 : 0
        plays += 1
        closeLivePlayer()
        await closePlayer()
        music.setSpeed(settings.bookSpeed)
        music.play(book: book, parts: playable, start: from, atMs: atMs)
        if tv { shell.select(.nowPlaying) }
    }

    /// The listening log of the profile signed in, read again for another profile or server.
    private func readListening() {
        guard let user, let origin = server?.origin else {
            listening = ListeningLog()
            return
        }
        listening = settings.listening(origin: origin, profileId: user.id)
    }

    /// `ms` of a book heard now, added to the profile's listening.
    private func addListening(ms: Int) {
        guard let user, let origin = server?.origin else { return }
        var log = settings.listening(origin: origin, profileId: user.id)
        log.add(ms: ms, at: playerSetup.clock.wall())
        settings.setListening(log, origin: origin, profileId: user.id)
        listening = log
    }

    /// The books' speed on this device, kept for the next book.
    public func setBookSpeed(_ speed: Double) {
        music.setSpeed(speed)
        settings.bookSpeed = music.bookSpeed
    }

    private func makeMusic() -> MusicPlayback {
        let setup = playerSetup
        let environment = MusicEnvironment(
            api: { [session] in
                guard let api = await session.api else { throw PleyError.signedOut }
                return api
            },
            caps: { [caps] in await caps.warmUp().report },
            // Music's own id: a video starting doesn't end music's session, nor the other way round.
            clientId: String((setup.clientId + "-music").prefix(128)),
            reporter: reporter,
            late: { [weak self] in
                guard let self, let user = self.user, let origin = await self.session.origin else { return nil }
                return self.lateReports(origin: origin, profileId: user.id)
            },
            clock: setup.clock, outputs: setup.musicOutputs, random: setup.random, deviceName: setup.deviceName(),
            chapters: { [weak self] id in await self?.partChapters(id) ?? [] },
            local: { [weak self] in self?.downloads.local },
            listened: { [weak self] ms in self?.addListening(ms: ms) })
        let music = MusicPlayback(environment: environment)
        music.setSpeed(settings.bookSpeed)
        music.onChange = { [weak self] state in self?.musicChanged(state) }
        return music
    }

    private func musicChanged(_ state: MusicState) {
        shell.setNowPlaying(state.active)
        playbackChanged()
        followBackground()
        guard state.active else {
            releaseMusicNowPlaying()
            return
        }
        let info = musicInfo(state)
        let owner = musicOwner
        if nowPlaying.owner == owner {
            nowPlaying.update(owner, info: info)
        } else if nowPlaying.owner == .music || nowPlaying.owner == .book {
            // A book after music, or music after a book: its own commands.
            takeMusicNowPlaying()
        } else if player == nil, livePlayer == nil, state.playing || nowPlaying.owner == nil {
            // Music played last: it owns Now Playing.
            takeMusicNowPlaying()
        }
    }

    /// Who music is in the system's Now Playing: a book has its own commands.
    private var musicOwner: NowPlayingCenter.Owner { music.state.isBook ? .book : .music }

    private func takeMusicNowPlaying() {
        nowPlaying.take(musicOwner, info: musicInfo(music.state)) { [weak self] event in self?.musicCommand(event) }
    }

    private func updateMusicNowPlaying() {
        nowPlaying.update(musicOwner, info: musicInfo(music.state))
    }

    private func releaseMusicNowPlaying() {
        nowPlaying.release(.music)
        nowPlaying.release(.book)
    }

    private func musicCommand(_ event: RemoteEvent) {
        switch event {
        case .play: music.play()
        case .pause: music.pause()
        case .toggle: music.toggle()
        case .next: music.next()
        case .previous: music.previous()
        case .seek(let ms):
            // A book with chapters shows the chapter: a place in it.
            let window = Self.nowPlayingWindow(music.state, positionMs: music.positionMs)
            music.seek(toMs: window.startMs + ms)
        case .skip(let seconds): music.skip(seconds: seconds)
        }
        // The place moved without the state changing: the system's clock follows.
        updateMusicNowPlaying()
    }

    private func musicInfo(_ state: MusicState) -> NowPlayingInfo {
        // A book's place as its state was made from: just after a seek the
        // output may still say where it was.
        let at = state.isBook ? music.progress.positionMs : music.positionMs
        let window = Self.nowPlayingWindow(state, positionMs: at)
        var info = NowPlayingInfo(title: window.title ?? state.track?.title ?? "", artist: state.artist,
                                  album: state.album, durationMs: window.durationMs,
                                  elapsedMs: max(at - window.startMs, 0),
                                  rate: state.playing ? state.speed : 0, kind: .audio,
                                  artwork: picture(state.artPath), artworkPath: state.artPath)
        info.defaultRate = state.speed
        return info
    }

    /// What the system's Now Playing shows of the part playing at
    /// `positionMs`: in a book with chapters, the chapter (its title, its
    /// start and length), as Prologue does, since an .m4b's one part is the
    /// whole book; else the whole track.
    public nonisolated static func nowPlayingWindow(_ state: MusicState, positionMs: Int)
        -> (title: String?, startMs: Int, durationMs: Int) {
        guard state.isBook, let at = state.chapterIndex(at: positionMs) else { return (nil, 0, state.durationMs) }
        let chapter = state.chapters[at]
        let title = BookWords.chapterTitle(chapter, index: at)
        return (title, chapter.startMs, max(state.chapterEnd(at) - chapter.startMs, 0))
    }

    /// A part's chapters: its file's, from the server (or what was saved),
    /// else its download's details.
    private func partChapters(_ id: Int) async -> [Chapter] {
        if !offline, let found = try? await cached(SnapshotKeys.item(id), { try await $0.item(id) }) {
            return found.files.first?.chapters ?? []
        }
        return await downloads.local?.detail(id)?.files.first?.chapters ?? []
    }

    /// Follows the video playing for the system's Now Playing, which it owns
    /// now. On Apple TV, AVKit's player shows Now Playing and hears the
    /// remote itself (tvOS can't turn that off): music only lets go of it.
    private func follow(_ controller: PlaybackController) {
        playbackChanged()
        #if os(tvOS)
        releaseMusicNowPlaying()
        playerWatch = nil
        #else
        videoShown = nil
        let info = videoInfo(controller)
        videoShown = (info, playerSetup.clock.now())
        nowPlaying.take(.video, info: info) { [weak self, weak controller] event in
            guard let controller, self?.player === controller else { return }
            switch event {
            case .play: controller.play()
            case .pause: controller.pause()
            case .toggle:
                if case .playing = controller.state.phase { controller.pause() } else { controller.play() }
            case .skip(let seconds): controller.seek(byMs: seconds * 1000)
            case .seek(let ms): controller.seek(toMs: ms)
            case .next, .previous: break
            }
        }
        playerWatch = controller.objectWillChange.sink { [weak self, weak controller] _ in
            // `objectWillChange` comes before the change: read it once made.
            Task { @MainActor in
                guard let self, let controller, self.player === controller else { return }
                self.videoChanged(controller)
            }
        }
        #endif
    }

    /// Tells the system what changed of the video: everything but the
    /// time, which its clock moves by itself, unless the time jumped.
    private func videoChanged(_ controller: PlaybackController) {
        let info = videoInfo(controller)
        let now = playerSetup.clock.now()
        if let shown = videoShown {
            var same = info
            same.elapsedMs = shown.info.elapsedMs
            let expected = shown.info.elapsedMs + Int(Double(now - shown.at) * shown.info.rate)
            if same == shown.info, abs(info.elapsedMs - expected) < 1_500 { return }
        }
        videoShown = (info, now)
        nowPlaying.update(.video, info: info)
    }

    private func videoInfo(_ controller: PlaybackController) -> NowPlayingInfo {
        let state = controller.state
        let playing: Bool = switch state.phase {
        case .playing: true
        default: false
        }
        let summary = controller.item?.summary
        let path = summary.flatMap { $0.kind == .episode ? $0.thumbUrl ?? $0.posterUrl : $0.posterUrl ?? $0.thumbUrl }
        return NowPlayingInfo(title: state.title, album: state.subtitle,
                              durationMs: state.durationMs > 0 ? state.durationMs : nil, elapsedMs: state.positionMs,
                              rate: playing ? state.speed : 0, kind: .video, artwork: picture(path), artworkPath: path)
    }

    /// Follows the live player: the channel and what is on, as live, with no commands.
    private func follow(_ model: LivePlayerModel) {
        playbackChanged()
        nowPlaying.take(.live, info: liveInfo(model)) { _ in }
        liveWatch = model.$channel.sink { [weak self, weak model] _ in
            Task { @MainActor in
                guard let self, let model, self.livePlayer === model else { return }
                self.nowPlaying.update(.live, info: self.liveInfo(model))
            }
        }
    }

    private func liveInfo(_ model: LivePlayerModel) -> NowPlayingInfo {
        let channel = model.channel
        return NowPlayingInfo(title: channel?.numberedName ?? localized("Live TV"), album: channel?.now?.title, rate: 1,
                              kind: .video, isLive: true, artwork: picture(channel?.logo), artworkPath: channel?.logo)
    }

    /// The picture at `path` for Now Playing (600 px at most), once read;
    /// `nil` meanwhile, and Now Playing is told again when it comes.
    private func picture(_ path: String?) -> CGImage? {
        guard let path else { return nil }
        if let artwork, artwork.path == path { return artwork.image }
        guard artworkTask == nil || artwork?.path != path else { return nil }
        artworkTask?.cancel()
        let images = images
        artworkTask = Task { [weak self] in
            guard let image = try? await images.image(path: path, widthPx: 600), !Task.isCancelled else { return }
            guard let self else { return }
            self.artworkTask = nil
            self.artwork = (path, image)
            self.showAgain()
        }
        return nil
    }

    /// What Now Playing shows, read again (a picture came).
    private func showAgain() {
        switch nowPlaying.owner {
        case .music?, .book?: updateMusicNowPlaying()
        case .video?:
            if let player { videoChanged(player) }
        case .live?:
            if let livePlayer { nowPlaying.update(.live, info: liveInfo(livePlayer)) }
        case nil: break
        }
    }

    /// A video or Live TV opened or closed: the audio session follows, and
    /// music, when it has a queue, owns Now Playing again once they close.
    private func playbackChanged() {
        #if os(iOS) || os(tvOS)
        if player != nil || livePlayer != nil {
            audio.use(.video)
        } else if music.active {
            audio.use(.music)
        } else {
            audio.use(nil)
        }
        #endif
        if player == nil, livePlayer == nil, nowPlaying.owner == nil, music.active {
            takeMusicNowPlaying()
        }
    }

    // MARK: The server's events

    /// The app came to the foreground (`true`) or left it: the event
    /// stream runs only in the foreground, or while something plays in
    /// the background. Back in
    /// front, everything shown is read again, since events were missed.
    public func sceneActive(_ active: Bool) {
        guard active != self.active else { return }
        self.active = active
        livePlayer?.sceneActive(active)
        requests.setForeground(active)
        if active {
            if offline { Task { await reconnect() } }
            // Conversions on the server are followed only while Pley is open.
            downloads.resume()
            startEvents()
            if user != nil {
                note(ServerChange(home: true, libraries: true, watchlist: true, everything: true))
                sessionsVersion += 1
            }
        } else if !playsInBackground {
            stopEvents()
        }
    }

    /// Music, or a video in Picture in Picture or on AirPlay, playing in the
    /// background keeps the event stream, so the profile's remotes reach it, as on
    /// Android; once it ends or music pauses, the system suspends the app,
    /// and the stream goes until something plays or the app is back.
    private func followBackground() {
        guard !active else { return }
        if playsInBackground { startEvents() } else { stopEvents() }
    }

    /// Music plays, or loads its next track meanwhile, or a video goes on in
    /// Picture in Picture or on a TV through AirPlay: its session keeps the
    /// controls it declared.
    private var playsInBackground: Bool {
        music.state.playing || music.state.loading || (pictureInPicture && player != nil)
            || player?.playsOnAirPlay == true
    }

    /// A change this app made itself: the other screens showing it follow.
    public func note(_ change: ServerChange) {
        serverEvents.note(change)
    }

    private func startEvents() {
        guard active || playsInBackground, user != nil, !offline, !eventsRunning else { return }
        eventsRunning = true
        let signals = eventSignals
        Task { [weak self] in
            guard let self, let api = await self.session.api, self.eventsRunning else { return }
            // What this device takes says whether Live TV shows: not known yet (a sign-in, another
            // profile), it is read first, so the stream opens once, saying it. A read that answered
            // meanwhile (`loadLiveTv`'s) may be newer: it stays.
            if self.shell.liveTv == nil, let summary = try? await self.live.summary(), self.user != nil,
               self.shell.liveTv == nil {
                self.shell.setLiveTv(summary)
            }
            guard self.eventsRunning else { return }
            let receiver = self.receiver
            self.streamedReceiver = receiver
            self.serverEvents.start(signals(api, receiver))
        }
    }

    private func stopEvents() {
        eventsRunning = false
        streamedReceiver = nil
        serverEvents.stop()
    }

    /// This device as the event stream names it, so the profile's remotes
    /// cast to it: this install's client id, the name and kind its play
    /// requests give, and what it plays: titles, music and playlists
    /// always, and Live TV's channels while Live TV shows.
    var receiver: EventReceiver {
        EventReceiver(id: receiverId, deviceName: playerSetup.deviceName(), deviceKind: playerSetup.deviceKind(),
                      casts: shell.hasChannels ? [.item, .live] : [.item])
    }

    /// The id the profile's remotes cast to this device by: its client id.
    public var receiverId: String { playerSetup.clientId }

    /// What this device takes may have changed: a stream running says it again.
    private func receiverMayHaveChanged() {
        guard eventsRunning, let streamed = streamedReceiver, streamed != receiver else { return }
        restartEvents()
    }

    private func restartEvents() {
        stopEvents()
        startEvents()
    }

    /// Something to tell of the profile's requests: a toast with Open, held
    /// while a video or a channel plays, and shown once it closes. On Apple
    /// TV, a pop-up's, which waits for the remote itself (`notices`).
    func heard(_ news: RequestNews) {
        guard user != nil else { return }
        if tv {
            notices.append(news)
            if notices.count > Self.heldNewsMax { notices.removeFirst(notices.count - Self.heldNewsMax) }
            return
        }
        if player != nil || livePlayer != nil {
            heldNews.append(news)
            if heldNews.count > Self.heldNewsMax { heldNews.removeFirst(heldNews.count - Self.heldNewsMax) }
            return
        }
        tell(news)
    }

    private func tell(_ news: RequestNews) {
        var error = false
        if case .failed = news { error = true }
        let screen = Self.opens(news)
        shell.show(RequestWords.notice(news), action: ToastAction(localized("Open")) { [weak self] in
            self?.shell.open(screen)
        }, error: error)
    }

    /// The news held while a player showed, one after another.
    private func showHeldNews() {
        // A chain from a player closed before stops: only one tells at a time.
        heldNewsTask?.cancel()
        heldNewsTask = nil
        guard !heldNews.isEmpty, player == nil, livePlayer == nil, user != nil else { return }
        let news = heldNews.removeFirst()
        tell(news)
        guard !heldNews.isEmpty else { return }
        let gap = heldNewsGap
        heldNewsTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(gap))
            guard !Task.isCancelled else { return }
            self?.showHeldNews()
        }
    }

    /// The news waiting for the player to close.
    public var newsHeld: [RequestNews] { heldNews }

    /// The sessions playing on this device: a remote here lists the others.
    public var sessionsHere: Set<String> {
        var here = Set([music.sessionId, player?.session?.id, livePlayer?.playback.sessionId].compactMap { $0 })
        here.remove("")
        return here
    }

    /// A command from the profile's remote on another device: the player
    /// of that session acts on it, if it plays here (each one checks).
    private func playerCommand(_ id: String, _ command: PlayerCommand) {
        if music.sessionId == id {
            music.obey(command, for: id)
            // The place may have moved without the state changing: the system's clock follows.
            updateMusicNowPlaying()
        }
        player?.obey(command, for: id)
        livePlayer?.obey(command, for: id)
    }

    /// Something the profile's remote on another device sent this device
    /// to play (`cast`): played as this device's own Play would on its
    /// page, when it is for this device and the app is in front, signed in
    /// as the profile. One for another device, or one that comes while the
    /// app is in the background, does nothing.
    private func heardCast(_ receiverId: String, _ target: CastTarget, from: String?) {
        guard receiverId == self.receiverId, active, user != nil, root == .signedIn else { return }
        Task { await playCast(target, from: from) }
    }

    /// Plays what a remote cast here as this device's own Play does on its
    /// page (docs/APPLE.md, Remote control): a movie or an episode where
    /// Play starts it (at `startMs` when the remote gave one, with the
    /// tracks it picked), a show or a season its next episode, or shuffled
    /// its episodes in a random order, a track its
    /// album from it, an album, an artist or a playlist what it holds, in
    /// order or shuffled, and a channel live (the live player open tunes
    /// it). What plays is replaced, and "Playing from …" says where it came
    /// from: over the player, or as a toast for music.
    func playCast(_ target: CastTarget, from: String?) async {
        let said = Words.playingFrom(from)
        guard let api = await session.api else { return }
        switch target.what {
        case .channel(let id):
            // The live player open tunes it, as its Channels list does: its screen (the Mac's window)
            // stays rather than closing and opening again. Otherwise it opens on the channel.
            if let current = livePlayer, let channel = try? await live.channel(id) {
                guard livePlayer === current else { return }
                current.tune(channel)
                current.showBanner(said)
                return
            }
            openCast(.live(LiveRequest(channelId: id, category: .all)), saying: said)
        case .playlist(let id):
            let playlist = PlaylistModel(app: self, playlistId: id)
            await playlist.load()
            guard playlist.canPlay else { return }
            if playlist.video {
                guard let request = playlist.play(shuffle: target.shuffle) else { return }
                openCast(.video(request), saying: said)
            } else {
                // Music starts playing here at once.
                _ = playlist.play(shuffle: target.shuffle)
                shell.show(said)
            }
        case .item(let id):
            guard let item = try? await api.item(id) else { return }
            switch item.kind {
            case .movie, .episode:
                // With the tracks picked on the remote's page, for this play.
                let request = PlayRequest(itemId: id, startMs: target.startMs, audioIndex: target.audioIndex,
                                          subtitleIndex: target.subtitleIndex)
                openCast(.video(request), saying: said)
            case .show, .season:
                // Shuffled: its episodes in a random order, as its page's Shuffle; a server that
                // can't shuffle plays its next episode.
                if target.shuffle, let request = await ItemModel.shuffle(id, api: api) {
                    return openCast(.video(request), saying: said)
                }
                guard let next = try? await api.onDeck(id) else { return }
                openCast(.video(PlayRequest(itemId: next.id)), saying: said)
            case .track:
                // As choosing it on its album's page: the album from it, else the track alone.
                let album = item.summary.parentId.map { AlbumModel(app: self, itemId: $0, track: id) }
                await album?.load()
                if await album?.play(from: id) != true { await playMusic([item.summary]) }
                shell.show(said)
            case .album:
                let album = AlbumModel(app: self, itemId: id)
                await album.load()
                guard album.canPlay else { return }
                await album.play(shuffle: target.shuffle)
                shell.show(said)
            case .artist:
                let artist = ArtistModel(app: self, itemId: id)
                await artist.load()
                guard artist.canPlay else { return }
                await artist.play(shuffle: target.shuffle)
                shell.show(said)
            default:
                return
            }
        }
    }

    /// Opens the player for a cast, "Playing from …" said over it as it
    /// starts: at once on iPhone, iPad and Apple TV, in a window of its own
    /// on the Mac (`castOpening`). The shell's own sheets close first (the
    /// remote, Now Playing, a playlist's), so the player isn't left waiting
    /// behind one.
    private func openCast(_ opening: CastOpening, saying said: String) {
        pendingCastSaid = (opening, said)
        #if os(macOS)
        castOpening = opening
        #else
        #if os(iOS)
        remote.presented = false
        #endif
        shell.nowPlayingOpen = false
        shell.sheet = nil
        switch opening {
        case .video(let request): Task { await self.play(request) }
        case .live(let request): Task { await self.watchLive(request) }
        }
        #endif
    }

    /// The Mac's window opened what a cast asked for.
    public func castOpened() {
        castOpening = nil
    }

    /// What the playback `opening` starts says, when a cast opened it; the
    /// next playback takes it either way, so it never says it twice.
    private func castSaid(for opening: CastOpening) -> String? {
        let said = pendingCastSaid
        pendingCastSaid = nil
        guard let said, said.opening == opening else { return nil }
        return said.text
    }

    /// Apple TV's pop-up shows `news`: it's off the queue, so newer news can't push it out.
    public func noticeShown(_ news: RequestNews) {
        guard let index = notices.firstIndex(of: news) else { return }
        notices.remove(at: index)
    }

    /// Where a pop-up's Open goes: the title, once ready in a library; else the requests.
    public nonisolated static func opens(_ news: RequestNews) -> Screen {
        if case .ready(_, _, _, let itemId?, _, _, _) = news { return .item(itemId) }
        return .requests
    }

    /// One of this profile's playbacks was stopped from elsewhere: the
    /// player showing it closes, and says why.
    private func sessionStopped(_ id: String, message: String?, byAdmin: Bool) {
        if music.sessionId == id {
            music.stoppedByServer()
            return
        }
        // Live TV says so in its player, which stays open on it.
        livePlayer?.playback.stoppedElsewhere(id, message: message, byAdmin: byAdmin)
        guard let player, player.session?.id == id else { return }
        let text = player.stoppedByServer(message: message, byAdmin: byAdmin)
        shell.show(text)
        Task { await closePlayer(player) }
    }

    // MARK: Offline

    /// `load`'s answer from the server, saved as the snapshot of `key` for
    /// this server and profile. While the server can't be reached, the
    /// snapshot saved last instead (and the app goes offline); with none,
    /// what went wrong.
    public func cached<T: Codable & Sendable>(_ key: String,
                                              _ load: @escaping (PleyAPI) async throws -> T) async throws -> T {
        guard let user, let origin = server?.origin else { throw PleyError.signedOut }
        let profileId = user.id
        if !offline, let api = await session.api {
            do {
                let fresh = try await load(api)
                if let snapshots {
                    Task.detached(priority: .utility) {
                        guard let data = try? PleyJSON.encoder.encode(fresh) else { return }
                        await snapshots.write(origin: origin, profileId: profileId, key: key, data: data)
                    }
                }
                return fresh
            } catch where LateReports.unreachable(error) {
                wentOffline()
                guard let saved = await saved(T.self, key, origin: origin, profileId: profileId) else { throw error }
                return saved
            }
        }
        guard let saved = await saved(T.self, key, origin: origin, profileId: profileId) else {
            if await session.api == nil { throw PleyError.signedOut }
            throw PleyError.offline
        }
        return saved
    }

    private func saved<T: Decodable & Sendable>(_ type: T.Type, _ key: String, origin: String, profileId: Int) async -> T? {
        guard let snapshots, let data = await snapshots.read(origin: origin, profileId: profileId, key: key) else {
            return nil
        }
        return try? PleyJSON.decoder.decode(T.self, from: data)
    }

    /// The server couldn't be reached: the banner shows, and the app tries
    /// again after 2, 5, 15 and 30 s, then every minute, and whenever the
    /// network changes.
    public func wentOffline() {
        guard user != nil else { return }
        if !offline { offline = true }
        guard reconnectTask == nil else { return }
        let monitor = NWPathMonitor()
        // The handler runs on the monitor's queue: the change is noted on the main actor.
        monitor.pathUpdateHandler = { @Sendable [weak self] path in
            guard path.status == .satisfied else { return }
            Task { @MainActor in self?.pathChanged = true }
        }
        monitor.start(queue: DispatchQueue(label: "pley.reconnect"))
        paths = monitor
        pathChanged = false
        reconnectTask = Task { [weak self] in
            var tries = 0
            while !Task.isCancelled {
                let delay = tries < Self.reconnectDelays.count ? Self.reconnectDelays[tries] : Self.reconnectEvery
                tries += 1
                // Counted in seconds, so a change of network tries again within one.
                for _ in 0..<Int(delay) {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self else { return }
                    if self.pathChanged { break }
                }
                guard !Task.isCancelled, let self else { return }
                self.pathChanged = false
                if await self.reconnect() { return }
            }
        }
    }

    /// Tries the server now (the app coming back to the front, or the
    /// retries while offline); `true` when it answered and the app is online
    /// again.
    @discardableResult
    public func reconnect() async -> Bool {
        guard offline, user != nil else { return !offline }
        let session = session
        let outcome = await withTaskGroup(of: (any Error)??.self) { group in
            group.addTask {
                do {
                    try await session.reconnected()
                    return .some(nil)
                } catch {
                    return .some(error)
                }
            }
            group.addTask {
                try? await Task.sleep(for: Self.reconnectWait)
                return nil
            }
            let first = await group.next() ?? nil
            group.cancelAll()
            return first
        }
        guard case .some(.none) = outcome, offline, let user else { return false }
        stopReconnecting()
        offline = false
        serverMetadata = await session.metadata
        if let api = await session.api, let fresh = try? await api.me() { self.user = fresh }
        let info = await session.serverInfo
        serverLanguage = (info != nil, info?.language)
        if info?.language != nil { languageRouteMissing = false }
        followLanguage()
        if let server { followServerFormats(info, origin: server.origin) }
        if let server, let name = info?.name {
            self.server = ServerEntry(origin: server.origin, name: BonjourTXT.cleanName(name).isEmpty ? server.name
                                        : BonjourTXT.cleanName(name), id: server.id, saved: server.saved,
                                      found: server.found)
        }
        signedInNow(self.user ?? user)
        downloads.resume()
        homeVersion += 1
        // The remote's list may have gone on showing sessions that ended meanwhile.
        sessionsVersion += 1
        note(ServerChange(home: true, libraries: true, watchlist: true, everything: true))
        return true
    }

    /// No longer taken for out of reach: the server or the sign-in changed,
    /// and the next screen asks the server again.
    private func goOnline() {
        stopReconnecting()
        offline = false
    }

    private func stopReconnecting() {
        reconnectTask?.cancel()
        reconnectTask = nil
        paths?.cancel()
        paths = nil
    }

    /// The downloads follow who is signed in.
    private func scopeDownloads() async {
        guard downloads.available else { return }
        guard let user, let api = await session.api, let origin = await session.origin else {
            return downloads.signedIn(nil)
        }
        let tokens = await session.tokens
        let caps = caps
        downloads.signedIn(DownloadScope(origin: origin, profileId: user.id, api: api, tokens: tokens,
                                         caps: { await caps.warmUp().report }))
    }

    // MARK: Appearance

    /// The palette for where the app is: the profile's pick inside it, else
    /// Midnight; kept as the one shown last, for the next start.
    private func followAppearance() {
        let shown: Palette
        switch root {
        case .starting:
            return
        case .signedIn:
            guard let user, let origin = server?.origin else { return }
            shown = settings.palette(origin: origin, profileId: user.id)
        case .servers, .profiles:
            shown = .default
        }
        if shown != palette { palette = shown }
        settings.lastPalette = shown
    }

    /// The profile picks `palette` on this device (Appearance): it shows at
    /// once, everywhere, and is kept for the profile on this server.
    public func pick(_ palette: Palette) {
        guard root == .signedIn, let user, let origin = server?.origin else { return }
        settings.setPalette(palette, origin: origin, profileId: user.id)
        self.palette = palette
        settings.lastPalette = palette
    }

    // MARK: Language

    /// The language the app should show now (docs/APPLE.md, "Languages"),
    /// shown at once: signed in, the account's own, else this device's (the
    /// one picked with the globe, else the first of the device's that Pley
    /// has), else the server's, else English; without an account, this
    /// device's, else English. While the app is starting, or signed in on a
    /// device in a language Pley doesn't have before the server has said
    /// its own, the language shown stays.
    private func followLanguage() {
        let here = pickedLanguage ?? Language.ofDevice(deviceLanguages())
        let wanted: Language?
        if let user {
            wanted = Language.of(user.language) ?? here
                ?? (serverLanguage.known ? Language.of(serverLanguage.code) ?? .english : nil)
        } else if root == .starting {
            wanted = nil
        } else {
            wanted = here ?? .english
        }
        if let wanted { showLanguage(wanted) }
    }

    private func showLanguage(_ language: Language) {
        let locale = Language.locale(of: language, device: deviceLanguages())
        settings.lastLanguage = language
        guard language != self.language || locale != self.locale else { return }
        applyLanguage(language, locale)
        self.language = language
        self.locale = locale
        // The server writes Home's and the libraries' row titles in the language asked for.
        if user != nil { homeVersion += 1 }
    }

    /// Settings' Date format and Time format, kept on this device and shown at once.
    public func setDateTimeFormats(_ formats: DateTimeFormats) {
        settings.dateTimeFormats = formats
        guard formats != dateTimeFormats else { return }
        applyFormats(formats, serverFormats)
        dateTimeFormats = formats
    }

    /// The default formats of the server at `origin`, shown at once: the
    /// ones it just said (`info`), kept for the next start; before it
    /// answers, the ones it said last.
    private func followServerFormats(_ info: ServerInfo?, origin: String) {
        if let info { settings.setServerDateTimeFormats(info.formats, origin: origin) }
        showServerFormats(info?.formats ?? settings.serverDateTimeFormats(origin: origin))
    }

    private func showServerFormats(_ formats: DateTimeFormats) {
        guard formats != serverFormats else { return }
        applyFormats(dateTimeFormats, formats)
        serverFormats = formats
    }

    /// What the account's Automatic stands for here: this device's language
    /// (the globe's, else the device's own), else the server's, else English.
    public var automaticLanguage: Language {
        pickedLanguage ?? Language.ofDevice(deviceLanguages()) ?? Language.of(serverLanguage.code) ?? .english
    }

    /// The first of the device's languages that Pley has: what the globe's Automatic stands for.
    public var deviceLanguage: Language? { Language.ofDevice(deviceLanguages()) }

    /// The Language row's and the globe's choices: Automatic (`nil`),
    /// standing for `automatic`, then each language named in itself.
    public static func languageChoices(automatic: Language) -> [SettingChoice<Language?>] {
        [SettingChoice<Language?>(nil, Language.label(nil, automatic: automatic))]
            + Language.allCases.map { SettingChoice<Language?>($0, $0.autonym) }
    }

    /// Whether the server keeps an account's language. Every Pley with
    /// languages names its own in `GET /api/server` and answers
    /// `PUT /api/me/language`; on one from before them, the Language row
    /// is this device's, as the globe is before signing in.
    public var keepsAccountLanguage: Bool {
        !(serverLanguage.known && serverLanguage.code == nil) && !languageRouteMissing
    }

    /// The Language row's choice: the account's, or this device's where the server keeps none.
    public var languageRowChoice: Language? {
        keepsAccountLanguage ? Language.of(user?.language) : pickedLanguage
    }

    /// What the Language row's Automatic stands for: the account's
    /// Automatic, or, where the server keeps none, the device's own.
    public var languageRowAutomatic: Language {
        keepsAccountLanguage ? automaticLanguage : deviceLanguage ?? Language.of(serverLanguage.code) ?? .english
    }

    /// From the Language row: the account's language (`chooseLanguage`, a
    /// refusal said in a toast), or this device's where the server keeps
    /// none, as a `404` or `405` shows on a Pley from before languages.
    public func setAccountLanguage(_ language: Language?) async {
        guard keepsAccountLanguage else { return pickLanguage(language) }
        do {
            try await chooseLanguage(language)
        } catch PleyError.api(404, _, _), PleyError.api(405, _, _), PleyError.unreadable(404),
                PleyError.unreadable(405) {
            languageRouteMissing = true
            pickLanguage(language)
        } catch {
            shell.show(Toast(describe(error), style: .error))
        }
    }

    /// Picks this device's language (`nil`: Automatic, the device's own):
    /// the globe of the screens before signing in. It shows at once, and an
    /// account's Automatic means it.
    public func pickLanguage(_ language: Language?) {
        settings.pickedLanguage = language
        pickedLanguage = language
        followLanguage()
    }

    /// Makes `language` the account's (`PUT /api/me/language`; `nil`:
    /// Automatic), shown at once and put back if the server refuses.
    public func chooseLanguage(_ language: Language?) async throws {
        guard let before = user, let api = await session.api else { throw PleyError.signedOut }
        var chosen = before
        chosen.language = language?.serverCode
        user = chosen
        do {
            let fresh = try await api.setLanguage(language?.serverCode)
            guard user?.id == fresh.id else { return }
            user = fresh
            if let origin = server?.origin, let snapshots, let data = try? PleyJSON.encoder.encode(fresh) {
                await snapshots.write(origin: origin, profileId: fresh.id, key: SnapshotKeys.me, data: data)
            }
        } catch {
            if user?.id == before.id { user = before }
            throw error
        }
    }

    // MARK: Top Shelf

    /// Whose Top Shelf row the app writes: the server and profile signed in.
    public var shelfOwner: String? {
        guard let user, let origin = server?.origin else { return nil }
        return ShelfSnapshot.owner(origin: origin, profileId: user.id)
    }

    /// Home's rows were read for `owner`: Continue Watching goes to the
    /// Top Shelf, unless the server or profile changed meanwhile.
    func homeRead(_ hubs: [Hub], owner: String) {
        guard let shelf, owner == shelfOwner, root == .signedIn else { return }
        shelf.show(hubs, owner: owner)
    }

    /// A Top Shelf link opened the app (`app.pley.apple:/shelf/…`). Only a
    /// link signed with the shelf's key, for the server and profile open,
    /// acts: `open` shows the title's page over Home, `play` plays it. At
    /// start and while "Who's watching?" shows, it waits, and acts once the
    /// same profile is chosen; another profile, or the servers, drop it.
    public func openShelfLink(_ url: URL) {
        guard let key = shelf?.linkKey, let link = ShelfLink.verified(url, key: key) else { return }
        shelfLink = link
        settleShelfLink()
    }

    private func settleShelfLink() {
        guard let link = shelfLink else { return }
        switch root {
        case .starting, .profiles:
            return
        case .servers:
            shelfLink = nil
        case .signedIn:
            shelfLink = nil
            guard link.owner == shelfOwner else { return }
            Task { await act(link) }
        }
    }

    private func act(_ link: ShelfLink) async {
        switch link.action {
        case .open:
            closeLivePlayer()
            await closePlayer()
            shell.select(.home)
            shell.popToRoot()
            shell.open(.item(link.itemId))
        case .play:
            await play(PlayRequest(itemId: link.itemId))
        }
    }

    // MARK: Inside

    /// The start on a server signed in to: on Apple TV, "Who's watching?"
    /// when the household had several profiles and no "Always start as" is
    /// set, or a switch to that profile; Home everywhere else.
    private func startAs(_ user: User) async {
        let origin = server?.origin ?? ""
        let gate = StartGate.decide(tv: tv, household: settings.household(origin: origin).map(\.id),
                                    alwaysStartAs: settings.alwaysStartAs(origin: origin), current: user.id)
        switch gate {
        case .home:
            show(user, chooseProfile: false)
        case .profiles:
            show(user, chooseProfile: true, atStart: true)
        case .switchTo(let id):
            if let switched = await switchAtStart(to: id) {
                show(switched, chooseProfile: false)
            } else {
                // One with a PIN, or one gone: the person chooses.
                show(user, chooseProfile: true, atStart: true)
            }
        }
    }

    /// Moves the sign-in to profile `id` when it needs nothing (no PIN):
    /// the profile it is then, or `nil` when it couldn't.
    private func switchAtStart(to id: Int) async -> User? {
        guard let switcher = await session.profiles, let profiles = try? await switcher.profiles() else { return nil }
        noteHousehold(profiles)
        guard let profile = profiles.first(where: { $0.id == id }), profile.needs == .none else { return nil }
        do {
            try await switcher.switchTo(id, pin: nil)
            guard let api = await session.api else { return nil }
            return try await api.me()
        } catch {
            return nil
        }
    }

    private func show(_ user: User, chooseProfile: Bool, atStart: Bool = false) {
        self.user = user
        homeVersion += 1
        signingIn = []
        profilesFromShell = false
        profilesAtStart = chooseProfile && atStart
        root = chooseProfile ? .profiles : .signedIn
        signedInNow(user)
    }

    /// Signed in: the device's caps are read ahead of the first Play, and
    /// reports that couldn't reach this server and profile before go now.
    private func signedInNow(_ user: User) {
        Task { await caps.warmUp() }
        if let origin = server?.origin {
            // Another server's or profile's row leaves the Top Shelf.
            shelf?.owner(is: ShelfSnapshot.owner(origin: origin, profileId: user.id))
            settings.setLastProfile(user.id, origin: origin)
            if let snapshots {
                Task {
                    await snapshots.activate(origin: origin, profileId: user.id)
                    if let data = try? PleyJSON.encoder.encode(user) {
                        await snapshots.write(origin: origin, profileId: user.id, key: SnapshotKeys.me, data: data)
                    }
                }
            }
        }
        Task { await scopeDownloads() }
        if let origin = server?.origin { requests.start(origin: origin, profileId: user.id) }
        startEvents()
        loadLibraries()
        loadLiveTv()
        Task { await actions.loadWatchlist() }
        Task { [weak self] in
            guard let self, let api = await self.session.api, let origin = await self.session.origin else { return }
            await self.lateReports(origin: origin, profileId: user.id).send(using: api)
        }
    }

    /// Apple TV's library tabs, read whatever tab shows: the tab shown
    /// last may be a library's, or one (Search, Playlists) that reads none.
    /// iPad's and the Mac's sidebar reads them itself.
    private func loadLibraries() {
        guard tv, user != nil else { return }
        Task { [weak self] in
            guard let self, let libraries = try? await self.cached(SnapshotKeys.libraries, { try await $0.libraries() }),
                  self.user != nil else { return }
            self.shell.setLibraries(libraries)
        }
    }

    /// Whether Live TV shows, read at sign-in, at a profile change, when
    /// the lineup or the recordings change and when the stream connects again.
    private func loadLiveTv() {
        guard user != nil else { return }
        Task { [weak self] in
            guard let self else { return }
            let summary = try? await self.live.summary()
            guard self.user != nil else { return }
            // Unknown when it couldn't be read: the entry waits rather than going.
            if let summary { self.shell.setLiveTv(summary) }
        }
    }

    /// Notes the server just opened, by the name it gave.
    private func opened(_ origin: String, id: String?, name: String, saved: Bool = true, found: Bool = false) async {
        let home = await session.origin ?? origin
        if server?.origin != home {
            // Another server's pictures can share these paths.
            await images.empty()
        }
        let info = await session.serverInfo
        serverMetadata = await session.metadata
        serverLanguage = (info != nil, info?.language)
        if info?.language != nil { languageRouteMissing = false }
        followLanguage()
        followServerFormats(info, origin: home)
        let given = info?.name
        let shown = given.map { BonjourTXT.cleanName($0) }.flatMap { $0.isEmpty ? nil : $0 } ?? name
        server = ServerEntry(origin: home, name: shown, id: id, saved: saved, found: found)
    }

    private func listen() {
        guard listener == nil else { return }
        let events = session.events
        listener = Task { [weak self] in
            for await event in events {
                self?.heard(event)
            }
        }
    }

    /// A sign-in ended without the person asking: its sign-in shows, with why.
    private func heard(_ event: SessionEvent) {
        guard case .signedOut(let origin, let message) = event, let server, server.origin == origin else { return }
        Task { await closePlayer() }
        closeLivePlayer()
        music.stop()
        stopEvents()
        goOnline()
        downloads.signedIn(nil)
        shelf?.clear()
        user = nil
        notice = message
        requests.reset()
        heldNews = []
        notices = []
        shell.reset()
        actions.reset()
        root = .servers
        signingIn = [server]
    }
}

/// `error` in words for people.
public func describe(_ error: any Error) -> String {
    if let error = error as? any LocalizedError, let text = error.errorDescription, !text.isEmpty { return text }
    return localized("something went wrong: try again")
}

/// `text` as a sentence: a capital first, a full stop last. The app's own
/// texts come in lower case without one, as the Android app's do. The
/// capital is the language shown's: Turkish writes "i" as "İ". Chinese and
/// Japanese end with "。" (`Language.fullStop`).
public func asSentence(_ text: String, locale: Locale = ShownLanguage.locale) -> String {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let first = trimmed.first else { return trimmed }
    return Language.fullStop(String(first).uppercased(with: locale) + trimmed.dropFirst())
}

/// Where the app opens on a server it is signed in to (Android TV's start
/// gate): Apple TV asks "Who's watching?" when the household, as last seen,
/// has several profiles and Settings' "Always start as" isn't set, and
/// starts as that profile when it is. iPhone, iPad and Mac open Home as the
/// profile used last, as Android's phone app does.
public enum StartGate {
    public enum Outcome: Hashable, Sendable {
        case home
        case profiles
        /// Starts as this profile, switching to it first.
        case switchTo(Int)
    }

    public static func decide(tv: Bool, household: [Int], alwaysStartAs: Int?, current: Int) -> Outcome {
        guard tv, household.count > 1 else { return .home }
        guard let always = alwaysStartAs, household.contains(always) else { return .profiles }
        return always == current ? .home : .switchTo(always)
    }
}

/// What a cast from another device opens on the Mac, in a window of its
/// own: a player, or Live TV's.
public enum CastOpening: Hashable, Sendable {
    case video(PlayRequest)
    case live(LiveRequest)
}
