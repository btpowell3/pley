import Foundation

// Managing the server (docs/API.md, "Scopes": `server`), as Settings in
// the web app and Android's Manage server do: the dashboard, the
// libraries, accounts and invitations. Times are unix seconds unless
// they say ms.

// MARK: Dashboard

/// `GET /api/activity`, as an administrator's app allowed `server` sees
/// it: everyone's sessions and the libraries' work.
public struct DashboardActivity: Decodable, Hashable, Sendable {
    public var scans: [ScanStatus]
    public var sessions: [DashboardSession]
    /// Intro and credits detection going on now.
    public var analysis: DashboardAnalysis?
    /// Seasons waiting for intro and credits detection.
    public var seasonsPending: Int
    /// Files waiting for seek previews, those being made included.
    public var previewsPending: Int
    /// Files whose seek previews are being made now.
    public var previewsRunning: Int
    /// Why what waits waits, while some does.
    public var libraryWork: LibraryWorkStatus?

    public init(scans: [ScanStatus] = [], sessions: [DashboardSession] = [], analysis: DashboardAnalysis? = nil,
                seasonsPending: Int = 0, previewsPending: Int = 0, previewsRunning: Int = 0,
                libraryWork: LibraryWorkStatus? = nil) {
        self.scans = scans
        self.sessions = sessions
        self.analysis = analysis
        self.seasonsPending = seasonsPending
        self.previewsPending = previewsPending
        self.previewsRunning = previewsRunning
        self.libraryWork = libraryWork
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        scans = try c.value(.scans, or: [])
        sessions = try c.value(.sessions, or: [])
        analysis = try c.decodeIfPresent(DashboardAnalysis.self, forKey: .analysis)
        seasonsPending = try c.value(.seasonsPending, or: 0)
        previewsPending = try c.value(.previewsPending, or: 0)
        previewsRunning = try c.value(.previewsRunning, or: 0)
        libraryWork = try c.decodeIfPresent(LibraryWorkStatus.self, forKey: .libraryWork)
    }

    private enum CodingKeys: String, CodingKey {
        case scans, sessions, analysis, seasonsPending, previewsPending, previewsRunning, libraryWork
    }
}

/// The season whose audio is being fingerprinted for its intros and credits.
public struct DashboardAnalysis: Decodable, Hashable, Sendable {
    public var title: String
    public var done: Int
    public var total: Int

    public init(title: String, done: Int = 0, total: Int = 0) {
        self.title = title
        self.done = done
        self.total = total
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = try c.value(.title, or: "")
        done = try c.value(.done, or: 0)
        total = try c.value(.total, or: 0)
    }

    private enum CodingKeys: String, CodingKey { case title, done, total }
}

/// When the libraries' work gets done (docs/API.md, "Library work").
public struct LibraryWorkStatus: Decodable, Hashable, Sendable {
    /// "auto", "hours" or "idle".
    public var mode: String
    /// "playing", "busy" or "hours"; `nil` while nothing waits.
    public var waiting: String?
    /// When the hours it waits for begin.
    public var resumesAt: Int?

    public init(mode: String = "auto", waiting: String? = nil, resumesAt: Int? = nil) {
        self.mode = mode
        self.waiting = waiting
        self.resumesAt = resumesAt
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        mode = try c.value(.mode, or: "auto")
        waiting = try c.decodeIfPresent(String.self, forKey: .waiting)
        resumesAt = try c.decodeIfPresent(Int.self, forKey: .resumesAt)
    }

    private enum CodingKeys: String, CodingKey { case mode, waiting, resumesAt }
}

/// Someone's playback, as the dashboard lists it (`SessionInfo`).
public struct DashboardSession: Decodable, Hashable, Sendable, Identifiable {
    public var id: String { sessionId }
    public var sessionId: String
    public var userId: Int
    public var username: String
    /// "Living room TV", "Firefox on macOS"; `nil` when it isn't known.
    public var device: String?
    public var item: ItemSummary
    public var method: PlaybackMethod
    public var positionMs: Int
    /// What plays it: "pley", "plex", "jellyfin", "cast" or "airplay"; `nil` from servers before it.
    public var player: String?
    /// "playing", "paused", "buffering" or "stopped".
    public var state: String
    /// How long ago its player reported `positionMs`, by the server's
    /// clock as it answered; `nil` before the first report.
    public var ageMs: Int?
    public var transcode: DashboardTranscode?

