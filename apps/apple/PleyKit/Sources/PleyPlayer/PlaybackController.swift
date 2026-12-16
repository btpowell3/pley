import AVFoundation
import Combine
import Foundation
import PleyCaps
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
import PleySubtitles

/// What a playback needs from the app: the server's API, what the device
/// plays, this install's client id, the report queue and the late
/// reports (both the app's, outliving any player), the quality picked and
/// Automatic's ceiling as remembered, the subtitle offsets, a clock and the engine.
@MainActor
public struct PlaybackEnvironment {
    public var api: PleyAPI
    public var caps: DeviceCaps
    public var clientId: String
    public var reporter: SessionReporter
    public var late: LateReports?
    /// The quality picked in the menu, per kind of network.
    public var quality: any QualityMemory
    /// Automatic's ceiling for this server, for when the server can't say.
    public var ceiling: any CeilingMemory
    public var clock: any PlayerClock
    public var engines: @MainActor () -> any PlayerEngine
    /// Asks for a new stream ahead of the player, while the one before plays on.
    public var warmer: any StreamWarmer
    public var networkTiming: NetworkStart.Timing
    /// The subtitle sync's offsets, per file and profile.
    public var subtitleOffsets: any SubtitleOffsets
    /// The profile watching, for the offsets' keys.
    public var profileId: Int?
    /// Where picture subtitles are downloaded while they show (the app's Caches, `picture-subtitles`).
    public var pictureFolder: URL
    /// Whether the next episode plays by itself after the Up Next
    /// countdown; `false`: the card shows with no countdown.
    public var autoplayNext: Bool
    /// Whether a change of what the screen shows (`caps`' HDR, as the Mac's
    /// window moves to another screen) restarts an HDR video's session for it.
    public var followsScreen: Bool
    /// The downloads of this server and profile (iPhone, iPad and Mac): a
    /// title downloaded plays from this device; `nil` on Apple TV.
    public var local: (any LocalMedia)?
    /// The subtitle style, which the player's Subtitle style menu changes.
    public var subtitleStyle: any SubtitleStyleMemory
    /// What the profile's remotes call this device (`DeviceName`); `nil`:
    /// the server names it from the User-Agent.
    public var deviceName: String?

    public init(api: PleyAPI, caps: DeviceCaps, clientId: String, reporter: SessionReporter, late: LateReports?,
                quality: any QualityMemory = MemoryQuality(), ceiling: any CeilingMemory = MemoryCeiling(),
                clock: any PlayerClock = SystemPlayerClock(),
                engines: @escaping @MainActor () -> any PlayerEngine = { AVPlayerEngine() },
                warmer: (any StreamWarmer)? = nil, networkTiming: NetworkStart.Timing = NetworkStart.Timing(),
                subtitleOffsets: any SubtitleOffsets = MemorySubtitleOffsets(), profileId: Int? = nil,
                pictureFolder: URL? = nil, autoplayNext: Bool = true, followsScreen: Bool = Self.screensChange,
                local: (any LocalMedia)? = nil, subtitleStyle: any SubtitleStyleMemory = MemorySubtitleStyle(),
                deviceName: String? = nil) {
        self.api = api
        self.deviceName = deviceName
        self.local = local
        self.subtitleStyle = subtitleStyle
        self.autoplayNext = autoplayNext
        self.followsScreen = followsScreen
        self.caps = caps
        self.clientId = clientId
        self.reporter = reporter
        self.late = late
        self.quality = quality
        self.ceiling = ceiling
        self.clock = clock
        self.engines = engines
        self.warmer = warmer ?? APIStreamWarmer(client: api.client)
        self.networkTiming = networkTiming
        self.subtitleOffsets = subtitleOffsets
        self.profileId = profileId
        // The app's own folder in Caches: on a Mac without a sandbox, Caches is the user's.
        self.pictureFolder = pictureFolder ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(Bundle.main.bundleIdentifier ?? "pley", isDirectory: true)
            .appendingPathComponent("picture-subtitles", isDirectory: true)
    }

    /// The Mac's player window moves between screens; the other devices' screen stays.
    public nonisolated static var screensChange: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }
}

/// The playback of one item, a port of the Android app's
/// `SessionPlaybackController` (docs/APPLE.md, "Playing"):
///
/// - **Start.** The item's details and the device's caps, then
///   `POST /api/playback` (`PlaybackPlan`) with keyed URLs, and the engine
///   opens the keyed address the answer names.
/// - **Reports.** `ProgressSchedule`'s cadence, through the app's
///   `SessionReporter`; `stopped` then `DELETE` at the end, and before any
///   new session. A `410` answer means the session was stopped from
///   elsewhere: the player stops and says so. A `404` means it expired: the
///   next play or seek starts a new session where it was.
/// - **Recovery.** `Recovery`'s ladder for engine errors, 12 s stalls, a
///   remux without picture, and dropped frames (`StruggleMeter`).
/// - **The server out of reach.** AVPlayer plays what it has; a new
///   session the server doesn't answer (no answer, or a gateway's `502` or
///   `504`) is asked for again, 0.5 s to 2 s apart, for 90 s from when the
///   server was lost, as Android's player does, before the player says so.
/// - **Quality.** The quality picked plays as it is; Automatic
///   (docs/QUALITY.md) plays the original and lets `AutoQuality` step down
///   and back up, starting from what the server knows of the network
///   (`NetworkStart`). The pick is remembered per kind of network.
/// - **Switches.** A quality picked, or Automatic's step, starts the next
///   session beside the one playing (`keep_previous`): its stream is asked
///   for ahead (`StreamWarmer`, 20 s at most) while the one before plays
///   on, then the player moves over where it got to and the one before is
///   deleted.
/// - **Resume, skips, chapters.** It starts where the profile left off
///   (exactly), offers Skip Intro and Skip Credits while the playhead is in
///   one (`Markers`; nothing skips by itself), and jumps to chapters.
/// - **Up Next.** An episode looks up the next one at 90 %; entering
///   credits that run to the end of the file (once per segment,
///   `CreditsGate`) or its end brings up a card that counts 10 s down, then
///   plays it on the same player: this session ends (`stopped`, then
///   `DELETE`), the next starts where it resumes.
/// - **Audio.** The server says which track plays; another one picked is
///   saved for the movie or show (`PUT …/streams`) and switched by AVPlayer
///   in a file played as it is, else played by a new session beside this
///   one (`audio_index`, `keep_previous`).
/// - **Subtitles.** The track the server names for the item
///   (`selected_subtitle`) shows; another one picked is saved likewise.
///   This player draws them all (`state.cues`): text from the server's
///   WebVTT, pictures (PGS, VobSub, DVB) from its `.mks` of the track, both
///   asked for again every 10 s while the server says it has more
///   (`X-Pley-Complete: 0`). A server that can't make the `.mks` (`404`,
///   `503`) has them burned into a stream instead. The sync moves them in
///   time, remembered per file and profile.
/// - **Background.** iPhone, iPad and Apple TV pause and report when the
///   app goes to the background (unless Picture in Picture plays on); back
///   after more than 60 s, the session is checked and started again,
///   paused, if the server forgot it.
/// - **Speed** (0.5× to 2×, the pitch kept) holds for this title, its new
///   sessions included; the next one plays at 1×.
/// - **Subtitles found online** (Find Subtitles…, `addedSubtitle`) join
///   the file's tracks and show as one picked.
/// - **Downloads.** A title downloaded plays from this device (`local`),
///   with no session: the details are the server's when it answers within
///   3 s, else those saved with the download; it says Downloaded; its
///   reports go without a session, kept to send later while the server is
///   out of reach; its subtitles are the text tracks saved beside it; and
///   Up Next is the next episode downloaded.
/// - **The screen.** On the Mac, an HDR video whose window moves to a
///   screen that shows HDR differently (the caps' `hdr_types`) starts a new
///   session for it where it is, beside the one playing.
///
/// One session plays at a time; a switch has a second one ready for a moment.
@MainActor
public final class PlaybackController: ObservableObject {
    public static let tickMs: Int64 = 500
    /// How long playback may stand still, meant to play, before it counts as stalled.
    public static let stallMs: Int64 = 12_000
    /// How long a remux's time may run without a picture.
    public static let noPictureMs = 5_000
    /// How long a player away in the background may be before its session is checked.
    public static let backgroundCheckMs: Int64 = 60_000
    /// How long closing and moving to a new session wait for the reports before them.
    public static let flushMs: Int64 = 2_000
    static let starvingMs = 1_000
    static let seekEndMarginMs = 250
    /// How often dropped frames are sampled while it plays.
    static let struggleSampleMs: Int64 = 2_000
    /// The longest a switch's next stream gets ready before the player moves over all the same.
    public static let prepareMaxMs: Int64 = 20_000
    /// The next stream is asked for this far past where the switch began: where the player will be.
    static let prepareLeadMs = 4_000
    /// The answer of a server with no transcode free for a second session.
    static let noTranscodeFree = 503
    /// The largest chapter picture read.
    static let chapterPictureMaxBytes = 10 * 1024 * 1024
    /// How often the subtitles are looked at, at most and at least while
    /// they play (the time to their next change, within these), and while paused.
    static let cueMinMs = 20
    static let cueMaxMs = 250
    static let cueIdleMs = 500
    /// How often a track the server is still reading is asked for again.
    static let subtitleRefreshMs: Int64 = 10_000
    /// How long a download waits for the server's details before playing with those saved with it.
    static let savedDetailMs: Int64 = 3_000
    /// How long a playback that lost its server keeps asking for a new
    /// session (Android's `OUT_OF_REACH_MS`): as long as the server waits
    /// for a player it doesn't hear from.
    public static let outOfReachMs: Int64 = 90_000
    /// The waits between those tries: 0.5 s, twice as long each time, 2 s
    /// at most, so it plays on soon after the server is back.
    static let reconnectFirstMs: Int64 = 500
    static let reconnectMaxMs: Int64 = 2_000

    @Published public private(set) var state = PlayerState()
    /// Whether the next episode plays by itself after the Up Next countdown (Settings).
    public var autoplaysNext: Bool { env.autoplayNext }

    /// The engine's player, for the views; `nil` until started.
    public var player: AVPlayer? { (engine as? AVPlayerEngine)?.player }
    /// The session playing; `nil` between sessions.
    public private(set) var session: ServerPlaybackSession?
    /// The item and the file playing, once known.
    public private(set) var item: ItemDetail?
    public private(set) var file: MediaFile?
    /// The download playing instead of the server's stream; `nil` when it streams.
    public private(set) var localFile: LocalFile?

    private var request: PlayRequest
    private let env: PlaybackEnvironment
    private var engine: (any PlayerEngine)?
    private var caps: ClientCaps?
    private var recovery = Recovery()
    private var schedule = ProgressSchedule()
    private var struggle = StruggleMeter()
    private var lastStruggleSample: Int64 = 0
    private let network: NetworkStart
    private let auto: AutoQuality
    /// The quality chosen: the menu's or the remembered one, Automatic included.
    private var picked = Qualities.automatic
    /// The quality playing: the original or a transcode (Automatic's step, or the one picked).
    private var quality = Qualities.original
    /// The server converts no video, as its last play answer had it: only
    /// the original is offered, and plays.
    private var originalOnly = false
    /// "Quality lowered to …" is said once the next session loads.
    private var autoNoticePending = false
    /// A switch's next session is getting ready: this one's stalls and drops no longer count.
    private var preparing: NSObject?
    /// The player's size on screen, in pixels: Automatic plays no stream size bigger.
    private var viewPixels: (width: Int, height: Int) = (0, 0)

