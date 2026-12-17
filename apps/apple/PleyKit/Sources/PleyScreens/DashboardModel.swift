import Foundation
import PleyModel
import PleyNetwork

/// A play of everyone's history, as its row shows it, with who played it.
public struct DashboardPlay: Identifiable, Hashable, Sendable {
    public var id: Int { row.entryId }
    public let row: HistoryRow
    public let user: String
}

/// The dashboard's live numbers stopped updating: reading them again fails
/// (`error`, the last), and what shows is from `since` (unix seconds), the
/// oldest of them read last.
public struct DashboardStale: Equatable, Sendable {
    public let since: Int
    public let error: String
}

/// The dashboard (the web's Settings → Dashboard, Android's Manage server
/// → Dashboard): what plays and the libraries' work, the machine's load
/// and the transcoder's jobs, read again on the web's timers while the page
/// shows (`keepFresh`); the server, its storage and everyone's plays, read
/// when it opens. An administrator stops someone's playback (with a message
/// for their screen), removes a play and cleans up storage. Backups stay in
/// the web app, whose routes apps can't reach.
@MainActor
public final class DashboardModel: AdminModel {
    /// The web's timers, in ms.
    public static let activityMs = 5_000
    public static let transcoderMs = 2_500
    public static let resourcesMs = 2_000
    /// Plays a page of the history shows, as the web's dashboard.
    public static let historyPage = 10
    /// Most plays the server answers in one page: it cuts `limit` to this.
    public static let historyMax = 200
    /// Samples kept, as the server keeps them: five minutes of them.
    public static let resourceSamples = 150

    @Published public internal(set) var system: AdminLoad<SystemInfo> = .loading
    @Published public internal(set) var storage: AdminLoad<StorageUsage> = .loading
    @Published public internal(set) var history: AdminLoad<HistoryPage> = .loading
    /// Everyone's sessions, the libraries' scans and the work that waits.
    @Published public internal(set) var activity: AdminLoad<DashboardActivity> = .loading
    /// When `activity` came, by `clockMs`: what playing sessions' time moves on from.
    @Published public private(set) var activityAtMs = 0
    @Published public internal(set) var transcoder: AdminLoad<TranscoderStatus> = .loading
    /// The processors, memory and network over the last five minutes.
    @Published public internal(set) var resources: AdminLoad<SystemResources> = .loading
    /// The live numbers shown stopped updating, and since when: `nil` while they update.
    @Published public private(set) var stale: DashboardStale?
    @Published public private(set) var loadingMore = false
    /// The plays being removed, whose buttons wait.
    @Published public private(set) var removing: Set<Int> = []
    @Published public private(set) var plays: [DashboardPlay] = []

    /// The steady clock playing sessions move on by, in ms.
    public let clockMs: () -> Int
    private let nowSeconds: () -> Int
    /// How many plays the history shows: what reading it again asks for.
    private var playsShown = historyPage
    /// When each live read last had an answer (seconds), and those failing since.
    private var answeredAt: [String: Int] = [:]
    private var failing: Set<String> = []

    public init(app: AppModel, nowSeconds: @escaping () -> Int = { Int(Date().timeIntervalSince1970) },
                clockMs: @escaping () -> Int = { Int(ProcessInfo.processInfo.systemUptime * 1000) }) {
        self.nowSeconds = nowSeconds
        self.clockMs = clockMs
        super.init(app: app)
    }

    /// Reads what the page shows when it opens; showing again (back from a
    /// title it opened), the server, its storage and the plays again too.
    public func open() async {
        await withTaskGroup(of: Void.self) { group in
            group.addTask { await self.readSystem() }
            group.addTask { await self.readStorage() }
            group.addTask { await self.readHistory() }
        }
    }

    private func readSystem() async {
        await load(\DashboardModel.system) { try await $0.system() }
    }

    private func readStorage() async {
        await load(\DashboardModel.storage) { try await $0.storage() }
    }

    /// Reads what changes while the page shows, each at once and then after
    /// its wait, until the task is canceled: the page runs it while it is on
    /// screen. A read that fails keeps what was shown.
    public func keepFresh() async {
        await withTaskGroup(of: Void.self) { group in
            group.addTask { await self.every(Self.activityMs) { await self.readActivity() } }
            group.addTask { await self.every(Self.transcoderMs) { await self.readTranscoder() } }
            group.addTask { await self.every(Self.resourcesMs) { await self.readResources() } }
        }
    }