    public init(sessionId: String, userId: Int = 0, username: String = "", device: String? = nil,
                item: ItemSummary, method: PlaybackMethod = .direct, positionMs: Int = 0, player: String? = nil,
                state: String = "playing", ageMs: Int? = nil, transcode: DashboardTranscode? = nil) {
        self.sessionId = sessionId
        self.userId = userId
        self.username = username
        self.device = device
        self.item = item
        self.method = method
        self.positionMs = positionMs
        self.player = player
        self.state = state
        self.ageMs = ageMs
        self.transcode = transcode
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        sessionId = try c.decode(String.self, forKey: .sessionId)
        userId = try c.value(.userId, or: 0)
        username = try c.value(.username, or: "")
        device = try c.decodeIfPresent(String.self, forKey: .device)
        item = try c.decode(ItemSummary.self, forKey: .item)
        method = try c.value(.method, or: PlaybackMethod(rawValue: ""))
        positionMs = try c.value(.positionMs, or: 0)
        player = try c.decodeIfPresent(String.self, forKey: .player)
        state = try c.value(.state, or: "")
        ageMs = try c.decodeIfPresent(Int.self, forKey: .ageMs)
        transcode = try c.decodeIfPresent(DashboardTranscode.self, forKey: .transcode)
    }

    private enum CodingKeys: String, CodingKey {
        case sessionId, userId, username, device, item, method, positionMs, player, state, ageMs, transcode
    }

    /// Whether its player shows a stop's message: Pley's own apps do;
    /// other apps, Cast and AirPlay devices only stop. A server before
    /// `player` was said: as Pley's.
    public var showsStopMessage: Bool { (player ?? "pley") == "pley" }

    /// Where it is at `nowMs`: its report, moved on while it plays from
    /// `ageMs` when the list came at `receivedAtMs` (both by one steady
    /// clock), never past its end. The web's `activityPosition`.
    public func position(receivedAtMs: Int, nowMs: Int) -> Int {
        guard state == "playing", let ageMs else { return positionMs }
        let at = positionMs + ageMs + max(0, nowMs - receivedAtMs)
        let duration = item.durationMs ?? 0
        return duration > 0 ? min(at, duration) : at
    }
}

/// What a transcode does, live (`TranscodeInfo`), as the dashboard shows it.
public struct DashboardTranscode: Decodable, Hashable, Sendable {
    /// "starting", "running", "idle", "finished" or "failed".
    public var state: String?
    /// "copy", "transcode" or "none".
    public var video: String?
    public var audio: String?
    public var videoIn: String?
    public var videoOut: String?
    public var audioIn: String?
    public var audioOut: String?
    public var encoder: String?
    /// The software encoder's preset now.
    public var preset: String?
    public var decoder: String?
    /// "gpu", "hybrid", "cpu" or "copy".
    public var pipeline: String?
    public var tonemap: String?
    public var subtitleBurn: Bool
    public var speed: Double?
    public var fps: Double?
    public var segmentsReady: Int
    public var segmentsTotal: Int
    public var lastError: String?
    /// Of a transcode in several sizes: the one the player takes now, 0 the largest…
    public var rendition: Int
    /// …and how many smaller ones there are (0: one size).
    public var variants: Int

    public init(state: String? = nil, video: String? = nil, audio: String? = nil, videoIn: String? = nil,
                videoOut: String? = nil, audioIn: String? = nil, audioOut: String? = nil, encoder: String? = nil,
                decoder: String? = nil, pipeline: String? = nil, tonemap: String? = nil, subtitleBurn: Bool = false,
                speed: Double? = nil, rendition: Int = 0, variants: Int = 0) {
        self.state = state
        self.video = video
        self.audio = audio
        self.videoIn = videoIn
        self.videoOut = videoOut
        self.audioIn = audioIn
        self.audioOut = audioOut
        self.encoder = encoder
        self.decoder = decoder
        self.pipeline = pipeline
        self.tonemap = tonemap
        self.subtitleBurn = subtitleBurn
        self.speed = speed
        segmentsReady = 0
        segmentsTotal = 0
        self.rendition = rendition
        self.variants = variants
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        state = try c.decodeIfPresent(String.self, forKey: .state)
        video = try c.decodeIfPresent(String.self, forKey: .video)
        audio = try c.decodeIfPresent(String.self, forKey: .audio)
        videoIn = try c.decodeIfPresent(String.self, forKey: .videoIn)
        videoOut = try c.decodeIfPresent(String.self, forKey: .videoOut)
        audioIn = try c.decodeIfPresent(String.self, forKey: .audioIn)
        audioOut = try c.decodeIfPresent(String.self, forKey: .audioOut)
        encoder = try c.decodeIfPresent(String.self, forKey: .encoder)
        preset = try c.decodeIfPresent(String.self, forKey: .preset)
        self.decoder = try c.decodeIfPresent(String.self, forKey: .decoder)
        pipeline = try c.decodeIfPresent(String.self, forKey: .pipeline)
        tonemap = try c.decodeIfPresent(String.self, forKey: .tonemap)
        subtitleBurn = try c.value(.subtitleBurn, or: false)
        speed = try c.decodeIfPresent(Double.self, forKey: .speed)
        fps = try c.decodeIfPresent(Double.self, forKey: .fps)
        segmentsReady = try c.value(.segmentsReady, or: 0)
        segmentsTotal = try c.value(.segmentsTotal, or: 0)
        lastError = try c.decodeIfPresent(String.self, forKey: .lastError)
        rendition = try c.value(.rendition, or: 0)
        variants = try c.value(.variants, or: 0)
    }