    private var startTask: Task<Void, Never>?
    private var sessionTask: Task<Void, Never>?
    private var tickTask: Task<Void, Never>?
    private var eventTask: Task<Void, Never>?

    private var wantPlay = true
    private var mediaShown = false
    private var ended = false
    private var closed = false
    private var stopped = false
    /// The server answered `404` to a report: the next play or seek starts a new session.
    private var expired = false
    private var lastPositionMs = 0
    private var lastAdvanceAt: Int64 = 0
    private var lastAdvancePos = -1
    private var noPictureFrom: Int?
    private var pictureSeen = false
    private var backgroundedAt: Int64?
    /// Counts restarts, so only the latest clears `sessionTask`.
    private var restarts = 0
    /// A session loaded: the server was there, so losing it is ridden out.
    private var everLoaded = false
    /// Since when the server hasn't answered a new session; `nil` while it answers.
    private var outOfReachSince: Int64?
    private var reconnectTries = 0
    /// The next new session asked for while the server is out of reach, on
    /// the clock (`tick` asks for it), and where it starts.
    private var reconnectAt: Int64?
    private var reconnectFromMs = 0
    /// A new session waits for its time while the server is out of reach.
    var reconnectPending: Bool { reconnectAt != nil }
    /// The speed, 1 normal, for this title.
    private var speed: Double = 1
    /// Follows what the device plays, for a screen that changes (`followsScreen`).
    private var capsWatch: AnyCancellable?

    /// The intro and credits of the file playing.
    private var markers: [Marker] = []
    private var credits = CreditsGate()
    /// Skip's first 8 seconds in a segment, when it shows by itself.
    private var skipWindow = SkipWindow()
    /// What plays next, once looked up; the look-up under way.
    private var next: ItemSummary?
    private var nextLookup: Task<Void, Never>?
    private var nextAsked = false
    /// The show's episodes in its order, when the server lists them
    /// (`GET /api/items/{id}/episodes`): what Previous plays outside a queue.
    private var showOrder: [Int]?
    /// The show or season whose shuffle was turned off: turned on again, the
    /// same is shuffled (a season's stays the season's).
    private var unshuffled: Int?
    private var episodesTask: Task<Void, Never>?
    /// The Up Next countdown's time left, counted on the clock while it is meant to play.
    private var countdownLeftMs: Int?
    private var lastCountdownAt: Int64 = 0
    /// The audio track picked here, sent with each new session; `nil`: the server's choice.
    private var pickedAudio: MediaStream?
    /// The audio track that plays.
    private var playingAudio: Int?
    /// The subtitles chosen; `nil`: off.
    private var subtitle: MediaStream?
    /// The server can't make the `.mks` of picture subtitles: they are burned in instead.
    private var picturesUnavailable = false
    /// The subtitles' offset for this file, ms.
    private var subtitleOffset = 0
    /// What is read for the subtitles shown ("text /api/files/7/subtitles/2.vtt"), and the reading.
    private var feedKey: String?
    private var feed: Task<Void, Never>?
    /// The track drawn, and the loop that draws it.
    private var cueTrack: (any CueTrack)?
    private var cueTask: Task<Void, Never>?
    /// Picture subtitles' decoder, off the main actor, and the decodes under way by sample.
    private var renderer: PictureRenderer?
    private var decodes: [Int: Task<Void, Never>] = [:]
    /// The picture subtitles downloaded by this playback, deleted at its end.
    private var pictureFiles: Set<URL> = []
    private let pictureToken = UUID().uuidString
    /// This playback made the pictures' folder: at its end, an empty one goes too.
    private var madePictureFolder = false

    public init(request: PlayRequest, environment: PlaybackEnvironment) {
        self.request = request
        env = environment
        let network = NetworkStart(api: environment.api, clientId: environment.clientId,
                                   reporter: environment.reporter, clock: environment.clock,
                                   timing: environment.networkTiming)
        self.network = network
        auto = AutoQuality(memory: environment.ceiling, onCeiling: { network.report($0) })
        state.subtitleStyle = environment.subtitleStyle.subtitles
    }

    /// How many speed tests this playback ran (for the end-to-end check).
    public var speedTests: Int { network.speedTests }

    // MARK: Commands

    /// Starts preparing; called once, when someone presses play.
    public func start() {
        guard startTask == nil, !closed else { return }
        let engine = env.engines()
        self.engine = engine
        let events = engine.events
        eventTask = Task { [weak self] in
            for await event in events { self?.heard(event) }
        }
        startTask = Task { [weak self] in await self?.prepareFirst() }
        if env.followsScreen {
            capsWatch = env.caps.$snapshot.dropFirst().compactMap { $0 }.sink { [weak self] snapshot in
                // `@Published` tells on the main actor, before it sets the value: given here.
                Task { @MainActor in self?.capsChanged(snapshot.report) }
            }
        }
        let clock = env.clock
        tickTask = Task { [weak self] in
            while !Task.isCancelled {
                do { try await clock.sleep(ms: Self.tickMs) } catch { return }
                self?.tick()
            }
        }
    }

    public func play() {
        guard !closed, !stopped else { return }
        wantPlay = true
        if let due = schedule.wantsToPlay(true, at: env.clock.now()) { report(due) }
        if ended || expired || session == nil && item != nil && sessionTask == nil {
            restart(at: ended ? 0 : lastPositionMs)
            return
        }
        engine?.play()
        lastAdvanceAt = env.clock.now()
    }

    public func pause() {
        guard !closed else { return }
        wantPlay = false
        struggle.reset()
        engine?.pause()
        if let due = schedule.wantsToPlay(false, at: env.clock.now()) { report(due) }
        if mediaShown && !ended { setPhase(.paused) }
    }

    public func seek(toMs positionMs: Int) {
        guard !closed, !stopped else { return }
        let duration = state.durationMs
        let target = duration > 0
            ? min(max(positionMs, 0), max(duration - Self.seekEndMarginMs, 0))
            : max(positionMs, 0)
        lastPositionMs = target
        state.positionMs = target
        leftCredits(at: target)
        if ended || expired || session == nil {
            restart(at: target)
            return
        }
        engine?.seek(toMs: target)
        updateCues()
        schedule.sought(at: env.clock.now())
        recovery.onJump()
        struggle.reset()
        auto.jumped()
        noPictureFrom = nil
        lastAdvanceAt = env.clock.now()
    }

    public func seek(byMs delta: Int) {
        seek(toMs: livePosition() + delta)
    }

    /// Skips the intro or the credits the playhead is in (`state.skipLabel`):
    /// just before an intro ends, to the end of the credits.
    public func skip() {
        guard !closed, !stopped, let marker = Markers.active(markers, positionMs: livePosition()) else { return }
        let target = Markers.skipTarget(marker)
        seek(toMs: state.durationMs > 0 ? min(target, state.durationMs) : target)
    }

    /// Plays what comes next now: the one on the card, else the one looked
    /// up; says so when there is none.
    public func playNext() {
        guard !closed, !stopped else { return }
        if let next { return switchTo(next) }
        let episode = item?.kind == .episode && request.queue == nil
        lookUpNext { [weak self] found in
            guard let self else { return }
            if let found {
                self.switchTo(found)
            } else {
                self.state.notice = episode ? PlayerTexts.lastEpisode : PlayerTexts.nothingNext
            }
        }
    }

    // MARK: Episodes and queues

    /// How many of a queue's entries the list shows, from a few before the one playing.
    static let listLength = 100
    static let listBefore = 10

    /// Plays what came before now: the queue's entry before this one, else
    /// the show's episode before this one (in its order, Specials aside);
    /// says so when there is none, unless `quietly` (a remote's command).
    public func playPrevious(quietly: Bool = false) {
        guard !closed, !stopped else { return }
        if let queue = request.queue {
            guard let id = queue.previousId, let moved = queue.moved(to: queue.position - 1) else {
                if !quietly { state.notice = PlayerTexts.firstInQueue }
                return
            }
            return play(id, through: moved)
        }
        guard let item, let order = showOrder, let at = order.firstIndex(of: item.id), at > 0 else {
            if !quietly, item?.kind == .episode { state.notice = PlayerTexts.firstEpisode }
            return
        }
        play(order[at - 1], through: nil)
    }

    /// Plays the list's `entry`, where it was left: through the queue at
    /// its place, or a season's episode by itself.
    public func play(_ entry: EpisodeEntry) {
        guard !closed, !stopped, !entry.current else { return }
        play(entry.itemId, through: entry.queueIndex.flatMap { request.queue?.moved(to: $0) })
    }

    /// Shuffle in the player (the web's): on, the show's other episodes in a
    /// random order come after this one, each once; off, the episodes after
    /// this one, in order. It plays on either way.
    public func toggleShuffle() {
        guard !closed, !stopped, state.canShuffle, let item else { return }
        if let queue = request.queue, queue.kind == .shuffle {
            unshuffled = queue.id
            request.queue = nil
            queueChanged(PlayerTexts.shuffleOff)
            return
        }
        guard let show = item.summary.grandparentId else { return }
        let of = unshuffled.flatMap { $0 == item.summary.parentId ? $0 : nil } ?? show
        let api = env.api
        let itemId = item.id
        Task { [weak self] in
            let ids = (try? await api.episodes(of: of, shuffle: true)) ?? nil
            guard let self, !self.closed, self.item?.id == itemId else { return }
            let others = (ids ?? []).filter { $0 != itemId }
            guard !others.isEmpty else {
                self.state.notice = PlayerTexts.nothingToShuffle
                return
            }
            self.request.queue = PlayQueue(kind: .shuffle, id: of, itemIds: [itemId] + others)
            self.queueChanged(PlayerTexts.shuffleOn)
        }
    }

    /// The queue changed under what plays: what was to come next is
    /// forgotten, and the list, Previous and Shuffle follow. With Up Next
    /// showing, or at the end, what comes next in the new order takes the
    /// card at once, as on the other apps; otherwise it is looked up when
    /// its time comes.
    private func queueChanged(_ notice: String) {
        let card = state.upNext
        hideUpNext()
        nextLookup?.cancel()
        nextLookup = nil
        next = nil
        nextAsked = false
        state.notice = notice
        followEpisodes()
        let queue = request.queue
        guard card != nil || ended, let item, NextUp.hasNext(item.kind, queue: queue) else { return }
        // A card that waited (autoplay off, or canceled before the end) keeps waiting.
        let counting = card.map { $0.secondsLeft != nil } ?? true
        lookUpNext { [weak self] found in
            guard let self, let found, !self.closed, !self.stopped, self.request.queue == queue else { return }
            self.showUpNext(found, countdown: counting)
        }
    }

    /// Reads item `id`, then plays it through `queue`.
    private func play(_ id: Int, through queue: PlayQueue?) {
        let api = env.api
        Task { [weak self] in
            guard let found = try? await api.item(id).summary else { return }
            guard let self, !self.closed, !self.stopped else { return }
            self.switchTo(found, queue: queue)
        }
    }