    private func every(_ ms: Int, _ read: () async -> Void) async {
        while !Task.isCancelled {
            if !lost { await read() }
            try? await Task.sleep(for: .milliseconds(ms))
        }
    }

    public func readActivity() async {
        await live("activity", \DashboardModel.activity) { try await $0.activity() }
        if case .ready = activity { activityAtMs = clockMs() }
    }

    public func readTranscoder() async {
        await live("transcoder", \DashboardModel.transcoder) { try await $0.transcoder() }
    }

    /// Only the samples since the last held, added to them.
    public func readResources() async {
        let held = resources.value
        let since = held?.samples.last?.at
        await live("resources", \DashboardModel.resources) { api in
            Self.withSamples(of: held, try await api.resources(since: since))
        }
    }

    /// `fresh` samples after those `held` (the answer to `since` its last):
    /// the last `resourceSamples` of both, with what `fresh` says of the
    /// machine. Without samples held, `fresh` as it is.
    public static func withSamples(of held: SystemResources?, _ fresh: SystemResources) -> SystemResources {
        guard let held, !held.samples.isEmpty else { return fresh }
        var out = fresh
        out.samples = Array((held.samples + fresh.samples).suffix(resourceSamples))
        return out
    }

    /// A live read: no toast for a failure, which `stale` says instead.
    private func live<Value>(_ name: String, _ keyPath: ReferenceWritableKeyPath<DashboardModel, AdminLoad<Value>>,
                             _ read: (PleyAPI) async throws -> Value) async {
        guard !lost else { return }
        do {
            let value = try await read(try await api())
            self[keyPath: keyPath] = .ready(value)
            answeredAt[name] = nowSeconds()
            failing.remove(name)
            stale = staleOf(stale?.error)
        } catch is CancellationError {
        } catch {
            self[keyPath: keyPath] = .failed(asSentence(describe(error)), stale: self[keyPath: keyPath].value)
            if answeredAt[name] != nil { failing.insert(name) }
            stale = staleOf(asSentence(describe(error)))
            _ = refused(error, reading: true)
        }
    }

    private func staleOf(_ error: String?) -> DashboardStale? {
        guard let since = failing.compactMap({ answeredAt[$0] }).min(), let error else { return nil }
        return DashboardStale(since: since, error: error)
    }

    // MARK: Sessions

    /// Stops `session` at once, with `message` (trimmed; none when blank)
    /// shown on its player's screen, for a player that shows one. It
    /// leaves the list straight away, and the list is read again either way.
    public func stop(_ session: DashboardSession, message: String) async {
        let words = message.trimmingCharacters(in: .whitespacesAndNewlines)
        let sent = session.showsStopMessage && !words.isEmpty ? words : nil
        let took = await change(said: DashboardWords.stopped) { try await $0.stopSession(session.sessionId, message: sent) }
        if took, var shown = activity.value {
            shown.sessions.removeAll { $0.sessionId == session.sessionId }
            activity = .ready(shown)
        }
        await readActivity()
    }

    // MARK: History

    public var canLoadMore: Bool {
        guard let page = history.value else { return false }
        return page.entries.count < page.total
    }

    private func readHistory() async {
        await load(\DashboardModel.history) { [playsShown] in try await Self.plays(playsShown, from: $0) }
        remake()
    }

    /// The first `count` of everyone's plays. The server answers at most
    /// `historyMax` at a time, so more shown than that are read in pages.
    private static func plays(_ count: Int, from api: PleyAPI) async throws -> HistoryPage {
        var page = try await api.everyonesHistory(offset: 0, limit: min(count, historyMax))
        while page.entries.count < min(count, page.total) {
            let next = try await api.everyonesHistory(offset: page.entries.count,
                                                      limit: min(count - page.entries.count, historyMax))
            let known = Set(page.entries.map(\.id))
            let more = next.entries.filter { !known.contains($0.id) }
            // Nothing new (plays removed meanwhile, or the end): what was read shows.
            guard !more.isEmpty else { break }
            page = HistoryPage(total: next.total, entries: page.entries + more)
        }
        return page
    }