    private enum CodingKeys: String, CodingKey {
        case state, video, audio, videoIn, videoOut, audioIn, audioOut, encoder, preset, decoder, pipeline, tonemap,
             subtitleBurn, speed, fps, segmentsReady, segmentsTotal, lastError, rendition, variants
    }
}

/// `GET /api/system`: the server, its transcoder and what the libraries hold.
public struct SystemInfo: Decodable, Hashable, Sendable {
    public var name: String
    public var version: String
    public var commit: String?
    public var os: String
    public var arch: String
    public var uptimeSecs: Int
    public var dataDir: String
    /// The check of the database at start; `ok` is `nil` until it finished.
    public var databaseOk: Bool?
    /// What SQLite found, when the database is damaged.
    public var databaseProblem: String?
    public var transcoder: TranscoderInfo
    public var counts: ServerCounts
    /// Whether the server has a TMDB key; `nil` from a server before it.
    public var tmdbKey: Bool?

    public init(name: String = "", version: String = "", os: String = "", arch: String = "") {
        self.name = name
        self.version = version
        self.os = os
        self.arch = arch
        uptimeSecs = 0
        dataDir = ""
        transcoder = TranscoderInfo()
        counts = ServerCounts()
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.value(.name, or: "")
        version = try c.value(.version, or: "")
        commit = try c.decodeIfPresent(String.self, forKey: .commit)
        os = try c.value(.os, or: "")
        arch = try c.value(.arch, or: "")
        uptimeSecs = try c.value(.uptimeSecs, or: 0)
        dataDir = try c.value(.dataDir, or: "")
        let database = try c.decodeIfPresent(Database.self, forKey: .database)
        databaseOk = database?.ok
        databaseProblem = database?.problem
        transcoder = try c.value(.transcoder, or: TranscoderInfo())
        counts = try c.value(.counts, or: ServerCounts())
        tmdbKey = try c.decodeIfPresent(Bool.self, forKey: .tmdbKey)
    }

    private struct Database: Decodable {
        var ok: Bool?
        var problem: String?
    }

    private enum CodingKeys: String, CodingKey {
        case name, version, commit, os, arch, uptimeSecs, dataDir, database, transcoder, counts, tmdbKey
    }
}

/// The transcoder as the server found it (`SystemInfo.transcoder`).
public struct TranscoderInfo: Codable, Hashable, Sendable {
    public var available: Bool
    /// Started by Pley, rather than one run on its own.
    public var managed: Bool
    public var url: String?
    public var version: String?
    public var commit: String?
    public var ffmpegVersion: String?
    public var encoders: [String]
    public var activeEncoder: String?
    public var hwaccels: [String]
    public var tonemapping: [String]
    public var dolbyVision: Bool
    public var maxJobs: Int
    public var activeJobs: Int
    public var error: String?

    public init(available: Bool = false) {
        self.available = available
        managed = false
        encoders = []
        hwaccels = []
        tonemapping = []
        dolbyVision = false
        maxJobs = 0
        activeJobs = 0
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        available = try c.value(.available, or: false)
        managed = try c.value(.managed, or: false)
        url = try c.decodeIfPresent(String.self, forKey: .url)
        version = try c.decodeIfPresent(String.self, forKey: .version)
        commit = try c.decodeIfPresent(String.self, forKey: .commit)
        ffmpegVersion = try c.decodeIfPresent(String.self, forKey: .ffmpegVersion)
        encoders = try c.value(.encoders, or: [])
        activeEncoder = try c.decodeIfPresent(String.self, forKey: .activeEncoder)
        hwaccels = try c.value(.hwaccels, or: [])
        tonemapping = try c.value(.tonemapping, or: [])
        dolbyVision = try c.value(.dolbyVision, or: false)
        maxJobs = try c.value(.maxJobs, or: 0)
        activeJobs = try c.value(.activeJobs, or: 0)
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }
}

/// How much the libraries hold, and who uses them.
public struct ServerCounts: Codable, Hashable, Sendable {
    public var libraries = 0
    public var movies = 0
    public var shows = 0
    public var episodes = 0
    public var artists = 0
    public var albums = 0
    public var tracks = 0
    public var files = 0
    public var users = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        libraries = try c.value(.libraries, or: 0)
        movies = try c.value(.movies, or: 0)
        shows = try c.value(.shows, or: 0)
        episodes = try c.value(.episodes, or: 0)
        artists = try c.value(.artists, or: 0)
        albums = try c.value(.albums, or: 0)
        tracks = try c.value(.tracks, or: 0)
        files = try c.value(.files, or: 0)
        users = try c.value(.users, or: 0)
    }
}

/// `GET /api/transcoder`: the transcoder's live numbers and every job it has.
public struct TranscoderStatus: Decodable, Hashable, Sendable {
    public var available: Bool
    public var maxJobs: Int
    public var runningProcesses: Int
    public var hwProcesses: Int
    public var maxHwJobs: Int
    public var workDirBytes: Int
    public var counters: TranscoderCounters
    public var jobs: [TranscoderJob]