    /// What Shuffle, Previous, Next and the list can do for the item
    /// playing: read as it starts, and again as the queue changes.
    private func followEpisodes() {
        episodesTask?.cancel()
        guard let item else { return }
        let queue = request.queue
        let isEpisode = item.kind == .episode
        state.hasNext = NextUp.hasNext(item.kind, queue: queue)
        state.shuffling = queue?.kind == .shuffle
        state.hasPrevious = queue?.previousId != nil
        state.canShuffle = state.shuffling
        let api = env.api
        let itemId = item.id
        let show = item.summary.grandparentId
        let season = item.summary.parentId
        episodesTask = Task { [weak self] in
            // The show's order, for Previous, and whether the server shuffles.
            let order = isEpisode && show != nil ? ((try? await api.episodes(of: show ?? 0)) ?? nil) : nil
            guard let self, !Task.isCancelled, self.item?.id == itemId else { return }
            self.showOrder = order
            if let order {
                if queue == nil, let at = order.firstIndex(of: itemId) { self.state.hasPrevious = at > 0 }
                self.state.canShuffle = (queue == nil || queue?.kind == .shuffle) && order.count > 1
            }
            let list = await Self.list(queue: queue, season: isEpisode ? season : nil, playing: itemId, api: api)
            guard !Task.isCancelled, self.item?.id == itemId else { return }
            self.state.episodes = list
        }
    }

