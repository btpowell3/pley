import Combine
import Foundation
import PleyCaps
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork

/// Why music stopped playing, as Now Playing says it (Android's words).
public enum MusicError: Equatable, Sendable {
    /// Nobody is signed in (any more).
    case signedOut
    /// The server couldn't be reached.
    case offline
    /// The server couldn't play the track, nor convert it.
    case unplayable
    /// The server stopped the playback (an administrator, or the profile elsewhere).
    case stopped

    public var text: String {
        switch self {
        case .signedOut: localized("Sign in again to play.")
        case .offline: localized("Can't reach the server.")
        case .unplayable: localized("This track can't be played.")
        case .stopped: localized("Playback was stopped by the server.")
        }
    }
}

/// What music plays now, for the mini player, Now Playing and the system's
/// Now Playing. It changes with the track, the queue and playing, never with
/// the position, which is `MusicPlayback.progress`'s.
public struct MusicState: Equatable, Sendable {
    /// The track playing; `nil` when nothing does (the queue is empty).
    public var track: ItemSummary?
    /// The track's artist, else the album's; a book's authors.
    public var artist: String? {
        if let book {
            let names = Words.names(book.authors ?? [])
            return names.isEmpty ? nil : names
        }
        return track?.grandparentTitle.flatMap { $0.isEmpty ? nil : $0 }
    }
    /// The album; a book's title.
    public var album: String? {
        if let book { return book.title.isEmpty ? nil : book.title }
        return track?.parentTitle.flatMap { $0.isEmpty ? nil : $0 }
    }
    public var albumId: Int? { track?.parentId }
    public var artistId: Int? { track?.grandparentId }
    /// The album art's path on the server: the track's own picture, else its album's poster.
    public var artPath: String? { track.flatMap(MusicState.artPath) }
    /// The track's length: the media's once known, else the server's; 0 when neither says.
    public var durationMs = 0
    /// Meant to play: Play/Pause shows Pause.
    public var playing = false
    /// Waiting for the server or the network before it plays.
    public var loading = false
    /// The queue played to its end: Play starts its last track again.
    public var ended = false
    /// Why it doesn't play; `nil` while it does.
    public var error: MusicError?
    /// The queue in the order it plays.
    public var queue: [ItemSummary] = []
    /// The current track's place in `queue`.
    public var index = 0
    public var shuffle = false
    /// The audiobook whose parts `queue` holds, in order; `nil` for music.
    public var book: ItemSummary?
    /// The chapters of the part playing (an .m4b's), by start; empty without.
    public var chapters: [Chapter] = []
    /// What it plays at: a book's speed, else 1.
    public var speed: Double = 1
    /// The chapter playing, by its place in `chapters`; `nil` without
    /// chapters. Crossing into the next one changes the state, so the
    /// system's Now Playing shows it.
    public var chapter: Int?

    public init() {}

    public var isBook: Bool { book != nil }

    /// The chapter at `positionMs` of the part, by its place in `chapters`; `nil` without chapters.
    public func chapterIndex(at positionMs: Int) -> Int? { Self.chapter(chapters, at: positionMs) }

    /// The chapter of `chapters` at `positionMs`: the last one started by then, else the first.
    public static func chapter(_ chapters: [Chapter], at positionMs: Int) -> Int? {
        guard !chapters.isEmpty else { return nil }
        return chapters.lastIndex { $0.startMs <= positionMs } ?? 0
    }

    /// Where chapter `index` ends: the next one's start, else its own end, else the part's.
    public func chapterEnd(_ index: Int) -> Int {
        guard chapters.indices.contains(index) else { return durationMs }
        if index + 1 < chapters.count { return chapters[index + 1].startMs }
        let end = chapters[index].endMs
        return end > chapters[index].startMs ? (durationMs > 0 ? min(end, durationMs) : end) : durationMs
    }

    /// Whether there is a queue: the mini player and Apple TV's Now Playing tab show.
    public var active: Bool { track != nil }
    public var hasNext: Bool { index + 1 < queue.count }
    /// What plays after the current track, with each one's place in the queue.
    public var upNext: [(position: Int, track: ItemSummary)] {
        hasNext ? (index + 1..<queue.count).map { ($0, queue[$0]) } : []
    }