    public init(available: Bool = false, jobs: [TranscoderJob] = []) {
        self.available = available
        maxJobs = 0
        runningProcesses = 0
        hwProcesses = 0
        maxHwJobs = 0
        workDirBytes = 0
        counters = TranscoderCounters()
        self.jobs = jobs
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        available = try c.value(.available, or: false)
        maxJobs = try c.value(.maxJobs, or: 0)
        runningProcesses = try c.value(.runningProcesses, or: 0)
        hwProcesses = try c.value(.hwProcesses, or: 0)
        maxHwJobs = try c.value(.maxHwJobs, or: 0)
        workDirBytes = try c.value(.workDirBytes, or: 0)
        counters = try c.value(.counters, or: TranscoderCounters())
        jobs = try c.value(.jobs, or: [])
    }

    private enum CodingKeys: String, CodingKey {
        case available, maxJobs, runningProcesses, hwProcesses, maxHwJobs, workDirBytes, counters, jobs
    }
}

/// What the transcoder has done since it started.
public struct TranscoderCounters: Codable, Hashable, Sendable {
    public var jobsCreated = 0
    public var jobsFailed = 0
    public var processFailures = 0
    public var segmentsProduced = 0
    public var segmentsServed = 0
    public var bytesServed = 0
    public var probes = 0
    public var probeFailures = 0
    public var thumbnails = 0
    public var subtitleExtractions = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        jobsCreated = try c.value(.jobsCreated, or: 0)
        jobsFailed = try c.value(.jobsFailed, or: 0)
        processFailures = try c.value(.processFailures, or: 0)
        segmentsProduced = try c.value(.segmentsProduced, or: 0)
        segmentsServed = try c.value(.segmentsServed, or: 0)
        bytesServed = try c.value(.bytesServed, or: 0)
        probes = try c.value(.probes, or: 0)
        probeFailures = try c.value(.probeFailures, or: 0)
        thumbnails = try c.value(.thumbnails, or: 0)
        subtitleExtractions = try c.value(.subtitleExtractions, or: 0)
    }
}

/// One of the transcoder's jobs.
public struct TranscoderJob: Decodable, Hashable, Sendable, Identifiable {
    public var id: String
    /// What it converts, as the server named it.
    public var label: String?
    /// Who it converts for.
    public var owner: String?
    public var state: String?
    public var info: DashboardTranscode
    public var restarts: Int
    public var servedBytes: Int
    public var warnings: [String]

    public init(id: String, label: String? = nil, owner: String? = nil, state: String? = "running",
                info: DashboardTranscode = DashboardTranscode()) {
        self.id = id
        self.label = label
        self.owner = owner
        self.state = state
        self.info = info
        restarts = 0
        servedBytes = 0
        warnings = []
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        label = try c.decodeIfPresent(String.self, forKey: .label)
        owner = try c.decodeIfPresent(String.self, forKey: .owner)
        state = try c.decodeIfPresent(String.self, forKey: .state)
        info = try c.value(.info, or: DashboardTranscode())
        restarts = try c.value(.restarts, or: 0)
        servedBytes = try c.value(.servedBytes, or: 0)
        warnings = try c.value(.warnings, or: [])
    }

    private enum CodingKeys: String, CodingKey { case id, label, owner, state, info, restarts, servedBytes, warnings }
}

/// `GET /api/system/resources`: the machine's processors, memory and
/// network over the last five minutes, and who Pley is sending to.
public struct SystemResources: Decodable, Hashable, Sendable {
    /// False where the system can't be measured.
    public var available: Bool
    /// How often a sample is taken, in ms.
    public var intervalMs: Int
    public var cpus: Int
    public var memoryTotal: Int
    /// Oldest first.
    public var samples: [ResourceSample]
    /// The busiest first; `nil` from a server before it charted the network.
    public var clients: [NetworkClient]?

    public init(available: Bool = true, intervalMs: Int = 2000, cpus: Int = 0, memoryTotal: Int = 0,
                samples: [ResourceSample] = [], clients: [NetworkClient]? = nil) {
        self.available = available
        self.intervalMs = intervalMs
        self.cpus = cpus
        self.memoryTotal = memoryTotal
        self.samples = samples
        self.clients = clients
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        available = try c.value(.available, or: false)
        intervalMs = try c.value(.intervalMs, or: 2000)
        cpus = try c.value(.cpus, or: 0)
        memoryTotal = try c.value(.memoryTotal, or: 0)
        samples = try c.value(.samples, or: [])
        clients = try c.decodeIfPresent([NetworkClient].self, forKey: .clients)
    }

    private enum CodingKeys: String, CodingKey { case available, intervalMs, cpus, memoryTotal, samples, clients }

    /// Whether the server charts the network: it says how much each
    /// sample sent and received, and who Pley sends to.
    public var chartsNetwork: Bool { clients != nil }
}