    /// The next page of everyone's plays, after those shown.
    public func loadMore() async {
        guard let page = history.value, !loadingMore, canLoadMore else { return }
        loadingMore = true
        defer { loadingMore = false }
        do {
            let next = try await api().everyonesHistory(offset: page.entries.count, limit: Self.historyPage)
            let held = history.value ?? page
            let known = Set(held.entries.map(\.id))
            let more = HistoryPage(total: next.total, entries: held.entries + next.entries.filter { !known.contains($0.id) })
            playsShown = max(Self.historyPage, more.entries.count)
            history = .ready(more)
            remake()
        } catch is CancellationError {
        } catch {
            if !refused(error, reading: true) { failed(error) }
        }
    }

    /// Removes a play from the history; it leaves the list once the server has.
    public func removePlay(_ entryId: Int) async {
        guard !removing.contains(entryId) else { return }
        removing.insert(entryId)
        defer { removing.remove(entryId) }
        let took = await change { try await $0.deleteHistory(entryId) }
        if took, let page = history.value {
            let left = page.entries.filter { $0.id != entryId }
            history = .ready(HistoryPage(total: page.total - (page.entries.count - left.count), entries: left))
            remake()
        }
    }

    private func remake() {
        let now = nowSeconds()
        plays = (history.value?.entries ?? []).map { DashboardPlay(row: HistoryRow($0, now: now), user: $0.user.name) }
    }

    // MARK: Storage

    /// Removes what nothing uses any more, and old cache files; a toast says what it freed.
    public func cleanUp() async {
        var report: StorageCleanReport?
        await change { report = try await $0.cleanStorage() }
        if let report {
            app.shell.show(report.filesRemoved > 0 || report.allBytesFreed > 0
                ? DashboardWords.removed(report.filesRemoved, bytes: report.allBytesFreed)
                : DashboardWords.nothingToClean)
        }
        await readStorage()
    }
}

/// The dashboard's words and how it writes what it shows, as the web's
/// (apps/web/src/lib/format.ts) and Android's.
public enum DashboardWords {
    public static var nowPlaying: String { localized("Now playing") }
    public static var nobodyWatching: String { localized("Nobody is watching anything right now.") }
    public static func staleTitle(_ time: String) -> String { localized("Not updating: these numbers are from \(time)") }
    public static var staleText: String { localized("They update again once the server answers.") }
    public static var stopTitle: String { localized("Stop playback") }
    public static var stopped: String { localized("Playback stopped") }
    public static var stop: String { localized("Stop") }
    public static func stopsFor(_ title: String, _ user: String) -> String {
        localized("\(title) stops for \(user) right away.")
    }
    public static var stopMessage: String { localized("Message") }
    public static var stopMessageHint: String { localized("Optional. Shown on their screen.") }
    public static func stopLabel(_ title: String, _ user: String, device: String?) -> String {
        guard let device, !device.isEmpty else { return localized("Stop \(title) for \(user)") }
        return localized("Stop \(title) for \(user) on \(device)")
    }
    public static var preparing: String { localized("Preparing…") }

    public static func method(_ method: PlaybackMethod) -> String {
        switch method {
        case .remux: localized("Remux")
        case .transcode: localized("Transcode")
        default: localized("Direct Play")
        }
    }

    public static func player(_ player: String?) -> String? {
        switch player {
        case "pley": localized("Pley app")
        case "plex": localized("Plex API")
        case "jellyfin": localized("Jellyfin API")
        case "cast": "Google Cast"
        case "airplay": "AirPlay"
        default: nil
        }
    }

    public static func state(_ state: String) -> String? {
        switch state {
        case "playing": localized("Playing")
        case "paused": localized("Paused")
        case "buffering": localized("Buffering")
        case "stopped": localized("Stopped")
        default: nil
        }
    }

    /// A transcode's pipeline, and what it means.
    public static func pipeline(_ pipeline: String?) -> (label: String, meaning: String)? {
        switch pipeline {
        case "gpu": (localized("GPU"), localized("Decoded, filtered and encoded on the GPU without copies"))
        case "hybrid": (localized("Hybrid"), localized("Part GPU, part CPU"))
        case "cpu": (localized("CPU"), localized("Software decoding and encoding"))
        case "copy": (localized("Copy"), localized("Video stream copied, not re-encoded"))
        default: nil
        }
    }