    /// The list: a window of the queue around the entry playing, or the
    /// season's episodes; `nil` where the server can't list a queue's items.
    private static func list(queue: PlayQueue?, season: Int?, playing: Int, api: PleyAPI) async -> EpisodeList? {
        if let queue {
            let start = max(queue.position - listBefore, 0)
            let ids = Array(queue.itemIds[start..<min(start + listLength, queue.itemIds.count)])
            guard let found = (try? await api.items(ids)) ?? nil else { return nil }
            let byId = Dictionary(found.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let entries = ids.enumerated().compactMap { offset, id -> EpisodeEntry? in
                let index = start + offset
                return byId[id].map {
                    EpisodeEntry($0, queueIndex: index, current: index == queue.position, played: index < queue.position)
                }
            }
            return EpisodeList(title: PlayerTexts.queue,
                               position: PlayerTexts.position(queue.position + 1, of: queue.itemIds.count),
                               entries: entries)
        }
        guard let season, let episodes = try? await api.children(season) else { return nil }
        let entries = episodes.filter { $0.kind == .episode }.map {
            EpisodeEntry($0, queueIndex: nil, current: $0.id == playing, played: false)
        }
        return entries.count > 1 ? EpisodeList(title: PlayerTexts.episodes, position: nil, entries: entries) : nil
    }

    // MARK: The profile's remotes

    /// The remote's commands a playback of `kind` (through `queue`, of
    /// `file`) obeys: next and previous only where something can follow (a
    /// show's episode, a queue's entry), audio where the file has tracks to
    /// choose between, subtitles where it has any, and quality, as its own
    /// menus offer them.
    public static func controls(_ kind: ItemKind, queue: PlayQueue? = nil, file: MediaFile? = nil) -> [Control] {
        var controls: [Control] = [.play, .pause, .seek, .skip]
        if NextUp.hasNext(kind, queue: queue) || queue != nil { controls.append(contentsOf: [.next, .previous]) }
        if (file?.streams(.audio).count ?? 0) > 1 { controls.append(.audio) }
        if !(file?.streams(.subtitle).isEmpty ?? true) { controls.append(.subtitles) }
        controls.append(.quality)
        return controls
    }

    /// What this playback's sessions say they obey.
    private var controls: [Control]? {
        item.map { Self.controls($0.kind, queue: request.queue, file: file) }
    }

    /// A command from the profile's remote on another device, for session
    /// `sessionId` (`player_command`): acted on only when it is the session
    /// playing now, then reported at once, so the remote sees it. A seek
    /// stops at the start and the end, a skip counts from where it is, next
    /// with nothing next or previous with nothing before does nothing. Audio
    /// and subtitles change as the player's own menus change them, saved
    /// for the movie or show, and the quality as its Quality menu does,
    /// kept as its pick; one that plays already is said again.
    public func obey(_ command: PlayerCommand, for sessionId: String) {
        guard !closed, !stopped, !sessionId.isEmpty, let session, session.id == sessionId, !session.local else {
            return
        }
        switch command.command {
        case .play:
            // Playing already: said again, so a remote a little behind settles.
            guard !wantPlay || ended else { return report(.playing) }
            play()
            report(.playing)
        case .pause:
            // A pause reports by itself; paused already, it is said again.
            if wantPlay { pause() } else { report(.paused) }
        case .seek:
            guard let position = command.positionMs else { return }
            seek(toMs: position)
            reportSought()
        case .skip:
            guard let offset = command.offsetMs else { return }
            seek(toMs: livePosition() + offset)
            reportSought()
        case .next:
            guard let item, NextUp.hasNext(item.kind, queue: request.queue) else { return }
            // The new session tells the server, and so the remote; nothing is said here when none follows.
            if let next { return switchTo(next) }
            lookUpNext { [weak self] found in
                guard let self, let found, self.session === session else { return }
                self.switchTo(found)
            }
        case .audio:
            guard let index = command.streamIndex else { return }
            // The menu's own way: in this session when AVPlayer switches it, else in one beside it.
            selectAudio(index)
            report(wantPlay ? .playing : .paused)
        case .subtitles:
            guard let index = command.streamIndex else { return }
            selectSubtitle(index < 0 ? nil : index)
            report(wantPlay ? .playing : .paused)
        case .quality:
            guard let id = command.quality else { return }
            // The menu's own way: kept for this kind of network, and played beside the session playing.
            selectQuality(id)
            report(wantPlay ? .playing : .paused)
        case .previous:
            // Nothing is said here when nothing comes before.
            playPrevious(quietly: true)
        default:
            // A newer remote's command is left alone.
            break
        }
    }

    /// Says `text` over the player for a moment, as its own notices show
    /// ("Playing from Kitchen tablet").
    public func say(_ text: String) {
        guard !closed else { return }
        state.notice = text
    }

    /// Reports a remote's seek or skip at once, outside the schedule: at
    /// the place sought, not the engine's, which may not have moved yet.
    private func reportSought() {
        session?.progress(positionMs: state.positionMs, state: wantPlay ? .playing : .paused)
    }

    /// Hides the Up Next card and stops its countdown. At the end, it comes
    /// back with no countdown only if asked for again (`playNext`).
    public func cancelUpNext() {
        hideUpNext()
        // Skip Credits, which the card covered, appears now: its 8 seconds start.
        guard !ended, !state.isFailed else { return }
        followSkip(Markers.active(markers, positionMs: livePosition()))
    }

    /// Jumps to the start of chapter `index` (`state.chapters`).
    public func jumpToChapter(_ index: Int) {
        guard let chapter = state.chapters.first(where: { $0.index == index }) else { return }
        seek(toMs: chapter.startMs)
    }

    /// Plays the audio track `index` (a stream index of the file, from
    /// `state.audio`) and saves the choice for the movie or show, with the
    /// subtitles as they are. A file played as it is switches it in
    /// AVPlayer when this device plays it, keeping the session; otherwise a
    /// new session starts beside this one with it.
    public func selectAudio(_ index: Int) {
        guard !closed, !stopped, let item, let file, index != playingAudio,
              let stream = file.streams(.audio).first(where: { $0.index == index })
        else { return }
        pickedAudio = stream
        playingAudio = index
        saveStreams(item: item, file: file)
        publishAudio()
        guard let session, mediaShown, !ended else { return }
        // A download has only its own tracks: AVPlayer switches them, or nothing does.
        if session.local { return }
        if session.info.method == .direct, PlaybackPlan.audioPlaysHere(stream, caps: caps), switchInEngine(index) {
            return
        }
        restart(at: livePosition(), alongside: true)
    }

    /// Shows the subtitle track `index` (a stream index of the file, from
    /// `state.subtitles`), or none for `nil`, and saves the choice for the
    /// movie or show with the audio picked, if any. Picture subtitles a
    /// stream would burn in (a server without their `.mks`) start a new
    /// session beside this one; everything else shows at once.
    public func selectSubtitle(_ index: Int?) {
        guard !closed, !stopped, let item, let file else { return }
        var chosen: MediaStream?
        if let index {
            guard let stream = file.streams(.subtitle).first(where: { $0.index == index }) else { return }
            chosen = stream
        }
        guard chosen?.index != subtitle?.index else { return }
        subtitle = chosen
        saveStreams(item: item, file: file)
        publishSubtitles()
        guard let info = session?.info else { return }
        let burn = info.hls && PlaybackPlan.isPicture(chosen) && !sideloads
        if burn != info.burnSubtitles || burn && info.subtitleIndex != chosen?.index {
            restart(at: livePosition(), alongside: true)
        } else {
            applySubtitles()
        }
    }

    /// The Subtitles menu's next choice, after the last Off again (the Mac's `c` key).
    public func cycleSubtitles() {
        let ids = state.subtitles.map(\.id)
        guard !ids.isEmpty else { return }
        let at = state.subtitles.firstIndex(where: \.selected) ?? 0
        let next = ids[(at + 1) % ids.count]
        selectSubtitle(next == MenuChoice.off ? nil : Int(next))
    }

    /// Moves the subtitles by `offsetMs` (positive: later), in 0.1 s steps
    /// within ±10 s, remembered for the file and the profile.
    public func setSubtitleOffset(_ offsetMs: Int) {
        guard !closed else { return }
        let moved = SubtitleSync.clamp(offsetMs)
        guard moved != subtitleOffset else { return }
        subtitleOffset = moved
        state.subtitleOffsetMs = moved
        if let file { env.subtitleOffsets.remember(offsetKey(file.id), offsetMs: moved) }
        updateCues()
    }

    /// Moves the subtitles `steps` of 0.1 s later (negative: earlier).
    public func moveSubtitles(steps: Int) {
        setSubtitleOffset(subtitleOffset + steps * SubtitleSync.stepMs)
    }

    /// Chapter `index`'s picture (JPEG, 10 MiB at most), read with the
    /// token; `nil` when the file has none for it.
    public func chapterPicture(_ index: Int) async -> Data? {
        guard let file, file.chapters.indices.contains(index) else { return nil }
        let path = file.chapters[index].thumbUrl ?? "/api/files/\(file.id)/chapters/\(index).jpg"
        guard path.hasPrefix("/api/files/"),
              !(path.split(separator: "?").first ?? "").split(separator: "/").contains("..")
        else { return nil }
        return try? await env.api.client.data(path, maxBytes: Self.chapterPictureMaxBytes, accept: ["image/jpeg"]).0
    }

    /// A choice of the Quality menu (`state.qualities`), remembered for
    /// this kind of network. Another quality than what plays starts a new
    /// session beside it; Original and Automatic at the original play on.
    /// Automatic picked again starts afresh: what was known of the network
    /// is forgotten.
    public func selectQuality(_ id: String) {
        guard !closed, !stopped, localFile == nil else { return }
        let wanted = Qualities.byIdOrLabel(id)
        guard let choice = Qualities.offered(file, originalOnly: originalOnly).first(where: { $0.id == wanted.id }),
              choice.id != picked.id else {
            return
        }
        let before = quality
        picked = choice
        if choice.automatic { auto.forgetCeiling() }
        quality = playedFor(choice)
        autoNoticePending = false
        env.quality.remember(choice.id)
        let same = quality.id == before.id
        if same {
            if automatic && recovery.fallbackReason == .notSmooth {
                auto.deviceFellBehindAtOriginal(nowMs: env.clock.now(),
                                                convertedKbps: serverQuality(session?.info)?.maxBitrateKbps)
            }
            if let info = session?.info { syncAutoOriginal(info) }
        } else {
            recovery.qualityChanged()
        }
        publishChoices()
        applyMaximumResolution()
        if item != nil && !same { restart(at: livePosition(), alongside: true) }
    }

    /// The player's size on screen in pixels: while Automatic plays, a
    /// stream in several sizes plays none bigger (as on the web).
    public func setViewPixelSize(width: Int, height: Int) {
        guard (width, height) != viewPixels else { return }
        viewPixels = (width, height)
        applyMaximumResolution()
    }

    /// Plays at `speed` (the nearest of `PlaybackSpeeds.all`), the pitch
    /// kept, for this title: its new sessions keep it, the next title plays at 1×.
    public func setSpeed(_ wanted: Double) {
        guard !closed, !stopped else { return }
        let next = PlaybackSpeeds.nearest(wanted)
        guard next != speed else { return }
        speed = next
        state.speed = next
        engine?.setRate(Float(next))
    }

    /// The subtitle style's `kind` set to its choice `id`, kept for every
    /// video (Settings' Subtitles shows it), and shown at once.
    public func setSubtitleStyle(_ kind: SubtitleStyleMenu.Kind, _ id: String) {
        guard let menu = SubtitleStyleMenu.all(state.subtitleStyle).first(where: { $0.kind == kind }) else { return }
        let next = menu.choosing(id, in: state.subtitleStyle)
        guard next != state.subtitleStyle else { return }
        env.subtitleStyle.subtitles = next
        state.subtitleStyle = next
    }

    /// A subtitle track added on the server for the file playing (Find
    /// Subtitles…): it joins the Subtitles menu and shows, as one picked
    /// there (saved for the movie or show).
    public func addedSubtitle(_ track: SubtitleTrack) {
        guard !closed, !stopped, var item, var file, track.textBased else { return }
        var stream = MediaStream(index: track.index, kind: .subtitle, codec: track.codec, language: track.language,
                                 default: track.default)
        stream.title = track.title
        stream.forced = track.forced
        stream.textBased = true
        stream.external = true
        stream.added = true
        file.streams.removeAll { $0.kind == .subtitle && $0.index == track.index }
        file.streams.append(stream)
        item.files = item.files.map { $0.id == file.id ? file : $0 }
        self.file = file
        self.item = item
        publishSubtitles()
        selectSubtitle(track.index)
        state.notice = PlayerTexts.subtitleAdded
    }

    /// The notice was shown: it goes.
    public func dismissNotice() {
        state.notice = nil
    }

    /// Try again after an error: every recovery budget again, from where it was.
    public func retry() {
        guard !closed, !stopped else { return }
        recovery.retry()
        outOfReachSince = nil
        reconnectTries = 0
        reconnectAt = nil
        state.phase = .preparing
        if item == nil {
            startTask?.cancel()
            startTask = Task { [weak self] in await self?.prepareFirst() }
        } else {
            restart(at: lastPositionMs)
        }
    }

    /// The video plays, or means to, on a TV through AirPlay rather than on
    /// this device. Paused there, it doesn't count.
    public var playsOnAirPlay: Bool {
        !closed && !stopped && wantPlay && !ended && engine?.playsExternally() == true
    }

    /// iPhone, iPad and Apple TV: the app went to the background. It
    /// pauses and reports; the session is kept. Returns once the report
    /// went out (the app holds a background task until then). A video
    /// playing on a TV through AirPlay plays on, as the TV shows it, and
    /// reports as it plays; its session is checked on return all the same.
    public func appWillBackground() async {
        guard !closed else { return }
        backgroundedAt = env.clock.now()
        guard !playsOnAirPlay else { return }
        pause()
        await env.reporter.flush(timeoutMs: Self.flushMs, clock: env.clock)
    }

    /// Back from the background: after more than 60 s, the session is
    /// checked, and a forgotten one starts again where it was, paused.
    public func appDidBecomeActive() async {
        guard let since = backgroundedAt, !closed, !stopped else { return }
        backgroundedAt = nil
        guard env.clock.now() - since > Self.backgroundCheckMs, let session, !session.local else { return }
        do {
            _ = try await env.api.playbackStatus(session.id)
        } catch PleyError.sessionStopped(let message) {
            stopByServer(message)
        } catch PleyError.api(404, _, _) {
            wantPlay = false
            expired = true
            restart(at: lastPositionMs)
        } catch {
            // Unreachable for now: the next report or play says more.
        }
    }

    /// Ends the playback: `stopped` at the position, then `DELETE`, and
    /// waits for the reports (2 s at most).
    public func close() async {
        guard !closed else { return }
        let position = livePosition()
        closed = true
        capsWatch = nil
        startTask?.cancel()
        sessionTask?.cancel()
        tickTask?.cancel()
        eventTask?.cancel()
        nextLookup?.cancel()
        episodesTask?.cancel()
        hideSubtitles()
        deletePictureFiles()
        removePictureFolder()
        endSession(at: position)
        engine?.close()
        await env.reporter.flush(timeoutMs: Self.flushMs, clock: env.clock)
    }

    // MARK: Sessions

    private func prepareFirst() async {
        // What the server knows of the network, asked at once when the quality remembered is Automatic;
        // not of a server that converts no video (the title before said so), where the original plays.
        let remembered = env.quality.remembered()
        let network = network
        let asksNetwork = !originalOnly && Qualities.choose(nil, remembered: remembered).automatic
        let lookup: Task<NetworkStart.Lookup, Never>? = asksNetwork ? Task { await network.lookUp() } : nil
        defer { lookup?.cancel() }
        do {
            let saved = await env.local?.detail(request.itemId)
            async let detail = details(saved)
            let snapshot = await env.caps.warmUp()
            let (found, reached) = try await detail
            guard !closed else { return }
            caps = snapshot.report
            // A call to this server and profile answered: what couldn't be reported before goes now.
            if reached, let late = env.late {
                let api = env.api
                Task { await late.send(using: api) }
            }
            item = found
            followEpisodes()
            let downloaded = env.local.flatMap { local in
                found.files.lazy.filter { self.request.fileId == nil || $0.id == self.request.fileId }
                    .compactMap { file in local.file(file.id).map { (file, $0) } }.first
            }
            localFile = downloaded?.1
            guard let chosen = downloaded?.0 ?? PlaybackPlan.file(found, requested: request.fileId, caps: caps) else {
                fail(PlayerTexts.nothingToPlay, canRetry: false)
                return
            }
            // Saved details, and nothing downloaded whole to play: the server is needed.
            if !reached && downloaded == nil { throw PleyError.offline }
            file = chosen
            describe(found, chosen)
            if localFile != nil {
                // A download plays as it is: no quality to choose, nothing to ask the network.
                picked = Qualities.original
                quality = Qualities.original
                state.canFindSubtitles = false
            } else {
                picked = originalOnly ? Qualities.original : Qualities.choose(chosen, remembered: remembered)
                var start = StartCeiling.device
                if picked.automatic, let lookup { start = await network.resolve(await lookup.value) }
                guard !closed else { return }
                quality = playedFor(picked, start: start)
            }
            publishChoices()
            try await begin(at: PlaybackPlan.startMs(found, request))
        } catch is CancellationError {
        } catch {
            failWith(error)
        }
    }

    /// The item's details from the server; for a download (`saved`, its
    /// details as downloaded), those saved when the server doesn't answer
    /// within 3 s. `reached`: the server answered.
    private func details(_ saved: ItemDetail?) async throws -> (ItemDetail, reached: Bool) {
        let (api, id) = (env.api, request.itemId)
        guard let saved else { return (try await api.item(id), true) }
        let clock = env.clock
        let fresh = await withTaskGroup(of: ItemDetail?.self) { group in
            group.addTask { try? await api.item(id) }
            group.addTask {
                try? await clock.sleep(ms: Self.savedDetailMs)
                return nil
            }
            let first = await group.next() ?? nil
            group.cancelAll()
            return first
        }
        guard let fresh else { return (saved, false) }
        return (fresh, true)
    }

    private func describe(_ item: ItemDetail, _ file: MediaFile) {
        let summary = item.summary
        if item.kind == .episode {
            state.title = summary.grandparentTitle ?? summary.title
            let label = PlayerTexts.episodeLabel(season: summary.parentIndex, episode: summary.index)
            state.subtitle = [label, summary.title].filter { !$0.isEmpty }.joined(separator: " · ")
        } else {
            state.title = summary.year.map { "\(summary.title) (\($0))" } ?? summary.title
            state.subtitle = nil
        }
        state.itemId = item.id
        state.canFindSubtitles = true
        state.durationMs = file.durationMs ?? item.durationMs ?? 0
        lastPositionMs = PlaybackPlan.startMs(item, request)
        state.positionMs = lastPositionMs
        markers = Markers.forFile(item, fileId: file.id)
        subtitle = file.streams(.subtitle).first { $0.index == file.selectedSubtitle }
        // Cast with tracks: those play this time, in place of the saved ones, where the file has them.
        if let wanted = request.subtitleIndex,
           wanted == SessionTracks.off || file.streams(.subtitle).contains(where: { $0.index == wanted }) {
            subtitle = file.streams(.subtitle).first { $0.index == wanted }
        }
        if localFile?.converted != true, let audio = PlaybackPlan.initialAudio(file, requested: request.audioIndex) {
            pickedAudio = audio
        }
        // A download shows only the text tracks saved with it.
        if let localFile, let chosen = subtitle, localFile.subtitles[chosen.index] == nil { subtitle = nil }
        subtitleOffset = SubtitleSync.clamp(env.subtitleOffsets.offset(offsetKey(file.id)))
        state.subtitleOffsetMs = subtitleOffset
        publishSubtitles()
        state.chapters = file.chapters.enumerated().map { n, chapter in
            ChapterChoice(index: n, title: chapter.title.flatMap { $0.isEmpty ? nil : $0 } ?? localized("Chapter \(n + 1)"),
                          startMs: chapter.startMs)
        }
        followChapters(lastPositionMs)
        publishAudio()
    }

    /// A new session at `atMs`, ending the one before; the previous start
    /// is canceled (a new choice wins). `alongside`: a quality change or
    /// Automatic's step while it plays, made ready beside the session
    /// playing (`beginBeside`). Recoveries from errors and stalls start at
    /// once: the stream playing is what failed.
    private func restart(at atMs: Int, alongside: Bool = false) {
        guard !stopped, !closed else { return }
        sessionTask?.cancel()
        restarts += 1
        let run = restarts
        sessionTask = Task { [weak self] in
            guard let self else { return }
            do {
                try await self.begin(at: atMs, alongside: alongside)
            } catch is CancellationError {
            } catch {
                if !self.reconnectLater(after: error, at: atMs) { self.failWith(error) }
            }
            if self.restarts == run { self.sessionTask = nil }
        }
    }

    private func begin(at atMs: Int, alongside: Bool = false) async throws {
        guard item != nil, file != nil else { return }
        // A change while the media shows: the session playing plays on while the next one gets ready.
        if alongside, let playing = session, mediaShown, !ended, !state.isFailed {
            return try await beginBeside(playing, at: atMs)
        }
        // The session before ends first ("stopped", then DELETE), unless the server is slow to say so.
        if endSession(at: atMs) { await env.reporter.flush(timeoutMs: Self.flushMs, clock: env.clock) }
        try Task.checkCancellation()
        reset(at: atMs)
        let (started, url) = try await startSession(at: atMs, keepPrevious: false)
        // Canceled while its address was checked: another start loads in its place.
        guard !closed, !Task.isCancelled else {
            started.discard()
            throw CancellationError()
        }
        load(started, url: url, at: atMs)
    }

    /// A change while it plays (a quality, Automatic's step): the next
    /// session starts beside `playing` (`keep_previous`), which plays on
    /// while the next one's stream is asked for as AVPlayer will ask for it
    /// (`StreamWarmer`), so the transcoder makes its first segment; then the
    /// player moves over from where `playing` got to, and `playing` is
    /// deleted. With no transcode free for two at once (`503`) it moves as
    /// any new session does: `playing` ends first.
    private func beginBeside(_ playing: ServerPlaybackSession, at atMs: Int) async throws {
        let token = NSObject()
        preparing = token
        defer { if preparing === token { preparing = nil } }
        // The stall watch starts over: the next session is on its way.
        lastAdvanceAt = env.clock.now()
        let ready: (ServerPlaybackSession, URL)
        do {
            ready = try await startSession(at: atMs, keepPrevious: true)
        } catch PleyError.api(Self.noTranscodeFree, _, _) {
            let at = livePosition()
            if endSession(at: at) { await env.reporter.flush(timeoutMs: Self.flushMs, clock: env.clock) }
            try Task.checkCancellation()
            reset(at: at)
            let (started, url) = try await startSession(at: at, keepPrevious: false)
            return load(started, url: url, at: at)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            // As when the session before ended first: it ends, and the screen says what failed.
            lastPositionMs = livePosition()
            endSession(at: lastPositionMs)
            throw error
        }
        let (started, url) = ready
        if started.info.hls {
            let (warmer, clock, start) = (env.warmer, env.clock, atMs + Self.prepareLeadMs)
            await withTaskGroup(of: Void.self) { group in
                group.addTask { try? await warmer.warm(url, startMs: start) }
                group.addTask { try? await clock.sleep(ms: Self.prepareMaxMs) }
                await group.next()
                group.cancelAll()
            }
        }
        // Canceled for a newer choice, or the session playing ended meanwhile (its end, the server's stop).
        guard !Task.isCancelled, session === playing, !closed, !stopped else {
            started.discard()
            if Task.isCancelled { throw CancellationError() }
            return
        }
        // From where the one before got to while this one got ready; it goes without a "stopped",
        // which would only move the resume point back.
        let at = livePosition()
        session = nil
        playing.discard()
        reset(at: at)
        load(started, url: url, at: at)
    }

    /// `POST /api/playback` for the choices of the moment at `atMs`, asked
    /// again with the track indexes when the answer needs them; and the
    /// keyed address the player opens.
    private func startSession(at atMs: Int, keepPrevious: Bool) async throws -> (ServerPlaybackSession, URL) {
        guard let item, let file else { throw CancellationError() }
        if let localFile {
            let (local, itemId) = (env.local, item.id)
            let duration = file.durationMs ?? item.durationMs
            let started = ServerPlaybackSession.local(
                api: env.api, itemId: itemId, fileId: file.id, url: localFile.url, durationMs: duration ?? 0,
                reporter: env.reporter, late: env.late,
                played: { local?.played(itemId, positionMs: $0, durationMs: duration) })
            return (started, localFile.url)
        }
        // A lower quality is always a transcode; the original keeps a fallback's mode.
        let mode: PlaybackMode = quality.original ? recovery.fallbackMode ?? .auto : .transcode
        let decision = caps.map { CapsPolicy.decide(file, $0) }
        var choices = PlaybackPlan.Choices(file: file, startMs: atMs, audio: pickedAudio, subtitle: subtitle,
                                           maxBitrate: quality.maxBitrateKbps, maxHeight: quality.maxHeight, mode: mode,
                                           streaming: PlaybackPlan.streams(mode: mode, decision: decision, file: file,
                                                                           audio: pickedAudio, caps: caps),
                                           sideload: sideloads)
        var sent = PlaybackPlan.request(itemId: item.id, choices, clientId: env.clientId, caps: caps,
                                        keepPrevious: keepPrevious, controls: controls,
                                        deviceName: env.deviceName)
        var started = try await ServerPlaybackSession.start(api: env.api, request: sent, reporter: env.reporter,
                                                            late: env.late)
        if PlaybackPlan.needsIndexes(started.info, sent: sent, choices) {
            started.discard()
            choices.streaming = true
            sent = PlaybackPlan.request(itemId: item.id, choices, clientId: env.clientId, caps: caps,
                                        keepPrevious: keepPrevious, controls: controls,
                                        deviceName: env.deviceName)
            started = try await ServerPlaybackSession.start(api: env.api, request: sent, reporter: env.reporter,
                                                            late: env.late)
        }
        guard !closed, !Task.isCancelled else {
            started.discard()
            throw CancellationError()
        }
        do {
            return (started, try await env.api.mediaURL(started.info.url))
        } catch {
            started.discard()
            throw error
        }
    }

    private func load(_ started: ServerPlaybackSession, url: URL, at atMs: Int) {
        session = started
        expired = false
        // Each report says the tracks playing and the quality picked, for the profile's remotes; a download
        // has no session to keep them.
        if !started.local {
            started.tracks = { [weak self] in
                (self?.playingAudio, self.map { $0.subtitle?.index ?? SessionTracks.off })
            }
            started.quality = { [weak self] in self?.picked.id }
        }
        // The server answered: it is in reach again.
        everLoaded = true
        outOfReachSince = nil
        reconnectTries = 0
        reconnectAt = nil
        started.onAnswer = { [weak self, weak started] answer in
            guard let self, let started, self.session === started else { return }
            switch answer {
            case .stopped(let message): self.stopByServer(message)
            case .expired: self.expired = true
            }
        }
        let info = started.info
        originalOnly = info.originalOnly
        if originalOnly {
            // Whatever was asked for, the original plays: the menu says so,
            // and the quality kept stays for servers that convert.
            picked = Qualities.original
            quality = playedFor(picked)
        }
        state.method = info.method
        state.downloaded = started.local
        state.audioConverted = info.audioConverted
        state.reasons = info.reasons
        state.videoRange = info.videoRange
        state.videoOut = nil
        state.subtitlesBurnedIn = info.burnSubtitles && PlaybackPlan.isPicture(subtitle)
        if info.durationMs > 0 { state.durationMs = info.durationMs }
        publishSubtitles()
        playingAudio = pickedAudio?.index ?? info.audioIndex
        publishAudio()
        auto.jumped()
        syncAutoOriginal(info)
        if autoNoticePending {
            autoNoticePending = false
            let playing = playingPreset(info)
            if !playing.original { state.notice = PlayerTexts.lowered(to: label(playing)) }
        }
        publishChoices()
        applyMaximumResolution()
        engine?.load(url: url, startMs: atMs, play: wantPlay)
    }

    /// A new session's start at `atMs`: nothing shown yet, nothing ended.
    private func reset(at atMs: Int) {
        lastPositionMs = atMs
        mediaShown = false
        ended = false
        noPictureFrom = nil
        pictureSeen = false
        struggle.reset()
        auto.jumped()
        schedule.restart()
        recovery.onJump()
        lastAdvanceAt = env.clock.now()
        lastAdvancePos = -1
        state.phase = .preparing
        state.positionMs = atMs
    }

    /// Reports `stopped` and deletes the session playing; false when none plays.
    @discardableResult
    private func endSession(at positionMs: Int) -> Bool {
        guard let session else { return false }
        self.session = nil
        session.end(positionMs: positionMs)
        return true
    }

    /// The server says (its event stream's `session_stopped`) this
    /// playback was stopped from elsewhere: it stops as on a `410`, and
    /// what to tell the person comes back, for the screen that closes it.
    @discardableResult
    public func stoppedByServer(message: String?, byAdmin: Bool) -> String {
        let text = PlayerTexts.stoppedFromElsewhere(message, byAdmin: byAdmin)
        stopByServer(message)
        if case .failed = state.phase { state.phase = .failed(message: text, canRetry: false) }
        return text
    }

    /// The server ended the session: the engine stops, only `stopped` is
    /// sent (for the resume point), and the screen says why without Try again.
    private func stopByServer(_ message: String?) {
        guard !closed, !stopped else { return }
        stopped = true
        let position = livePosition()
        lastPositionMs = position
        session?.stoppedByServer(positionMs: position)
        session = nil
        sessionTask?.cancel()
        startTask?.cancel()
        engine?.pause()
        state.stoppedByServer = true
        state.phase = .failed(message: PlayerTexts.stopped(message), canRetry: false)
    }

    // MARK: The engine

    private func heard(_ event: EngineEvent) {
        guard !closed else { return }
        switch event {
        // The system's controls act on AVPlayer itself: the controller follows them.
        case .playRequested: return play()
        case .pauseRequested: return pause()
        case .jumped: return jumped()
        default: break
        }
        guard let session else { return }
        switch event {
        case .ready:
            mediaShown = true
            lastAdvanceAt = env.clock.now()
            if let state = schedule.firstFrame(at: env.clock.now()) { session.progress(positionMs: lastPositionMs, state: state) }
            setPhase(wantPlay ? .playing : .paused)
            if session.info.method == .transcode { describeConversion(session) }
            // A file played as it is plays the track the server named (or the one picked) of its own.
            if session.info.method == .direct, let playingAudio { switchInEngine(playingAudio) }
            applySubtitles()
        case .ended:
            onEnded()
        case .failed(let error):
            onError(error, in: session)
        case .audioChanged(let option):
            audioChosenInSystemMenu(option)
        case .playRequested, .pauseRequested, .jumped:
            break
        }
    }

    /// The time jumped (the system's scrubber, or a seek): reported a
    /// second later, as a seek is. A playback that ended, or whose session
    /// expired, starts a new session where the scrubber left it.
    private func jumped() {
        guard mediaShown, !stopped, let engine else { return }
        let now = env.clock.now()
        leftCredits(at: engine.sample().positionMs)
        if ended || expired || session == nil {
            guard sessionTask == nil else { return }
            restart(at: engine.sample().positionMs)
            return
        }
        schedule.sought(at: now)
        recovery.onJump()
        struggle.reset()
        auto.jumped()
        noPictureFrom = nil
        lastAdvanceAt = now
        updateCues()
    }

    /// What the server's conversion makes of the video (Details), once it runs.
    private func describeConversion(_ session: ServerPlaybackSession) {
        let api = env.api
        Task { [weak self] in
            let status = try? await api.playbackStatus(session.id)
            guard let self, self.session === session else { return }
            self.state.videoOut = status?.transcode?.videoOut
        }
    }

    private func onError(_ error: EngineError, in session: ServerPlaybackSession) {
        if case .http(410, _) = error {
            // A stopped session answers 410 at its media too: asked, so a stop isn't taken for an expiry.
            Task { [weak self] in
                guard let self else { return }
                do {
                    _ = try await self.env.api.playbackStatus(session.id)
                } catch PleyError.sessionStopped(let message) {
                    if self.session === session { self.stopByServer(message) }
                    return
                } catch {}
                if self.session === session { self.decide(error, session) }
            }
            return
        }
        decide(error, session)
    }

    private func decide(_ error: EngineError, _ session: ServerPlaybackSession) {
        act(recovery.decide(error, method: session.info.method, videoCodec: file?.video?.codec), starving: false)
    }

    /// Does what the recovery ladder says; `alongside`: a new session is
    /// made ready beside the one playing, which plays on.
    private func act(_ action: Recovery.Action, starving: Bool, alongside: Bool = false) {
        switch action {
        case .newSession:
            restart(at: livePosition(), alongside: alongside)
        case .checkServer:
            guard let session else { return }
            // A download: no server to ask.
            if session.local { return act(recovery.afterServerCheck(speed: nil, starving: starving), starving: starving) }
            Task { [weak self] in
                guard let self else { return }
                var speed: Double?
                do {
                    speed = try await self.env.api.playbackStatus(session.id).transcode?.speed
                } catch PleyError.sessionStopped(let message) {
                    if self.session === session { self.stopByServer(message) }
                    return
                } catch {}
                guard self.session === session else { return }
                self.act(self.recovery.afterServerCheck(speed: speed, starving: starving), starving: starving)
            }
        case .suggestLowerQuality:
            // Automatic goes lower by itself; otherwise the person is told a lower quality would help.
            if automatic, let step = auto.serverTooSlow(nowMs: env.clock.now()) {
                applyAuto(step)
            } else if !originalOnly {
                // Nothing is suggested where there is none to choose.
                state.notice = PlayerTexts.slowServer
            }
        case .fail(let failure, let detail):
            if let detail { Log.player.error("playback failed: \(detail, privacy: .public)") }
            fail(PlayerTexts.failure(failure, detail: detail), canRetry: failure != .unplayable)
        }
    }

    private func onEnded() {
        guard !ended else { return }
        ended = true
        let duration = session.map { $0.info.durationMs > 0 ? $0.info.durationMs : 0 } ?? 0
        let end = duration > 0 ? duration : max(engine?.sample().durationMs ?? 0, lastPositionMs)
        lastPositionMs = end
        endSession(at: end)
        state.positionMs = end
        clearSkip()
        updateCues()
        setPhase(.ended)
        // What comes next, with its countdown (again, when its card was canceled).
        guard let item, NextUp.hasNext(item.kind, queue: request.queue), !closed, !stopped else { return }
        lookUpNext { [weak self] found in
            guard let self, let found, self.ended else { return }
            self.showUpNext(found, countdown: self.countdownLeftMs == nil)
        }
    }

    // MARK: The clock

    /// Every 500 ms: the position, the reports due, stalls and a missing picture.
    func tick() {
        guard !closed, !stopped else { return }
        let now = env.clock.now()
        countDown(now)
        if let at = reconnectAt, now >= at, sessionTask == nil {
            reconnectAt = nil
            restart(at: reconnectFromMs)
            return
        }
        guard let engine, let session else { return }
        let sample = engine.sample()
        if mediaShown && !ended {
            lastPositionMs = sample.positionMs
            if sample.playing { recovery.onPosition(sample.positionMs) }
            state.positionMs = sample.positionMs
            state.bufferedMs = sample.bufferedMs
            if session.info.durationMs <= 0, sample.durationMs > 0 { state.durationMs = sample.durationMs }
            if case .failed = state.phase {} else {
                setPhase(sample.playing ? .playing : wantPlay ? .buffering : .paused)
            }
            if let due = schedule.due(at: now) { session.progress(positionMs: sample.positionMs, state: due) }
            followMarkers(sample.positionMs)
            updateCues()
        }
        if case .failed = state.phase { return }
        guard sessionTask == nil, preparing == nil else {
            // The next session is on its way: this one's stalls and drops no longer count.
            lastAdvanceAt = now
            return
        }
        // A stall: meant to play, not moving.
        let position = mediaShown ? sample.positionMs : -1
        if !wantPlay || ended || position != lastAdvancePos {
            lastAdvanceAt = now
            lastAdvancePos = position
        } else if now - lastAdvanceAt >= Self.stallMs {
            lastAdvanceAt = now
            let starving = sample.waiting && sample.bufferedMs - sample.positionMs < Self.starvingMs
            act(recovery.onStall(method: session.info.method, starving: starving), starving: starving)
            return
        }
        checkPicture(sample, session)
        guard sessionTask == nil else { return }
        let method = session.info.method
        // Dropped frames, sampled every 2 s of playback.
        let moving = mediaShown && wantPlay && !ended && sample.playing
        if moving, now - lastStruggleSample >= Self.struggleSampleMs {
            lastStruggleSample = now
            let frameRate = file?.video?.frameRate.flatMap { $0 > 0 ? $0 : nil } ?? 30
            if struggle.sample(atMs: now, FrameCounts(sample, frameRate: frameRate)) {
                struggle.reset()
                onStruggling(method, now)
                return
            }
        }
        // A stream in several sizes: AVPlayer moves between them as the
        // connection allows, without a new session (stalls and dropped
        // frames still lower it); Automatic only steps back up from it.
        guard automatic, !state.isFailed else { return }
        let step = auto.sample(AutoSample(
            atMs: now, watching: mediaShown && wantPlay && !ended, buffering: sample.waiting,
            positionMs: sample.positionMs, bufferedMs: sample.bufferedMs, durationMs: state.durationMs,
            bandwidthKbps: sample.bandwidthKbps, sizes: session.info.adaptive))
        if let step { applyAuto(step) }
    }

    // MARK: Markers, chapters and Up Next

    /// The skip button, the credits' Up Next, the look-up at 90 % and the chapter playing, at `position`.
    private func followMarkers(_ position: Int) {
        let marker = state.isFailed ? nil : Markers.active(markers, positionMs: position)
        followSkip(marker)
        // Only credits that run to the end bring up Up Next: its countdown
        // would skip what follows other credits, which only offer Skip Credits.
        if let marker, reachesEnd(marker), credits.entered(marker) != nil { onCredits() }
        if !nextAsked, let item, NextUp.hasNext(item.kind, queue: request.queue), state.durationMs > 0,
           Double(position) >= Double(state.durationMs) * NextUp.lookAheadShare {
            lookUpNext { _ in }
        }
        followChapters(position)
    }

    /// Skip for `marker`, the segment the playhead is in: offered while it
    /// is, by itself for its first 8 seconds (`SkipWindow`), which start
    /// when the Up Next card doesn't cover it.
    private func followSkip(_ marker: Marker?) {
        let label = marker.map(Markers.label)
        if state.skipLabel != label { state.skipLabel = label }
        let now = env.clock.now()
        skipWindow.offered(state.upNext == nil ? marker.map(Markers.key) : nil, at: now)
        let alone = skipWindow.alone(at: now)
        if state.skipAlone != alone { state.skipAlone = alone }
    }

    /// No Skip: the item ended, or another one starts.
    private func clearSkip() {
        skipWindow.reset()
        state.skipLabel = nil
        state.skipAlone = false
    }

    /// Marks the chapter `position` is in.
    private func followChapters(_ position: Int) {
        guard !state.chapters.isEmpty else { return }
        let current = state.chapters.last { $0.startMs <= position }?.index
        guard state.chapters.contains(where: { $0.current != ($0.index == current) }) else { return }
        state.chapters = state.chapters.map { var c = $0; c.current = c.index == current; return c }
    }

    /// Whether `marker` is credits that run to the end of their file, by
    /// the file's length from the server, else the player's.
    private func reachesEnd(_ marker: Marker) -> Bool {
        let known = item?.files.first { $0.id == marker.fileId }?.durationMs
        return Markers.reachesEnd(marker, durationMs: known.flatMap { $0 > 0 ? $0 : nil } ?? state.durationMs)
    }

    /// Credits that run to the end began: what comes next shows, counting down.
    private func onCredits() {
        guard let item, NextUp.hasNext(item.kind, queue: request.queue), state.upNext == nil else { return }
        lookUpNext { [weak self] found in
            guard let self, let found, !self.closed, !self.stopped else { return }
            self.showUpNext(found, countdown: true)
        }
    }

    /// A seek or a jump to `position`, out of the credits that brought the
    /// card, before the end: the card goes.
    private func leftCredits(at position: Int) {
        guard state.upNext != nil, !ended else { return }
        if let marker = Markers.active(markers, positionMs: position), reachesEnd(marker) { return }
        hideUpNext()
    }

    /// Looks up what comes next (once for the item), then calls `then` with it.
    private func lookUpNext(_ then: @escaping @MainActor (ItemSummary?) -> Void) {
        guard let item else { return then(nil) }
        nextAsked = true
        if let next { return then(next) }
        nextLookup?.cancel()
        let (api, id, kind, queue) = (env.api, item.id, item.kind, request.queue)
        // After a download, the next episode downloaded first: it plays without the server.
        let local = localFile != nil && queue == nil ? env.local : nil
        nextLookup = Task { [weak self] in
            var found = await local?.nextAfter(id)
            if found == nil { found = try? await NextUp.after(id, kind: kind, queue: queue, api: api) }
            guard let self, !Task.isCancelled, self.item?.id == id, !self.closed else { return }
            if let found { self.next = found }
            then(found)
        }
    }

    private func showUpNext(_ found: ItemSummary, countdown: Bool) {
        next = found
        var card = UpNextCard(itemId: found.id, title: found.title, heading: NextUp.heading(found))
        // With autoplay off (Settings), the card waits for Play Next.
        if countdown && env.autoplayNext {
            countdownLeftMs = NextUp.countdownSeconds * 1000
            lastCountdownAt = env.clock.now()
        }
        card.secondsLeft = countdownLeftMs.map { ($0 + 999) / 1000 }
        state.upNext = card
    }

    private func hideUpNext() {
        countdownLeftMs = nil
        state.upNext = nil
    }

    /// The countdown, counted while it is meant to play (or after the end),
    /// waiting while paused as the web's does; at 0 the next one plays.
    private func countDown(_ now: Int64) {
        defer { lastCountdownAt = now }
        guard var card = state.upNext, var left = countdownLeftMs else { return }
        if wantPlay || ended { left -= Int(now - lastCountdownAt) }
        countdownLeftMs = left
        if left <= 0 {
            countdownLeftMs = nil
            playNext()
            return
        }
        let seconds = (left + 999) / 1000
        if card.secondsLeft != seconds {
            card.secondsLeft = seconds
            state.upNext = card
        }
    }

    /// Plays `target` on the same player: this session ends where it got to
    /// (`stopped`, then `DELETE`, which at 90 % or more marks it watched),
    /// then the next one starts from its resume point, or from the start if
    /// watched, with the quality chosen (Automatic from what the server
    /// knows of the network).
    private func switchTo(_ target: ItemSummary) {
        // Through a queue, the next of its items; otherwise the next episode by itself.
        switchTo(target, queue: request.queue.flatMap { $0.nextId == target.id ? $0.advanced() : nil })
    }

    /// Plays `target` through `queue` (`nil`: by itself), as `switchTo(_:)` does.
    private func switchTo(_ target: ItemSummary, queue: PlayQueue?) {
        guard !closed, !stopped else { return }
        hideUpNext()
        nextLookup?.cancel()
        nextLookup = nil
        startTask?.cancel()
        sessionTask?.cancel()
        sessionTask = nil
        let position = livePosition()
        endSession(at: position)
        engine?.pause()
        request = PlayRequest(itemId: target.id, startMs: NextUp.startOf(target), queue: queue)
        episodesTask?.cancel()
        showOrder = nil
        state.hasPrevious = false
        state.canShuffle = false
        state.episodes = nil
        item = nil
        file = nil
        localFile = nil
        next = nil
        nextAsked = false
        markers = []
        credits.reset()
        pickedAudio = nil
        playingAudio = nil
        subtitle = nil
        subtitleOffset = 0
        hideSubtitles()
        deletePictureFiles()
        recovery = Recovery()
        autoNoticePending = false
        wantPlay = true
        expired = false
        reset(at: request.startMs ?? 0)
        state.method = nil
        state.downloaded = false
        state.audioConverted = false
        state.reasons = []
        state.videoRange = nil
        state.videoOut = nil
        clearSkip()
        state.chapters = []
        state.audio = []
        state.subtitles = []
        state.subtitleOffsetMs = 0
        state.canSyncSubtitles = false
        state.subtitlesBurnedIn = false
        state.textSubtitles = false
        state.subtitle = nil
        state.canFindSubtitles = false
        // Speed is this title's: the next one plays at 1×.
        speed = 1
        state.speed = 1
        engine?.setRate(1)
        state.title = target.grandparentTitle ?? target.title
        state.itemId = target.id
        state.durationMs = target.durationMs ?? 0
        let reporter = env.reporter
        let clock = env.clock
        startTask = Task { [weak self] in
            // The one before has ended on the server before the next one starts.
            await reporter.flush(timeoutMs: Self.flushMs, clock: clock)
            guard !Task.isCancelled else { return }
            await self?.prepareFirst()
        }
    }

    // MARK: Audio

    /// The Audio menu as it plays now.
    private func publishAudio() {
        // A converted download has the one track the server made: no menu.
        let menu = localFile?.converted == true ? [] : TrackChoices.audioMenu(file, playing: playingAudio)
        if state.audio != menu { state.audio = menu }
    }

    /// Switches AVPlayer to the file's audio track `index`; false when the media hasn't it.
    @discardableResult
    private func switchInEngine(_ index: Int) -> Bool {
        guard let engine, let option = TrackChoices.option(for: index, in: file, options: engine.audioOptions())
        else { return false }
        return engine.selectAudio(option)
    }

    /// A track chosen in AVKit's own audio menu: saved as one picked here.
    private func audioChosenInSystemMenu(_ option: EngineAudioOption) {
        guard let engine, let item, let file,
              let stream = TrackChoices.stream(for: option, in: file, options: engine.audioOptions()),
              stream.index != playingAudio
        else { return }
        pickedAudio = stream
        playingAudio = stream.index
        saveStreams(item: item, file: file)
        publishAudio()
    }

    /// `PUT /api/items/{id}/streams` with the subtitles as they are, and
    /// the audio only when one was picked (left out, the server keeps its own).
    private func saveStreams(item: ItemDetail, file: MediaFile) {
        let choice = StreamsChoice(fileId: file.id, audioIndex: pickedAudio?.index, subtitleIndex: subtitle?.index)
        let api = env.api
        Task {
            do {
                try await api.setStreams(itemId: item.id, choice)
            } catch {
                Log.player.notice("the track choice wasn't saved")
            }
        }
    }

    // MARK: Subtitles

    /// Pictures chosen for a stream are drawn by this player, not burned in:
    /// the caps say so, and the server hasn't failed to make their `.mks`.
    private var sideloads: Bool { !picturesUnavailable && caps?.pictureSubtitlesSideload == true }

    /// Where the file's offset is kept (`SubtitleSync.key`).
    private func offsetKey(_ fileId: Int) -> String {
        SubtitleSync.key(origin: env.api.client.origin, fileId: fileId, profileId: env.profileId)
    }

    /// The Subtitles menu, the sync and whether it is burned in, as chosen now.
    private func publishSubtitles() {
        // A download has the text tracks saved beside it.
        let streams = (file?.streams(.subtitle) ?? []).filter { localFile == nil || localFile?.subtitles[$0.index] != nil }
        let info = session?.info
        let streaming = info?.hls ?? false
        let menu = streams.isEmpty ? [] : [MenuChoice(id: MenuChoice.off, label: PlayerTexts.subtitlesOff,
                                                      selected: subtitle == nil)]
            + streams.map { stream in
                let burns = streaming && PlaybackPlan.isPicture(stream) && !sideloads
                return MenuChoice(id: String(stream.index), label: Words.stream(stream),
                                  detail: burns ? PlayerTexts.burnedIn : nil, selected: stream.index == subtitle?.index)
            }
        if state.subtitles != menu { state.subtitles = menu }
        // Text moves always; pictures when drawn here, not burned into the video.
        let syncable = subtitle.map { !PlaybackPlan.isPicture($0) || info?.burnSubtitles != true } ?? false
        if state.canSyncSubtitles != syncable { state.canSyncSubtitles = syncable }
        let text = subtitle.map { !PlaybackPlan.isPicture($0) } ?? false
        if state.textSubtitles != text { state.textSubtitles = text }
    }

    /// Shows the subtitles chosen as the session plays them: text from the
    /// server's WebVTT, pictures from its `.mks` unless burned in; else none.
    private func applySubtitles() {
        guard let info = session?.info, let sub = subtitle else { return hideSubtitles() }
        if let localFile {
            guard let saved = localFile.subtitles[sub.index] else { return hideSubtitles() }
            return showSaved(saved)
        }
        if !PlaybackPlan.isPicture(sub) {
            let given = info.subtitles.first { $0.index == sub.index }?.url
            let path = given.flatMap { SubtitleFetch.isTrackPath($0) ? $0 : nil }
                ?? SubtitleFetch.textPath(fileId: info.fileId, index: sub.index)
            showText(path)
        } else if !info.burnSubtitles && sideloads {
            showPictures(fileId: info.fileId, index: sub.index)
        } else {
            hideSubtitles()
        }
    }

    /// Reads the WebVTT at `path`, again every 10 s while it is partial.
    private func showText(_ path: String) {
        let key = "text \(path)"
        guard feedKey != key else { return }
        hideSubtitles()
        feedKey = key
        let (client, clock) = (env.api.client, env.clock)
        feed = Task { [weak self] in
            var track: TextCueTrack?
            while !Task.isCancelled {
                do {
                    let (got, complete) = try await SubtitleFetch.text(client, path: path)
                    guard let self, !Task.isCancelled else { return }
                    let merged = track.map { $0.merge(got) } ?? got
                    track = merged
                    self.draw(merged)
                    if complete { return }
                } catch {
                    guard let self, !Task.isCancelled else { return }
                    // What was read stays; with nothing, the screen says so.
                    if track == nil { return self.subtitlesFailed(error) }
                }
                do { try await clock.sleep(ms: Self.subtitleRefreshMs) } catch { return }
            }
        }
    }

    /// Reads the WebVTT saved with a download.
    private func showSaved(_ url: URL) {
        let key = "saved \(url.path)"
        guard feedKey != key else { return }
        hideSubtitles()
        feedKey = key
        feed = Task { [weak self] in
            let text = await Task.detached { () -> String? in
                let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
                guard size <= SubtitleFetch.textMaxBytes, let data = try? Data(contentsOf: url) else { return nil }
                return String(decoding: data, as: UTF8.self)
            }.value
            guard let self, !Task.isCancelled else { return }
            guard let text else { return self.subtitlesFailed(nil) }
            self.draw(TextCueTrack(WebVTT.parse(text)))
        }
    }

    /// Downloads the `.mks` of picture track `index`, the rest of it every 10 s while it is partial.
    private func showPictures(fileId: Int, index: Int) {
        let path = SubtitleFetch.picturesPath(fileId: fileId, index: index)
        let key = "pictures \(path)"
        guard feedKey != key else { return }
        hideSubtitles()
        feedKey = key
        let folder = env.pictureFolder
        let file = folder.appendingPathComponent("\(pictureToken)-\(fileId)-\(index).mks")
        pictureFiles.insert(file)
        // Made here, before the feed starts, so a close that comes first
        // still knows to remove it.
        if !FileManager.default.fileExists(atPath: folder.path),
           (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)) != nil {
            madePictureFolder = true
        }
        let (client, clock) = (env.api.client, env.clock)
        feed = Task { [weak self] in
            var shown = false
            while !Task.isCancelled {
                do {
                    let (track, complete) = try await SubtitleFetch.pictures(client, path: path, file: file)
                    guard let self, !Task.isCancelled else { return }
                    if let renderer = self.renderer, let pictures = self.cueTrack as? PictureCueTrack {
                        // Read further: the renderer has the new samples before they are asked for.
                        await renderer.grow(track)
                        guard !Task.isCancelled else { return }
                        pictures.grow(track)
                        self.updateCues()
                    } else {
                        guard let renderer = PictureRenderer(track) else { return self.subtitlesFailed(nil) }
                        self.renderer = renderer
                        self.draw(PictureCueTrack(track, id: "\(fileId)-\(index)"))
                    }
                    shown = true
                    if complete { return }
                } catch {
                    guard let self, !Task.isCancelled else { return }
                    if case .api(let status, _, _)? = error as? PleyError, status == 404 || status == 503 {
                        return self.picturesFailed()
                    }
                    if !shown { return self.subtitlesFailed(error) }
                }
                do { try await clock.sleep(ms: Self.subtitleRefreshMs) } catch { return }
            }
        }
    }