/// The machine and Pley (the server, its transcoder and their FFmpegs) at one moment.
public struct ResourceSample: Decodable, Hashable, Sendable {
    /// Unix ms.
    public var at: Int
    /// Share of all the processors' time, 0 to 100.
    public var cpu: Double
    public var pleyCpu: Double
    /// Bytes in use.
    public var memory: Int
    public var pleyMemory: Int
    /// Bytes a second the machine's network adapters received and sent.
    public var netIn: Int
    public var netOut: Int
    /// Bytes a second Pley sent its clients.
    public var pleyOut: Int

    public init(at: Int, cpu: Double = 0, pleyCpu: Double = 0, memory: Int = 0, pleyMemory: Int = 0, netIn: Int = 0,
                netOut: Int = 0, pleyOut: Int = 0) {
        self.at = at
        self.cpu = cpu
        self.pleyCpu = pleyCpu
        self.memory = memory
        self.pleyMemory = pleyMemory
        self.netIn = netIn
        self.netOut = netOut
        self.pleyOut = pleyOut
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        at = try c.decode(Int.self, forKey: .at)
        cpu = try c.value(.cpu, or: 0)
        pleyCpu = try c.value(.pleyCpu, or: 0)
        memory = try c.value(.memory, or: 0)
        pleyMemory = try c.value(.pleyMemory, or: 0)
        netIn = try c.value(.netIn, or: 0)
        netOut = try c.value(.netOut, or: 0)
        pleyOut = try c.value(.pleyOut, or: 0)
    }

    private enum CodingKeys: String, CodingKey { case at, cpu, pleyCpu, memory, pleyMemory, netIn, netOut, pleyOut }
}

/// Someone Pley is sending to: an account's device at an address, with
/// bytes a second over the last 10 seconds. Every name is `nil` for the
/// count past what the server lists, which they share.
public struct NetworkClient: Decodable, Hashable, Sendable {
    public var user: String?
    public var device: String?
    public var address: String?
    public var sent: Int

    public init(user: String? = nil, device: String? = nil, address: String? = nil, sent: Int = 0) {
        self.user = user
        self.device = device
        self.address = address
        self.sent = sent
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        user = try c.decodeIfPresent(String.self, forKey: .user)
        device = try c.decodeIfPresent(String.self, forKey: .device)
        address = try c.decodeIfPresent(String.self, forKey: .address)
        sent = try c.value(.sent, or: 0)
    }

    private enum CodingKeys: String, CodingKey { case user, device, address, sent }
}

/// `GET /api/system/storage`: the space what Pley stores takes (docs/STORAGE.md).
public struct StorageUsage: Codable, Hashable, Sendable {
    public var blobs = 0
    public var blobBytes = 0
    public var mediaFolders = 0
    public var mediaBytes = 0
    public var cacheBytes = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        blobs = try c.value(.blobs, or: 0)
        blobBytes = try c.value(.blobBytes, or: 0)
        mediaFolders = try c.value(.mediaFolders, or: 0)
        mediaBytes = try c.value(.mediaBytes, or: 0)
        cacheBytes = try c.value(.cacheBytes, or: 0)
    }
}

/// What `POST /api/system/storage/clean` removed.
public struct StorageCleanReport: Codable, Hashable, Sendable {
    public var blobsRemoved = 0
    public var mediaFoldersRemoved = 0
    /// By the blobs, media folders and added subtitles.
    public var bytesFreed = 0
    /// Added subtitles whose media file went.
    public var subtitlesRemoved = 0
    public var cacheFilesRemoved = 0
    public var cacheBytesFreed = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        blobsRemoved = try c.value(.blobsRemoved, or: 0)
        mediaFoldersRemoved = try c.value(.mediaFoldersRemoved, or: 0)
        bytesFreed = try c.value(.bytesFreed, or: 0)
        subtitlesRemoved = try c.value(.subtitlesRemoved, or: 0)
        cacheFilesRemoved = try c.value(.cacheFilesRemoved, or: 0)
        cacheBytesFreed = try c.value(.cacheBytesFreed, or: 0)
    }

    public var filesRemoved: Int { blobsRemoved + mediaFoldersRemoved + subtitlesRemoved + cacheFilesRemoved }
    public var allBytesFreed: Int { bytesFreed + cacheBytesFreed }
}

// MARK: Libraries

/// `POST /api/libraries`: a new library, scanned at once; `tmdbCollections`
/// only matters to a film or mixed library. `folderKinds`, what each of
/// `paths` holds, makes a mixed one; left out when `nil`.
public struct NewLibrary: Encodable, Hashable, Sendable {
    public var name: String
    public var kind: LibraryKind
    public var paths: [String]
    public var folderKinds: [FolderKind]?
    public var tmdbCollections: Bool

    public init(name: String, kind: LibraryKind, paths: [String], folderKinds: [FolderKind]? = nil,
                tmdbCollections: Bool = true) {
        self.name = name
        self.kind = kind
        self.paths = paths
        self.folderKinds = folderKinds
        self.tmdbCollections = tmdbCollections
    }
}