    public static func job(_ state: String?) -> String {
        switch state {
        case "starting": localized("Starting")
        case "idle": localized("Idle")
        case "finished": localized("Finished")
        case "failed": localized("Failed")
        default: localized("Running")
        }
    }

    /// A library scan's phase.
    public static func phase(_ phase: String) -> String {
        switch phase {
        case "walking": localized("Finding files")
        case "probing": localized("Analyzing media")
        case "metadata": localized("Fetching metadata")
        case "done": localized("Finished")
        default: localized("Queued")
        }
    }

    /// Why the libraries' work waits, or how it is done.
    public static func libraryWork(_ work: LibraryWorkStatus, now: Int) -> String? {
        let from = work.resumesAt.map { Words.relative($0, now: now) }
        switch work.waiting {
        case "playing": return localized("waits while something plays")
        case "busy": return localized("waits while other programs keep the processors busy")
        case "scanning": return localized("waits while new libraries are scanned or imported")
        case "hours":
            if work.mode == "auto" {
                return from.map { localized("what's likely to be watched soon first, the rest in quieter hours (from \($0))") }
                    ?? localized("what's likely to be watched soon first, the rest in quieter hours")
            }
            return from.map { localized("waits for its hours (from \($0))") } ?? localized("waits for its hours")
        default: return nil
        }
    }

    public static var libraryScans: String { localized("Library scans") }
    public static var findingMarkers: String { localized("Finding intros and credits") }
    public static func fingerprints(_ done: Int, _ total: Int) -> String {
        localized("\(number(done)) / \(number(total)) audio fingerprints")
    }
    public static func seasonsLeft(_ n: Int) -> String { localized("\(n) seasons left") }
    public static var makingPreviews: String { localized("Making seek previews") }
    public static func filesLeft(_ n: Int) -> String { localized("\(n) files left") }
    public static func atATime(_ n: Int) -> String { localized("\(n) at a time") }

    // Transcoder
    public static var transcoderTitle: String { localized("Transcoder") }
    public static var available: String { localized("Available") }
    public static var unavailable: String { localized("Unavailable") }
    public static var managed: String { localized("Managed by Pley") }
    public static var external: String { localized("External") }
    public static var status: String { localized("Status") }
    public static var version: String { localized("Version") }
    public static var url: String { localized("URL") }
    public static var encoders: String { localized("Encoders") }
    public static var activeEncoder: String { localized("Active encoder") }
    public static var hwAccel: String { localized("HW acceleration") }
    public static var toneMapping: String { localized("Tone mapping") }
    public static var notAvailable: String { localized("Not available") }
    public static var supported: String { localized("Supported") }
    public static var notSupported: String { localized("Not supported") }
    public static var jobs: String { localized("Jobs") }
    public static func jobCount(_ active: Int, _ max: Int) -> String { localized("\(active) active / \(max) max") }
    public static func transcoderUnavailable(_ error: String) -> String {
        localized("Transcoder status unavailable: \(error)")
    }
    public static var none: String { localized("None") }
    public static var noJobs: String { localized("No transcode jobs right now.") }
    public static var video: String { localized("Video") }
    public static var audio: String { localized("Audio") }
    public static var codecs: String { localized("Encoder / decoder") }
    public static var toneMap: String { localized("Tone map") }
    public static var speed: String { localized("Speed") }
    public static var segments: String { localized("Segments") }
    public static func restarts(_ n: Int) -> String { localized("\(n) restarts") }
    public static var runningJobs: String { localized("Running jobs") }
    public static func created(_ n: Int) -> String { localized("\(n) created") }
    public static var hwSessions: String { localized("HW sessions") }
    public static var segmentsServed: String { localized("Segments served") }
    public static func produced(_ n: Int) -> String { localized("\(n) produced") }
    public static var dataServed: String { localized("Data served") }
    public static func onDisk(_ size: String) -> String { localized("\(size) on disk") }
    public static var probes: String { localized("Probes") }
    public static func average(_ ms: Int) -> String { localized("avg \(ms) ms") }
    public static var failures: String { localized("Failures") }
    public static func thumbsAndSubs(_ thumbs: Int, _ subs: Int) -> String {
        localized("\(number(thumbs)) thumbs · \(number(subs)) subs")
    }

    // History
    public static var recentlyPlayed: String { localized("Recently played") }
    public static var nothingPlayed: String { localized("Nothing has been played to the end yet.") }
    public static var showMore: String { localized("Show more") }
    public static func remove(_ title: String) -> String { localized("Remove \(title) from history") }