    /// The art's path for `track`: its own picture, else its album's poster.
    public static func artPath(_ track: ItemSummary) -> String? {
        if let poster = track.posterUrl, !poster.isEmpty { return poster }
        return track.parentId.map { "/api/items/\($0)/images/poster" }
    }

    /// Equal by everything shown: the tuple list `upNext` is worked out.
    public static func == (a: MusicState, b: MusicState) -> Bool {
        a.track == b.track && a.durationMs == b.durationMs && a.playing == b.playing && a.loading == b.loading
            && a.ended == b.ended && a.error == b.error && a.queue == b.queue && a.index == b.index
            && a.shuffle == b.shuffle && a.book == b.book && a.chapters == b.chapters && a.speed == b.speed
            && a.chapter == b.chapter
    }
}

/// Where the track is, apart from `MusicState` so that only what draws
/// the time (a scrubber, a progress line) follows it, twice a second.
@MainActor
public final class MusicProgress: ObservableObject {
    @Published public internal(set) var positionMs = 0
    @Published public internal(set) var durationMs = 0

    public init() {}

    /// How far along, 0 to 1.
    public var fraction: Double {
        durationMs > 0 ? min(max(Double(positionMs) / Double(durationMs), 0), 1) : 0
    }
}

/// What music plays with: the server signed in to now, what the device
/// plays, music's own client id, the report queue, the late reports, a
/// clock and the output.
@MainActor
public struct MusicEnvironment {
    /// The API of the server and profile signed in to now; throws when there is none.
    public var api: @MainActor () async throws -> PleyAPI
    /// What this device plays, for the server's choice of direct play or a conversion.
    public var caps: @MainActor () async -> ClientCaps
    /// Music's own player id: a video starting doesn't end music's session, nor the other way round.
    public var clientId: String
    public var reporter: SessionReporter
    /// The queue of reports that couldn't reach this server and profile.
    public var late: @MainActor () async -> LateReports?
    public var clock: any PlayerClock
    /// Makes the output, the first time music plays.
    public var outputs: @MainActor () -> any MusicOutput
    /// A random number below its argument, for shuffling.
    public var random: @Sendable (Int) -> Int
    /// What the profile's remotes call this device; `nil`: the server names it from the User-Agent.
    public var deviceName: String?
    /// The chapters of a book's part (its file's, `GET /api/items/{id}`, else its download's details).
    public var chapters: @MainActor (Int) async -> [Chapter]
    /// The signed-in profile's downloads: a book's part downloaded plays from the device.
    public var local: @MainActor () -> (any LocalMedia)?
    /// Told how long a book played, in milliseconds of the clock (not of the
    /// book: at 2× an hour of it is 30 minutes), for the profile's listening time.
    public var listened: @MainActor (Int) -> Void

    public init(api: @escaping @MainActor () async throws -> PleyAPI, caps: @escaping @MainActor () async -> ClientCaps,
                clientId: String, reporter: SessionReporter, late: @escaping @MainActor () async -> LateReports? = { nil },
                clock: any PlayerClock = SystemPlayerClock(),
                outputs: @escaping @MainActor () -> any MusicOutput = { AVMusicOutput() },
                random: @escaping @Sendable (Int) -> Int = { Int.random(in: 0..<$0) }, deviceName: String? = nil,
                chapters: @escaping @MainActor (Int) async -> [Chapter] = { _ in [] },
                local: @escaping @MainActor () -> (any LocalMedia)? = { nil },
                listened: @escaping @MainActor (Int) -> Void = { _ in }) {
        self.api = api
        self.listened = listened
        self.chapters = chapters
        self.local = local
        self.deviceName = deviceName
        self.caps = caps
        self.clientId = clientId
        self.reporter = reporter
        self.late = late
        self.clock = clock
        self.outputs = outputs
        self.random = random
    }
}