/// `PATCH /api/libraries/{id}`: its name, folders, what each folder of a
/// mixed library holds and whether Pley makes its collections from TMDB,
/// each left out when `nil`.
public struct LibraryChange: Encodable, Hashable, Sendable {
    public var name: String?
    public var paths: [String]?
    public var folderKinds: [FolderKind]?
    public var tmdbCollections: Bool?

    public init(name: String? = nil, paths: [String]? = nil, folderKinds: [FolderKind]? = nil,
                tmdbCollections: Bool? = nil) {
        self.name = name
        self.paths = paths
        self.folderKinds = folderKinds
        self.tmdbCollections = tmdbCollections
    }
}

/// What `POST /api/fs` answers: `path`'s folders, with the folder above
/// it (`parent`, `nil` at a drive's top). At the roots, `path` is `nil`
/// and `entries` are the drives and places to start from.
public struct FolderListing: Decodable, Hashable, Sendable {
    public var path: String?
    public var parent: String?
    public var entries: [FolderEntry]

    public init(path: String? = nil, parent: String? = nil, entries: [FolderEntry] = []) {
        self.path = path
        self.parent = parent
        self.entries = entries
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decodeIfPresent(String.self, forKey: .path)
        parent = try c.decodeIfPresent(String.self, forKey: .parent)
        entries = try c.value(.entries, or: [])
    }

    private enum CodingKeys: String, CodingKey { case path, parent, entries }
}

/// A folder of a `FolderListing`, with its whole path.
public struct FolderEntry: Codable, Hashable, Sendable, Identifiable {
    public var id: String { path }
    public var name: String
    public var path: String

    public init(name: String, path: String) {
        self.name = name
        self.path = path
    }
}

// MARK: Accounts and invitations

/// An account or a managed profile, as administrators see it: `GET
/// /api/users`, and what `POST /api/users` and `PATCH /api/users/{id}`
/// answer. Only what Users shows.
public struct UserAccount: Decodable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var username: String
    /// The display name, or the username: what to show.
    public var name: String
    public var displayName: String?
    public var isAdmin: Bool
    /// A profile without a password, reached by switching from a home member.
    public var managed: Bool
    /// Listed in the household's profile switcher.
    public var home: Bool
    public var hasPin: Bool
    public var avatarUrl: String?
    public var avatarColor: String?
    /// False: only the libraries in `libraryIds`.
    public var allLibraries: Bool
    public var libraryIds: [Int]
    /// The age limit for movies and shows; `nil`: none.
    public var maxAge: Int?
    /// The rating system `maxAge` is picked and shown in: a country, or
    /// "age"; `nil`: the metadata region's.
    public var maxAgeSystem: String?
    /// "2015-03": `maxAge` follows the profile's age, from this birthday.
    public var birthMonth: String?
    /// Labels whose titles the profile sees even above `maxAge`.
    public var showLabels: [String]
    /// Labels whose titles the profile never sees, whatever their rating.
    public var hideLabels: [String]
    public var disabled: Bool
    /// False for a managed profile, and for an account without a password until it is given one.
    public var hasPassword: Bool
    public var twoStep: Bool
    /// May it ask for movies and shows ("auto" for administrators); `nil` from servers before requests.
    public var requestAccess: RequestAccess?

    public init(id: Int, username: String, name: String? = nil, isAdmin: Bool = false, managed: Bool = false) {
        self.id = id
        self.username = username
        self.name = name ?? username
        self.isAdmin = isAdmin
        self.managed = managed
        home = true
        hasPin = false
        allLibraries = true
        libraryIds = []
        showLabels = []
        hideLabels = []
        disabled = false
        hasPassword = !managed
        twoStep = false
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        username = try c.value(.username, or: "")
        name = try c.value(.name, or: username)
        displayName = try c.decodeIfPresent(String.self, forKey: .displayName)
        isAdmin = try c.value(.isAdmin, or: false)
        managed = try c.value(.managed, or: false)
        home = try c.value(.home, or: false)
        hasPin = try c.value(.hasPin, or: false)
        avatarUrl = try c.decodeIfPresent(String.self, forKey: .avatarUrl)
        avatarColor = try c.decodeIfPresent(String.self, forKey: .avatarColor)
        allLibraries = try c.value(.allLibraries, or: true)
        libraryIds = try c.value(.libraryIds, or: [])
        maxAge = try c.decodeIfPresent(Int.self, forKey: .maxAge)
        maxAgeSystem = try c.decodeIfPresent(String.self, forKey: .maxAgeSystem)
        birthMonth = try c.decodeIfPresent(String.self, forKey: .birthMonth)
        showLabels = try c.value(.showLabels, or: [])
        hideLabels = try c.value(.hideLabels, or: [])
        disabled = try c.value(.disabled, or: false)
        hasPassword = try c.value(.hasPassword, or: true)
        twoStep = try c.value(.twoStep, or: false)
        requestAccess = try c.decodeIfPresent(RequestAccess.self, forKey: .requestAccess)
    }

    private enum CodingKeys: String, CodingKey {
        case id, username, name, displayName, isAdmin, managed, home, hasPin, avatarUrl, avatarColor, allLibraries,
             libraryIds, maxAge, maxAgeSystem, birthMonth, showLabels, hideLabels, disabled, hasPassword, twoStep,
             requestAccess
    }
}