    // System
    public static var system: String { localized("System") }
    public static var couldntLoadSystem: String { localized("Couldn't load system info") }
    public static var platform: String { localized("Platform") }
    public static var uptime: String { localized("Uptime") }
    public static var dataDirectory: String { localized("Data directory") }
    public static var movies: String { localized("Movies") }
    public static var shows: String { localized("Shows") }
    public static func episodes(_ n: Int) -> String { localized("\(n) episodes") }
    public static var artists: String { localized("Artists") }
    public static func albums(_ n: Int) -> String { localized("\(n) albums") }
    public static var tracks: String { localized("Tracks") }
    public static var files: String { localized("Files") }
    public static var users: String { localized("Users") }
    public static func libraries(_ n: Int) -> String { localized("\(n) libraries") }
    public static var damaged: String { localized("The database is damaged") }
    public static func damagedHint(_ problem: String) -> String {
        localized("\(problem). Stop Pley, move pley.db and its -wal and -shm files aside, and copy the latest backup in their place.")
    }

    // Resources
    public static var resources: String { localized("Resources") }
    public static var pleyHint: String { localized("The server, its transcoder and their FFmpegs") }
    public static var machine: String { localized("System") }
    public static var fiveMinutesAgo: String { localized("5 min ago") }
    public static var rightNow: String { localized("now") }
    public static func couldntRead(_ error: String) -> String {
        localized("Couldn't read the processors and memory: \(error)")
    }
    public static var unmeasurable: String { localized("The processors and memory can't be measured on this system.") }
    public static var cpu: String { localized("CPU") }
    public static func processors(_ n: Int) -> String { localized("\(n) processors") }
    public static var memory: String { localized("Memory") }
    public static func inAll(_ size: String) -> String { localized("\(size) in all") }
    public static var network: String { localized("Network") }
    public static func fastest(_ speed: String) -> String { localized("Fastest \(speed)") }
    public static var pleyNetworkHint: String { localized("What Pley sends its apps and browsers") }
    public static var upload: String { localized("Upload") }
    public static var download: String { localized("Download") }
    public static var clients: String { localized("Clients") }
    public static func clientCount(_ n: Int) -> String { localized("\(n) now") }
    public static var noClients: String { localized("Pley isn't sending anything right now.") }
    public static var others: String { localized("Others") }

    // Storage
    public static var storage: String { localized("Storage") }
    public static var cleanUp: String { localized("Clean up") }
    public static var cleanUpTitle: String { localized("Clean up storage?") }
    public static var cleanUpBody: String {
        localized("Pictures and seek previews nothing uses any more, and old cache files, are deleted.")
    }
    public static func removed(_ files: Int, bytes: Int) -> String {
        localized("Removed \(files) unused files (\(Words.bytes(bytes)))")
    }
    public static var nothingToClean: String { localized("Nothing to clean up") }
    public static var pictures: String { localized("Pictures") }
    public static func storedOnce(_ n: Int) -> String { localized("\(n) stored once each") }
    public static var generated: String { localized("Generated") }
    public static func previewsOf(_ n: Int) -> String { localized("previews of \(n) files") }
    public static var cache: String { localized("Cache") }
    public static var safeToDelete: String { localized("safe to delete") }

    /// `n` in the language shown: "1,234".
    public static func number(_ n: Int) -> String { n.formatted(.number.locale(ShownLanguage.locale)) }

    /// One decimal in the language shown: "1.4", "1,4".
    public static func oneDecimal(_ value: Double) -> String {
        value.formatted(.number.precision(.fractionLength(1)).locale(ShownLanguage.locale))
    }

    /// The share of a measure, as the web's charts write it: one decimal
    /// below 10 % ("4.5 %"), none from there or at 0 ("12 %").
    public static func percent(_ percent: Double) -> String {
        let digits = percent == 0 || percent >= 10 ? 0 : 1
        return (percent / 100).formatted(.percent.precision(.fractionLength(digits)).locale(ShownLanguage.locale))
    }

    /// Bytes a second, in bits as network speeds are given: "8.2 Mbps".
    public static func speed(_ bytesPerSecond: Int) -> String { Words.speed(bytesPerSecond * 8) }