/// Music's queue and the server's side of it, a port of the Android app's
/// `MusicPlayback` (the web's AudioPlayer.tsx):
///
/// - **A session per track** (`POST /api/playback`, `mode: auto`, keyed
///   URLs), the one before ended first (`stopped`, then `DELETE`, waiting
///   2 s at most) so a conversion never waits on the last one.
/// - **Reports**: progress every 10 s while playing and at a pause; at a
///   track's end, `stopped` at its length and `DELETE`, then the next track.
///   Reports that can't go out wait in `LateReports`.
/// - **Failures**: a track the device can't decode is asked for again as a
///   conversion; an expired session (after a long pause) starts again where
///   it was, three times at most; `session_stopped` stops the music and
///   says so, and Play starts the track again.
/// - **Previous** restarts a track that has played more than 3 s.
/// - **The profile's remotes** (`obey`): play, pause, seek, skip, next and
///   previous, for the track playing now, reported at once.
///
/// It lives as long as the app (`AppModel.music`), so it plays on with no
/// screen open, in the background too.
///
/// **Audiobooks** play here too (`play(book:)`), as on Android: the book's
/// parts are the queue, in order, never shuffled, from where the profile
/// is in it. A book plays at the books' speed (`setSpeed`; music always
/// as recorded); next and previous go from chapter to chapter in a part
/// with chapters (previous back to the chapter's start after its first
/// 3 s), then from part to part; back 15 s and forward 30 s skip. A part
/// downloaded plays from the device, reported without a session.
@MainActor
public final class MusicPlayback: ObservableObject {
    /// A book's skips, in seconds.
    public static let bookBack = 15
    public static let bookForward = 30
    /// The speeds a book plays at, as on the web.
    public static let speeds: [Double] = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]
    /// Progress reports while playing, as on the web.
    public static let progressEveryMs: Int64 = 10_000
    /// How often a paused track says so: the server counts a player it
    /// hasn't heard from in 90 s as gone, and remotes drop it.
    public static let pausedEveryMs: Int64 = 30_000
    /// The remote's commands music obeys.
    public static let controls: [Control] = [.play, .pause, .seek, .skip, .next, .previous]
    /// New sessions asked in a row for one track before it counts as failed.
    public static let maxRecreates = 3
    /// The longest a new track waits for the last one's reports.
    public static let flushMs: Int64 = 2_000

    @Published public private(set) var state = MusicState()
    /// Where the track is, for what draws the time.
    public let progress = MusicProgress()
    /// Hears every change of `state` once it is published (the app's Now Playing).
    public var onChange: (@MainActor (MusicState) -> Void)?

    private let env: MusicEnvironment
    private var queue: MusicQueue
    private var out: (any MusicOutput)?
    private var outEvents: Task<Void, Never>?
    /// The session of the track playing; `nil` between tracks.
    public private(set) var session: ServerPlaybackSession?
    private var loadTask: Task<Void, Never>?
    private var ticker: Task<Void, Never>?
    /// When `paused` was last reported, for `pausedEveryMs`.
    private var pausedReportAt: Int64 = 0
    /// Counts the tracks asked for, so only the latest one's answer loads.
    private var generation = 0
    /// The mode asked for after direct play failed to decode the track.
    private var fallback: PlaybackMode?
    /// New sessions asked for the current track since it last played.
    private var recreates = 0
    private var moving = false {
        didSet { countListening() }
    }
    /// Since when a book's sound has moved, not yet told to `env.listened`.
    private var listeningSince: Int64?
    private var loading = false
    private var ended = false
    private var error: MusicError?
    /// A report answered `404`: the next play starts a new session where it was.
    private var expired = false
    /// The book playing; `nil` for music.
    private var book: ItemSummary?
    /// The books' speed, kept while music plays.
    public private(set) var bookSpeed: Double = 1
    private var chapters: [Chapter] = []
    /// The part `chapters` are of.
    private var chaptersOf: Int?
    private var chapterTask: Task<Void, Never>?

    public init(environment: MusicEnvironment) {
        env = environment
        queue = MusicQueue(random: environment.random)
    }

    /// Whether anything is queued.
    public var active: Bool { !queue.isEmpty }
    /// The output's place moved to `ms` (twice a second while it plays):
    /// the state follows when the media's length is learned, or when the
    /// place crosses into another chapter.
    func timeChanged(_ ms: Int, durationMs duration: Int) {
        guard !ended else { return }
        progress.positionMs = ms
        let crossed = book != nil && !chapters.isEmpty && MusicState.chapter(chapters, at: ms) != state.chapter
        if crossed || (duration > 0 && duration != state.durationMs) { publish() }
    }

    /// The session of the track playing, by id, for the server's events.
    public var sessionId: String? { session?.id }

    /// Where the track is now.
    public var positionMs: Int {
        guard let out else { return 0 }
        return ended ? state.durationMs : out.positionMs
    }

    // MARK: Commands

    /// Plays `tracks` from `start`; with `shuffle`, in a random order that starts with that track.
    public func play(tracks: [ItemSummary], start: Int = 0, shuffle: Bool = false) {
        guard !tracks.isEmpty else { return }
        setBook(nil)
        queue.start(tracks, at: start, shuffle: shuffle)
        startTrack(at: 0)
    }

    /// Plays `book`'s `parts` (in their order) from the one at `start`, `atMs` into it.
    public func play(book: ItemSummary, parts: [ItemSummary], start: Int = 0, atMs: Int = 0) {
        guard !parts.isEmpty else { return }
        setBook(book)
        queue.start(parts, at: parts.indices.contains(start) ? start : 0, shuffle: false)
        startTrack(at: max(atMs, 0))
    }

    /// The books' speed (a device's own, kept by the app), clamped to `speeds`' range.
    public func setSpeed(_ speed: Double) {
        let clamped = min(max(speed, Self.speeds.first!), Self.speeds.last!)
        guard clamped != bookSpeed else { return }
        bookSpeed = clamped
        if book != nil { out?.setSpeed(clamped) }
        publish()
    }

    /// Forward (positive) or back by `seconds`, within the part.
    public func skip(seconds: Int) {
        let end = state.durationMs > 0 ? state.durationMs : Int.max
        seek(toMs: min(max(positionMs + seconds * 1000, 0), end))
    }

    /// The start of chapter `index` of the part playing.
    public func jumpToChapter(_ index: Int) {
        guard chapters.indices.contains(index) else { return }
        seek(toMs: chapters[index].startMs)
    }

    /// Plays; after the queue's end or a failure, starts the current track again.
    public func play() {
        guard !queue.isEmpty else { return }
        if ended {
            startTrack(at: 0)
        } else if error != nil || expired || session == nil && loadTask == nil {
            startTrack(at: lastPosition, sameTrack: true, play: true)
        } else {
            output().play()
        }
    }

    public func pause() {
        out?.pause()
    }

    public func toggle() {
        if let out, out.playWhenReady, !ended, error == nil { pause() } else { play() }
    }

    /// The next track; in a book, the next chapter, else the next part.
    public func next() {
        // Before the first chapter starts (an opening the chapters skip), that chapter is next.
        if seekable, let first = chapters.first, positionMs < first.startMs {
            jumpToChapter(0)
            return
        }
        if seekable, let at = state.chapterIndex(at: positionMs), at + 1 < chapters.count {
            jumpToChapter(at + 1)
            return
        }
        if queue.next() { startTrack(at: 0) }
    }

    /// Back to the start of the track, or the track before when it has played 3 s or less;
    /// in a book with chapters, by chapter the same way, then to the part before.
    public func previous() {
        if seekable, let at = state.chapterIndex(at: positionMs) {
            let into = positionMs - chapters[at].startMs
            if into > MusicQueue.restartAfterMs {
                jumpToChapter(at)
                return
            }
            if at > 0 {
                jumpToChapter(at - 1)
                return
            }
        }
        switch queue.previous(positionMs: out?.positionMs ?? 0) {
        case .moved:
            startTrack(at: 0)
        case .restart:
            if out == nil || session == nil || ended || error != nil {
                startTrack(at: 0, sameTrack: !ended)
            } else {
                out?.seek(toMs: 0)
                progress.positionMs = 0
            }
        }
    }

    public func seek(toMs positionMs: Int) {
        guard !ended, session != nil else { return }
        let target = max(positionMs, 0)
        out?.seek(toMs: target)
        progress.positionMs = target
        // Into another chapter: the state, and the system's Now Playing, follow.
        if book != nil { publish() }
    }

    /// Plays the queue's track at `position`.
    public func jump(to position: Int) {
        if queue.jump(to: position) { startTrack(at: 0) }
    }

    public func setShuffle(_ shuffle: Bool) {
        // A book's parts play in their order.
        guard book == nil else { return }
        queue.setShuffle(shuffle)
        publish()
    }

    /// A video or Live TV starts: the music waits where it was.
    public func pauseForVideo() {
        out?.pause()
    }

    /// The system's audio was taken (a call, an alarm): music pauses.
    public func interrupted() {
        out?.pause()
    }

    /// A command from the profile's remote on another device, for session
    /// `sessionId` (`player_command`): acted on only when it is the track
    /// playing now, as this device's own buttons would, then reported at
    /// once, so the remote sees it. A seek stops at the start and the end,
    /// a skip counts from where the track is, and next at the queue's end
    /// moves nothing. A new track tells the server as its session starts.
    public func obey(_ command: PlayerCommand, for sessionId: String) {
        guard let session, session.id == sessionId, !ended, error == nil else { return }
        switch command.command {
        case .play:
            // Playing already: said again, so a remote a little behind settles.
            if !state.playing { play() }
            session.progress(positionMs: lastPosition, state: .playing)
        case .pause:
            // A pause reports by itself; paused already, it is said again.
            if state.playing { pause() } else { session.progress(positionMs: lastPosition, state: .paused) }
        case .seek, .skip:
            let target = command.command == .seek ? command.positionMs : command.offsetMs.map { positionMs + $0 }
            guard let target else { return }
            let end = state.durationMs > 0 ? state.durationMs : Int.max
            let at = min(max(target, 0), end)
            seek(toMs: at)
            session.progress(positionMs: at, state: state.playing ? .playing : .paused)
        case .next, .previous:
            if command.command == .next { next() } else { previous() }
            // Still this track (another chapter, its start, or the queue's end):
            // the same session, reported where it now is.
            if self.session === session {
                session.progress(positionMs: progress.positionMs, state: state.playing ? .playing : .paused)
            }
        default:
            break
        }
    }

    /// The server stopped this track's session (`session_stopped`, or a
    /// report's `410`): the music stops and says so. Play starts the track again.
    public func stoppedByServer() {
        guard let session else { return }
        self.session = nil
        session.stoppedByServer(positionMs: lastPosition)
        loadTask?.cancel()
        loadTask = nil
        out?.pause()
        fail(.stopped)
    }

    /// Ends the session, lets go of the output and forgets the queue
    /// (signing out, another profile).
    public func stop() {
        generation += 1
        loadTask?.cancel()
        loadTask = nil
        stopTicker()
        endSession()
        outEvents?.cancel()
        outEvents = nil
        out?.release()
        out = nil
        queue.clear()
        setBook(nil)
        fallback = nil
        recreates = 0
        moving = false
        loading = false
        ended = false
        error = nil
        expired = false
        progress.positionMs = 0
        progress.durationMs = 0
        publish()
    }

    /// Sends what the 10 s ticker sends (the tests' ticker): `playing` while
    /// the sound moves, and `paused` while paused once `pausedEveryMs` has
    /// gone by since the last.
    func reportProgress() {
        countListening()
        guard let session, !ended, error == nil else { return }
        if moving {
            session.progress(positionMs: lastPosition, state: .playing)
        } else if out?.playWhenReady == false, env.clock.now() - pausedReportAt >= Self.pausedEveryMs {
            reportPaused(session)
        }
    }

    private func reportPaused(_ session: ServerPlaybackSession) {
        pausedReportAt = env.clock.now()
        session.progress(positionMs: lastPosition, state: .paused)
    }

    // MARK: Inside

    /// Tells `env.listened` how long the book played since it was last
    /// told, and starts again from now while a book's sound moves.
    private func countListening() {
        let now = env.clock.now()
        if let since = listeningSince, now > since { env.listened(Int(now - since)) }
        listeningSince = moving && book != nil ? now : nil
    }

    private var lastPosition: Int { max(out?.positionMs ?? 0, 0) }

    /// A part with chapters that can move now.
    private var seekable: Bool { book != nil && !chapters.isEmpty && session != nil && !ended && error == nil }

    /// What plays is `book` (`nil`: music): its chapters go, and the output takes its speed.
    private func setBook(_ book: ItemSummary?) {
        countListening()
        self.book = book
        countListening()
        chapterTask?.cancel()
        chapterTask = nil
        chapters = []
        chaptersOf = nil
        out?.setSpeed(book == nil ? 1 : bookSpeed)
    }

    /// Reads the chapters of `part`, the book's part about to play, unless they are read.
    private func readChapters(_ part: ItemSummary) {
        guard book != nil, chaptersOf != part.id else { return }
        chapterTask?.cancel()
        chapters = []
        chaptersOf = part.id
        let id = part.id
        let read = env.chapters
        chapterTask = Task { [weak self] in
            let found = await read(id)
            guard let self, !Task.isCancelled, self.chaptersOf == id else { return }
            self.chapters = found.filter { $0.endMs <= 0 || $0.endMs > $0.startMs }.sorted { $0.startMs < $1.startMs }
            self.publish()
        }
    }

    /// The output, made the first time music plays.
    private func output() -> any MusicOutput {
        if let out { return out }
        let made = env.outputs()
        out = made
        made.setSpeed(book == nil ? 1 : bookSpeed)
        if let avOutput = made as? AVMusicOutput {
            avOutput.onTime = { [weak self] ms in
                self?.timeChanged(ms, durationMs: avOutput.durationMs)
            }
        }
        let events = made.events
        outEvents = Task { [weak self] in
            for await event in events { self?.heard(event) }
        }
        return made
    }

    /// Plays the current track from `atMs` in a new session, ending the one
    /// before. `sameTrack` keeps the conversion fallback and the count of
    /// sessions asked for: it is the same track, asked again.
    private func startTrack(at atMs: Int, sameTrack: Bool = false, play: Bool? = nil) {
        guard let track = queue.current else { return }
        if !sameTrack {
            fallback = nil
            recreates = 0
        }
        let wantPlay = play ?? (!sameTrack || error != nil || (out?.playWhenReady ?? true))
        generation += 1
        let asked = generation
        loadTask?.cancel()
        stopTicker()
        endSession()
        let output = output()
        if !sameTrack { output.stop() }
        ended = false
        error = nil
        expired = false
        loading = true
        moving = false
        progress.positionMs = atMs
        progress.durationMs = track.durationMs ?? 0
        readChapters(track)
        publish()
        let env = env
        let mode = fallback ?? .auto
        // A book's part downloaded plays from the device, unless it couldn't (then the server converts it).
        let downloaded = book != nil && fallback == nil ? env.local().flatMap { local in
            local.part(track.id).map { (local, $0) }
        } : nil
        loadTask = Task { [weak self] in
            // The session before goes first (stopped, then DELETE): the server's conversions.
            await env.reporter.flush(timeoutMs: Self.flushMs, clock: env.clock)
            do {
                let api = try await env.api()
                let late = await env.late()
                if let (local, part) = downloaded {
                    let duration = part.durationMs ?? track.durationMs
                    let id = track.id
                    let started = ServerPlaybackSession.local(
                        api: api, itemId: id, fileId: part.fileId, url: part.file.url, durationMs: duration ?? 0,
                        reporter: env.reporter, late: late,
                        played: { [weak local] in local?.played(id, positionMs: $0, durationMs: duration) })
                    guard let self, asked == self.generation, !Task.isCancelled else { return }
                    self.loaded(started, url: part.file.url, at: atMs, play: wantPlay)
                    return
                }
                let caps = await env.caps()
                let request = PlaybackRequest(itemId: track.id, startMs: atMs > 0 ? atMs : nil, mode: mode,
                                              clientId: env.clientId, keyedUrls: true, controls: Self.controls,
                                              deviceName: env.deviceName, caps: caps)
                let started = try await ServerPlaybackSession.start(api: api, request: request,
                                                                    reporter: env.reporter, late: late)
                guard let self, asked == self.generation, !Task.isCancelled else {
                    started.discard()
                    return
                }
                let url: URL
                do {
                    url = try await api.mediaURL(started.info.url)
                } catch {
                    started.discard()
                    throw error
                }
                guard asked == self.generation, !Task.isCancelled else {
                    started.discard()
                    return
                }
                self.loaded(started, url: url, at: atMs, play: wantPlay)
            } catch is CancellationError {
            } catch {
                guard let self, asked == self.generation else { return }
                self.loadTask = nil
                self.fail(Self.errorOf(error))
            }
        }
    }

    private func loaded(_ started: ServerPlaybackSession, url: URL, at atMs: Int, play: Bool) {
        loadTask = nil
        session = started
        started.onAnswer = { [weak self, weak started] answer in
            guard let self, let started, self.session === started else { return }
            switch answer {
            case .stopped: self.stoppedByServer()
            case .expired: self.expired = true
            }
        }
        if started.info.durationMs > 0 { progress.durationMs = started.info.durationMs }
        out?.load(url: url, startMs: atMs, play: play)
        publish()
    }

    /// Ends the current track's session at the output's position.
    private func endSession() {
        guard let session else { return }
        self.session = nil
        session.end(positionMs: lastPosition)
    }

    private func fail(_ why: MusicError) {
        loading = false
        moving = false
        error = why
        stopTicker()
        publish()
    }

    private func startTicker() {
        guard ticker == nil else { return }
        let clock = env.clock
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                do { try await clock.sleep(ms: Self.progressEveryMs) } catch { return }
                self?.reportProgress()
            }
        }
    }

    private func stopTicker() {
        ticker?.cancel()
        ticker = nil
    }

    private func heard(_ event: MusicOutputEvent) {
        switch event {
        case .playing(let playing):
            guard moving != playing else { return }
            moving = playing
            if playing {
                loading = false
                recreates = 0
                startTicker()
            }
            // Stopping, the ticker keeps going: paused, it says so every 30 s.
            publish()
        case .buffering(let buffering):
            guard loading != buffering, session != nil else { return }
            loading = buffering
            publish()
        case .playWhenReady(let play):
            if !play, !ended, let session {
                reportPaused(session)
                startTicker()
            }
            publish()
        case .ended:
            trackEnded()
        case .failed(let failure):
            failed(failure)
        }
    }

    private func trackEnded() {
        let finished = session
        session = nil
        stopTicker()
        let length = (finished?.info.durationMs).flatMap { $0 > 0 ? $0 : nil } ?? max(out?.durationMs ?? 0, lastPosition)
        finished?.end(positionMs: length)
        if queue.next() {
            startTrack(at: 0)
        } else {
            ended = true
            moving = false
            loading = false
            progress.positionMs = progress.durationMs
            publish()
        }
    }

    private func failed(_ failure: MusicOutputError) {
        let direct = session?.info.method == .direct
        switch failure {
        case .stopped:
            stoppedByServer()
        case .decode where direct && fallback == nil:
            fallback = .transcode
            startTrack(at: lastPosition, sameTrack: true)
        case .gone where recreates < Self.maxRecreates, .network where recreates < Self.maxRecreates:
            recreates += 1
            startTrack(at: lastPosition, sameTrack: true)
        default:
            endSession()
            fail(failure == .network ? .offline : .unplayable)
        }
    }

    private func publish() {
        var next = MusicState()
        next.track = queue.current
        next.queue = queue.tracks
        next.index = queue.index
        next.shuffle = queue.shuffle
        next.book = book
        next.chapters = chapters
        next.speed = book == nil ? 1 : bookSpeed
        next.chapter = book == nil ? nil : MusicState.chapter(chapters, at: progress.positionMs)
        let media = out?.durationMs ?? 0
        next.durationMs = media > 0 ? media : progress.durationMs > 0 ? progress.durationMs : queue.current?.durationMs ?? 0
        if progress.durationMs != next.durationMs { progress.durationMs = next.durationMs }
        next.playing = (out?.playWhenReady ?? false) && !ended && error == nil
        next.loading = loading && error == nil
        next.ended = ended
        next.error = error
        guard next != state else { return }
        state = next
        onChange?(next)
    }

    /// Why starting a track failed, as music says it.
    static func errorOf(_ error: any Error) -> MusicError {
        if LateReports.unreachable(error) { return .offline }
        switch error as? PleyError {
        case .signedOut, .insufficientScope, .api(401, _, _): return .signedOut
        case .sessionStopped: return .stopped
        default: return .unplayable
        }
    }
}