/// `POST /api/users`: a new account, or a managed profile (`managed`, no
/// password). Never an administrator: the server leaves making one to its
/// web app. Fields left `nil` are left out, so the server's defaults apply.
public struct NewUserAccount: Encodable, Hashable, Sendable {
    public var username: String
    public var password: String?
    public var displayName: String?
    public var managed: Bool
    public var home: Bool
    public var allLibraries: Bool
    public var libraryIds: [Int]
    public var maxAge: Int?
    public var maxAgeSystem: String?
    /// Instead of `maxAge`: the limit follows the profile's age from this birthday ("2015-03").
    public var birthMonth: String?
    public var showLabels: [String]?
    public var hideLabels: [String]?
    public var pin: String?
    public var requestAccess: RequestAccess?

    public init(username: String, password: String? = nil, displayName: String? = nil, managed: Bool = false,
                home: Bool = true, allLibraries: Bool = true, libraryIds: [Int] = [], maxAge: Int? = nil,
                maxAgeSystem: String? = nil, birthMonth: String? = nil, showLabels: [String]? = nil,
                hideLabels: [String]? = nil, pin: String? = nil, requestAccess: RequestAccess? = nil) {
        self.username = username
        self.password = password
        self.displayName = displayName
        self.managed = managed
        self.home = home
        self.allLibraries = allLibraries
        self.libraryIds = libraryIds
        self.maxAge = maxAge
        self.maxAgeSystem = maxAgeSystem
        self.birthMonth = birthMonth
        self.showLabels = showLabels
        self.hideLabels = hideLabels
        self.pin = pin
        self.requestAccess = requestAccess
    }
}

/// A signed-in session of an account (a browser, an app's sign-in before
/// apps had their own): `GET /api/users/{id}/devices`.
public struct UserDevice: Decodable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var userAgent: String?
    public var ip: String?
    public var lastSeenAt: Int

    public init(id: String, name: String, ip: String? = nil, lastSeenAt: Int = 0) {
        self.id = id
        self.name = name
        self.ip = ip
        self.lastSeenAt = lastSeenAt
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.value(.name, or: "")
        userAgent = try c.decodeIfPresent(String.self, forKey: .userAgent)
        ip = try c.decodeIfPresent(String.self, forKey: .ip)
        lastSeenAt = try c.value(.lastSeenAt, or: 0)
    }

    private enum CodingKeys: String, CodingKey { case id, name, userAgent, ip, lastSeenAt }
}

/// An app using an account, or allowed by it for another profile: `GET
/// /api/users/{id}/apps`. It acts as `profile`; `approvedBy` allowed it.
public struct UserApp: Decodable, Hashable, Sendable, Identifiable {
    public var id: Int
    /// The address of the app's description.
    public var clientId: String
    /// Pley's own apps: their name. Others: what the app calls itself, which Pley can't check.
    public var name: String?
    public var firstParty: Bool
    /// The host of `clientId`.
    public var host: String
    public var scopes: [String]
    public var profile: Person
    public var approvedBy: Person
    /// Of its last sign-in: "Android", "Firefox on Windows".
    public var device: String?
    public var ip: String?
    public var lastUsedAt: Int

    /// Who an app acts as, or who allowed it.
    public struct Person: Codable, Hashable, Sendable {
        public var id: Int
        public var name: String

        public init(id: Int, name: String) {
            self.id = id
            self.name = name
        }
    }

    public init(id: Int, clientId: String, name: String?, firstParty: Bool, host: String, profile: Person,
                approvedBy: Person, lastUsedAt: Int = 0) {
        self.id = id
        self.clientId = clientId
        self.name = name
        self.firstParty = firstParty
        self.host = host
        scopes = []
        self.profile = profile
        self.approvedBy = approvedBy
        self.lastUsedAt = lastUsedAt
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        clientId = try c.value(.clientId, or: "")
        name = try c.decodeIfPresent(String.self, forKey: .name)
        firstParty = try c.value(.firstParty, or: false)
        host = try c.value(.host, or: "")
        scopes = try c.value(.scopes, or: [])
        profile = try c.decode(Person.self, forKey: .profile)
        approvedBy = try c.decode(Person.self, forKey: .approvedBy)
        device = try c.decodeIfPresent(String.self, forKey: .device)
        ip = try c.decodeIfPresent(String.self, forKey: .ip)
        lastUsedAt = try c.value(.lastUsedAt, or: 0)
    }

    private enum CodingKeys: String, CodingKey {
        case id, clientId, name, firstParty, host, scopes, profile, approvedBy, device, ip, lastUsedAt
    }

    /// How it is called: Pley's own apps by name, others by host.
    public var label: String {
        if firstParty, let name, !name.isEmpty { return name }
        return host
    }
}