    /// "1.2.0 (abc1234)": a version and the commit it was built from, when it says.
    public static func versionLabel(_ version: String, commit: String?) -> String {
        guard let commit, !commit.isEmpty, commit != "unknown" else { return version }
        return "\(version) (\(commit))"
    }

    /// "3 days, 4 hours": how long the server has run.
    public static func uptime(_ seconds: Int) -> String {
        let formatter = DateComponentsFormatter()
        formatter.unitsStyle = .full
        formatter.maximumUnitCount = 2
        formatter.allowedUnits = seconds >= 86_400 ? [.day, .hour] : seconds >= 3600 ? [.hour, .minute] : [.minute]
        var calendar = Calendar.current
        calendar.locale = ShownLanguage.locale
        formatter.calendar = calendar
        return formatter.string(from: TimeInterval(max(seconds, 60))) ?? ""
    }

    /// What a transcode does, in one line, as the web's transcodeSummary:
    /// "HEVC 3840×2160 → H.264 1920×1080 · EAC3 5.1 (copy) · h264_nvenc ·
    /// cuda decode · libplacebo · size 2 of 3 · 1.4×".
    public static func transcodeSummary(_ t: DashboardTranscode) -> String {
        var parts: [String] = []
        let present: (String?) -> String? = { $0.flatMap { $0.isEmpty ? nil : $0 } }
        switch t.video {
        case "transcode":
            let line = [present(t.videoIn), present(t.videoOut)].compactMap { $0 }.joined(separator: " → ")
            parts.append(line.isEmpty ? localized("video transcode") : line)
        case "copy":
            parts.append(copied(present(t.videoIn) ?? localized("video")))
        default: break
        }
        switch t.audio {
        case "transcode":
            let line = [present(t.audioIn), present(t.audioOut)].compactMap { $0 }.joined(separator: " → ")
            if !line.isEmpty { parts.append(line) }
        case "copy":
            if let audio = present(t.audioIn) { parts.append(copied(audio)) }
        default: break
        }
        let transcoding = t.video == "transcode"
        if transcoding, let encoder = present(t.encoder) { parts.append(encoder) }
        // The CPU decoding a job whose GPU does the rest is worth saying: the GPU couldn't decode it.
        let decoded = t.decoder != "cpu" || t.pipeline == "hybrid"
        if transcoding, decoded, let decoder = present(t.decoder) { parts.append(localized("\(decoder) decode")) }
        if let tonemap = present(t.tonemap) { parts.append(tonemap) }
        if t.variants > 0 { parts.append(localized("size \(t.rendition + 1) of \(t.variants + 1)")) }
        if t.subtitleBurn { parts.append(localized("burn-in subs")) }
        if let speed = t.speed, speed > 0 { parts.append("\(oneDecimal(speed))×") }
        return parts.joined(separator: " · ")
    }

    /// "EAC3 5.1 (copy)".
    public static func copied(_ what: String) -> String { localized("\(what) (copy)") }

    /// The 16:9 pictures of what a session plays, to try in order, as the
    /// web's thumbCandidates: a movie's backdrop, the item's frame, an
    /// episode's show's backdrop, then the item's backdrop.
    public static func sessionArt(_ item: ItemSummary) -> [String] {
        var out: [String] = []
        let backdrop = item.backdropUrl.flatMap { $0.isEmpty ? nil : $0 }
        if item.kind == .movie, let backdrop { out.append(backdrop) }
        if let thumb = item.thumbUrl, !thumb.isEmpty { out.append(thumb) }
        if item.kind == .episode, let show = item.grandparentId { out.append("/api/items/\(show)/images/backdrop") }
        if item.kind != .episode, let backdrop, !out.contains(backdrop) { out.append(backdrop) }
        return out
    }

    /// The network chart's top, in bytes a second: the five minutes'
    /// fastest, rounded up to 1, 2 or 5 times a power of ten in bits, 1 Mbps
    /// at least (the web's networkScale).
    public static func networkScale(_ samples: [ResourceSample]) -> Int {
        let peak = max(1_000_000, samples.map { max($0.netIn, $0.netOut, $0.pleyOut) * 8 }.max() ?? 0)
        var power = 1
        while power * 10 <= peak { power *= 10 }
        let top = [1, 2, 5, 10].map { $0 * power }.first { $0 >= peak } ?? power * 10
        return top / 8
    }
}