    /// The server can't make the pictures' `.mks` (a server without the
    /// route, `404`; its transcoder can't, `503`): a stream starts again
    /// with them burned in, as before side-loading. A file played as it is
    /// can't burn them: the screen says they couldn't be loaded.
    private func picturesFailed() {
        guard !closed, !stopped, let info = session?.info, info.hls, !info.burnSubtitles else {
            return subtitlesFailed(nil)
        }
        Log.player.notice("no picture subtitles from the server: burning them in")
        picturesUnavailable = true
        hideSubtitles()
        publishSubtitles()
        restart(at: livePosition(), alongside: true)
    }

    private func subtitlesFailed(_ error: (any Error)?) {
        guard !closed else { return }
        if let error {
            Log.player.notice("subtitles not loaded: \(String(describing: type(of: error)), privacy: .public)")
        }
        hideSubtitles()
        state.notice = PlayerTexts.subtitlesFailed
    }

    /// Draws `track` from now on, looking at it as often as its cues change.
    private func draw(_ track: any CueTrack) {
        cueTrack = track
        guard cueTask == nil else {
            updateCues()
            return
        }
        let clock = env.clock
        cueTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let wait = self?.updateCues() else { return }
                do { try await clock.sleep(ms: Int64(wait)) } catch { return }
            }
        }
    }

    /// Stops reading and drawing subtitles.
    private func hideSubtitles() {
        feed?.cancel()
        feed = nil
        feedKey = nil
        cueTask?.cancel()
        cueTask = nil
        cueTrack = nil
        for decode in decodes.values { decode.cancel() }
        decodes = [:]
        renderer = nil
        if state.cues != .none { state.cues = .none }
    }

    /// Shows what the track shows at the playhead, moved by the offset;
    /// returns how long until it should be looked at again.
    @discardableResult
    func updateCues() -> Int {
        guard let cueTrack, let engine, mediaShown, !ended, session != nil else {
            if state.cues != .none { state.cues = .none }
            return Self.cueIdleMs
        }
        let at = SubtitleSync.trackTime(engine.positionMs(), offsetMs: subtitleOffset)
        let shown = cueTrack.shown(at: at)
        if state.cues != shown { state.cues = shown }
        decodePictures()
        guard wantPlay, let next = cueTrack.nextChangeAfter(at) else { return Self.cueIdleMs }
        return min(max(next - at, Self.cueMinMs), Self.cueMaxMs)
    }

    /// Has the renderer decode the pictures the track wants next, away from
    /// the main actor; each one in looks at the track again.
    private func decodePictures() {
        guard let pictures = cueTrack as? PictureCueTrack, let renderer else { return }
        let track = ObjectIdentifier(pictures)
        for index in pictures.wanted {
            pictures.asking(index)
            decodes[index] = Task { [weak self] in
                let picture = await renderer.decode(index)
                guard let self, !Task.isCancelled, let now = self.cueTrack as? PictureCueTrack,
                      ObjectIdentifier(now) == track
                else { return }
                self.decodes[index] = nil
                now.decoded(index, picture)
                self.updateCues()
            }
        }
    }

    private func deletePictureFiles() {
        for file in pictureFiles { try? FileManager.default.removeItem(at: file) }
        pictureFiles = []
    }

    /// The pictures' folder, when this playback made it and nothing else is in it.
    private func removePictureFolder() {
        guard madePictureFolder else { return }
        madePictureFolder = false
        let folder = env.pictureFolder
        if (try? FileManager.default.contentsOfDirectory(atPath: folder.path))?.isEmpty == true {
            try? FileManager.default.removeItem(at: folder)
        }
    }

    // MARK: Quality

    /// The decoder drops frames. The original switches to the server's
    /// quality, once, by the recovery ladder (in Automatic, that is its
    /// step down); a transcode in Automatic steps down to fewer lines.
    private func onStruggling(_ method: PlaybackMethod, _ now: Int64) {
        if let action = recovery.onStruggling(method: method) {
            Log.player.notice("frames dropped: asking for a conversion")
            if automatic {
                auto.deviceFellBehindAtOriginal(nowMs: now, convertedKbps: nil)
                autoNoticePending = true
            }
            act(action, starving: false, alongside: true)
        } else if automatic, let step = auto.deviceFellBehind(nowMs: now) {
            applyAuto(step)
        }
    }

    /// Plays what Automatic asked for, from where it is: a new session at
    /// that quality. Going down says so once, as the new session starts;
    /// going back up is silent.
    private func applyAuto(_ step: AutoStep) {
        guard !closed, !stopped, item != nil else { return }
        auto.applied(step, nowMs: env.clock.now())
        quality = step.to
        autoNoticePending = !step.up
        Log.player.notice("Automatic: \(step.up ? "up" : "down", privacy: .public) to \(step.to.id, privacy: .public)")
        publishChoices()
        restart(at: livePosition(), alongside: true)
    }

    /// Automatic is chosen and watches.
    private var automatic: Bool { picked.automatic && auto.active }

    /// What `choice` plays: Automatic starts afresh for the file (at the
    /// original, or at most at `start`'s ceiling); every other quality
    /// plays as itself.
    private func playedFor(_ choice: QualityPreset, start: StartCeiling = .device) -> QualityPreset {
        guard choice.automatic, let file else {
            auto.stop()
            return choice.automatic ? Qualities.original : choice
        }
        let described = AutoFile(offered: Qualities.forFile(file), originalKbps: Qualities.fileKbps(file),
                                 lines: Qualities.linesClassOf(file), cap: Qualities.closest(file))
        return auto.begin(described, nowMs: env.clock.now(), start: start)
    }

    /// Tells Automatic what the original plays at in `info`: the file, or the server's conversion of it.
    private func syncAutoOriginal(_ info: PlaybackInfo) {
        guard automatic, quality.original else { return }
        let converted = info.method == .transcode
        auto.originalPlaysAt(converted ? serverQuality(info)?.maxBitrateKbps : Qualities.fileKbps(file),
                             converted: converted)
    }

    /// The quality the server converts the original at in `info`; `nil` when it doesn't, or plays a quality asked for.
    private func serverQuality(_ info: PlaybackInfo?) -> QualityPreset? {
        guard quality.original, let id = info?.autoQuality else { return nil }
        let preset = Qualities.byId(id)
        return preset.original || preset.automatic ? nil : preset
    }

    /// What plays in `info`: the quality, or the original's conversion at the server's quality.
    private func playingPreset(_ info: PlaybackInfo?) -> QualityPreset { serverQuality(info) ?? quality }

    /// `preset`'s name for the file playing: one taller than the file goes by the file's lines ("8 Mbps 720p").
    private func label(_ preset: QualityPreset) -> String {
        Qualities.label(preset, fileLines: Qualities.linesClassOf(file))
    }

    /// Why it plays lower when the player chose it: Automatic's lowering, else a fallback's reason.
    private func noteNow() -> String? {
        if automatic, let lowered = auto.loweredFor { return PlayerTexts.lowered(lowered) }
        return recovery.fallbackReason.map(PlayerTexts.fallback)
    }

    /// The Quality menu as chosen now, and what plays.
    private func publishChoices() {
        if localFile != nil {
            state.qualities = [MenuChoice(id: QualityPreset.originalId, label: PlayerTexts.downloaded, selected: true)]
            state.quality = PlayerTexts.downloaded
            state.qualityNote = nil
            return
        }
        let converted = serverQuality(session?.info)
        let playing = label(converted ?? quality)
        let note = noteNow()
        let fileLine = file.map { f in
            [Words.resolution(width: f.width ?? f.video?.width, height: f.height ?? f.video?.height) ?? "",
             Words.bitrate(f.bitrate)].filter { !$0.isEmpty }.joined(separator: " · ")
        }
        let lowered = automatic && (converted != nil || !quality.original)
        state.qualities = Qualities.offered(file, originalOnly: originalOnly).map { preset in
            let detail: String? = if preset.automatic {
                lowered ? [PlayerTexts.now(playing), note].compactMap { $0 }.joined(separator: " · ")
                    : PlayerTexts.automaticHint
            } else if preset.original {
                fileLine.flatMap { $0.isEmpty ? nil : $0 }
            } else {
                nil
            }
            let name = preset.automatic && picked.automatic ? PlayerTexts.automatic(playing) : label(preset)
            return MenuChoice(id: preset.id, label: name, detail: detail, selected: preset.id == picked.id)
        }
        state.quality = automatic ? PlayerTexts.automatic(playing) : label(quality)
        state.qualityNote = note
    }

    /// AVPlayer's largest stream size: the player's for Automatic, none for a quality picked.
    private func applyMaximumResolution() {
        let (width, height) = automatic ? viewPixels : (0, 0)
        engine?.setMaximumResolution(width: width, height: height)
    }

    /// A remux whose time runs on with no picture for 5 s plays a video
    /// AVPlayer opened but can't show: a transcode, once.
    private func checkPicture(_ sample: EngineSample, _ session: ServerPlaybackSession) {
        guard mediaShown, !pictureSeen, session.info.method == .remux, file?.video != nil, sample.playing else { return }
        let picture = sample.videoFrames.map { $0 > 0 } ?? (sample.presentationWidth > 0)
        if picture {
            pictureSeen = true
            noPictureFrom = nil
            return
        }
        guard let from = noPictureFrom else {
            noPictureFrom = sample.positionMs
            return
        }
        if sample.positionMs - from >= Self.noPictureMs, let action = recovery.onNoVideo(method: .remux) {
            Log.player.notice("no picture from the remux: asking for a conversion")
            act(action, starving: false)
        }
    }

    private func report(_ state: ProgressState) {
        session?.progress(positionMs: livePosition(), state: state)
    }

    // MARK: The screen

    /// What the device plays changed (the Mac's window moved to another
    /// screen): the next sessions ask with it, and an HDR video whose
    /// dynamic ranges changed (HDR to SDR, or back) starts a new session
    /// where it is, beside the one playing, as a quality change does.
    private func capsChanged(_ report: ClientCaps) {
        guard !closed, !stopped, let before = caps else { return }
        caps = report
        guard (before.hdrTypes ?? []) != (report.hdrTypes ?? []), let video = file?.video,
              video.hdr == true || video.dynamicRange.map({ $0 != .sdr }) == true,
              item != nil, session != nil || sessionTask != nil
        else { return }
        Log.player.notice("the screen shows HDR differently: a new session for it")
        restart(at: livePosition(), alongside: true)
    }

    private func livePosition() -> Int {
        guard mediaShown, session != nil, !ended, let engine else { return lastPositionMs }
        return engine.sample().positionMs
    }

    private func setPhase(_ phase: PlayerState.Phase) {
        if case .failed = state.phase { return }
        if state.phase != phase { state.phase = phase }
    }

    private func fail(_ message: String, canRetry: Bool) {
        state.phase = .failed(message: message, canRetry: canRetry)
    }

    /// A new session the server didn't answer, after one played: asked for
    /// again later (`tick`) while the server has been out of reach for less
    /// than 90 s. False when the playback should fail now.
    private func reconnectLater(after error: any Error, at atMs: Int) -> Bool {
        guard everLoaded, !closed, !stopped, Self.outOfReach(error) else { return false }
        let now = env.clock.now()
        let since = outOfReachSince ?? now
        guard now - since < Self.outOfReachMs else {
            outOfReachSince = nil
            reconnectTries = 0
            return false
        }
        if outOfReachSince == nil { state.notice = PlayerTexts.reconnecting }
        outOfReachSince = since
        reconnectTries += 1
        let wait = min(Self.reconnectFirstMs << Int64(min(reconnectTries - 1, 10)), Self.reconnectMaxMs)
        reconnectAt = now + wait
        reconnectFromMs = atMs
        return true
    }

    /// The server is out of reach: no answer came, or a gateway in front of
    /// it says it can't reach it (`502`, `504`). The server's own `503`
    /// (no conversion free) is an answer.
    static func outOfReach(_ error: any Error) -> Bool {
        if LateReports.unreachable(error) { return true }
        switch error as? PleyError {
        case .api(let status, _, _), .unreadable(let status): return status == 502 || status == 504
        default: return false
        }
    }

    private func failWith(_ error: any Error) {
        if case .sessionStopped(let message)? = error as? PleyError {
            stopByServer(message)
            return
        }
        let words = (error as? any LocalizedError)?.errorDescription ?? localized("something went wrong")
        let canRetry: Bool = switch error as? PleyError {
        case .api(let status, _, _): !(status == 403 || status == 404)
        case .signedOut, .insufficientScope: false
        default: true
        }
        fail(Self.sentence(words), canRetry: canRetry)
    }

    /// The app's lower-case texts as a sentence, the capital the language
    /// shown's: Turkish writes "i" as "İ". Chinese and Japanese end with "。".
    static func sentence(_ text: String, locale: Locale = ShownLanguage.locale) -> String {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let first = trimmed.first else { return trimmed }
        return Language.fullStop(String(first).uppercased(with: locale) + trimmed.dropFirst())
    }
}

/// One playback, told apart from another by identity (the player screens are presented with it).
extension PlaybackController: Identifiable {}