/// A link that makes an account: `GET /api/invites`, and what `POST
/// /api/invites` answers. `expiresAt` `nil`: never.
public struct Invitation: Decodable, Hashable, Sendable, Identifiable {
    public var id: String { code }
    public var code: String
    public var createdAt: Int
    public var expiresAt: Int?
    public var usesLeft: Int
    public var allLibraries: Bool
    public var libraryIds: [Int]
    public var maxAge: Int?
    /// What the administrator noted, for themselves ("for Sam").
    public var note: String?
    public var maxAgeSystem: String?
    public var showLabels: [String]
    public var hideLabels: [String]

    public init(code: String, createdAt: Int = 0, expiresAt: Int? = nil, usesLeft: Int = 1, note: String? = nil) {
        self.code = code
        self.createdAt = createdAt
        self.expiresAt = expiresAt
        self.usesLeft = usesLeft
        allLibraries = true
        libraryIds = []
        self.note = note
        showLabels = []
        hideLabels = []
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        code = try c.decode(String.self, forKey: .code)
        createdAt = try c.value(.createdAt, or: 0)
        expiresAt = try c.decodeIfPresent(Int.self, forKey: .expiresAt)
        usesLeft = try c.value(.usesLeft, or: 0)
        allLibraries = try c.value(.allLibraries, or: true)
        libraryIds = try c.value(.libraryIds, or: [])
        maxAge = try c.decodeIfPresent(Int.self, forKey: .maxAge)
        note = try c.decodeIfPresent(String.self, forKey: .note)
        maxAgeSystem = try c.decodeIfPresent(String.self, forKey: .maxAgeSystem)
        showLabels = try c.value(.showLabels, or: [])
        hideLabels = try c.value(.hideLabels, or: [])
    }

    private enum CodingKeys: String, CodingKey {
        case code, createdAt, expiresAt, usesLeft, allLibraries, libraryIds, maxAge, note, maxAgeSystem, showLabels,
             hideLabels
    }
}

/// `POST /api/invites`: `expiresInDays` (0: never), how many accounts it
/// makes (`uses`, 1 to 1000), and their access. A `nil` is left out.
public struct NewInvitation: Encodable, Hashable, Sendable {
    public var expiresInDays: Int
    public var uses: Int
    public var allLibraries: Bool
    public var libraryIds: [Int]
    public var maxAge: Int?
    public var maxAgeSystem: String?
    public var showLabels: [String]?
    public var hideLabels: [String]?
    public var note: String?

    public init(expiresInDays: Int, uses: Int, allLibraries: Bool = true, libraryIds: [Int] = [], maxAge: Int? = nil,
                maxAgeSystem: String? = nil, showLabels: [String]? = nil, hideLabels: [String]? = nil,
                note: String? = nil) {
        self.expiresInDays = expiresInDays
        self.uses = uses
        self.allLibraries = allLibraries
        self.libraryIds = libraryIds
        self.maxAge = maxAge
        self.maxAgeSystem = maxAgeSystem
        self.showLabels = showLabels
        self.hideLabels = hideLabels
        self.note = note
    }
}

/// The rating systems an age limit is picked and shown in: `GET
/// /api/ratings/systems`. `region` is the metadata region ("GB"), whose
/// ratings are a limit's when it names none.
public struct RatingSystems: Decodable, Hashable, Sendable {
    public var region: String?
    public var systems: [RatingSystem]

    public init(region: String? = nil, systems: [RatingSystem] = []) {
        self.region = region
        self.systems = systems
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        region = try c.decodeIfPresent(String.self, forKey: .region)
        systems = try c.value(.systems, or: [])
    }

    private enum CodingKeys: String, CodingKey { case region, systems }
}

/// A country's ratings, youngest first; `name` is the server's, in English.
public struct RatingSystem: Codable, Hashable, Sendable {
    public var country: String
    public var name: String
    public var ratings: [SystemRating]

    public init(country: String, name: String, ratings: [SystemRating]) {
        self.country = country
        self.name = name
        self.ratings = ratings
    }
}

/// A rating and the age it sets; `kind` "film" or "tv" when the name
/// means another age for the other.
public struct SystemRating: Codable, Hashable, Sendable {
    public var name: String
    public var age: Int
    public var kind: String?

    public init(name: String, age: Int, kind: String? = nil) {
        self.name = name
        self.age = age
        self.kind = kind
    }
}

/// A label on titles or in profiles' rules: `GET /api/labels`, with how
/// many titles carry it and how many rules name it.
public struct LabelUse: Decodable, Hashable, Sendable {
    public var label: String
    public var items: Int
    public var rules: Int

    public init(label: String, items: Int = 0, rules: Int = 0) {
        self.label = label
        self.items = items
        self.rules = rules
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        label = try c.decode(String.self, forKey: .label)
        items = try c.value(.items, or: 0)
        rules = try c.value(.rules, or: 0)
    }

    private enum CodingKeys: String, CodingKey { case label, items, rules }
}
