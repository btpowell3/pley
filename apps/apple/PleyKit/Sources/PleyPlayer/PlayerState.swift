import Foundation
import PleyModel
import PleyData
import PleySubtitles

/// What the player screens show, from `PlaybackController`.
public struct PlayerState: Equatable, Sendable {
    public enum Phase: Equatable, Sendable {
        /// Asking the server, or opening the media.
        case preparing
        /// Meant to play, waiting for data.
        case buffering
        case playing
        case paused
        /// The media played to its end.
        case ended
        /// It stopped: `message` says why, as a sentence; `canRetry` offers Try again.
        case failed(message: String, canRetry: Bool)
    }

    public var phase: Phase = .preparing
    public var positionMs = 0
    public var durationMs = 0
    public var bufferedMs = 0
    /// The movie ("Arrival (2016)") or the show.
    public var title = ""
    /// An episode's "S1 E2 · Title".
    public var subtitle: String?
    /// How the session plays; `nil` before the server answered.
    public var method: PlaybackMethod?
    /// A download plays from this device, with no session on the server.
    public var downloaded = false
    /// The audio is converted while the video plays as it is or repackaged.
    public var audioConverted = false
    /// Why it isn't played as it is (the server's reasons).
    public var reasons: [String] = []
    /// What the screen gets of HDR video ("HDR10", "SDR (tone-mapped)").
    public var videoRange: String?
    /// A short note for a few seconds ("The server can't convert this fast enough").
    public var notice: String?
    /// The server stopped the session (an administrator, or the profile elsewhere).
    public var stoppedByServer = false
    /// The Quality menu, the one chosen selected: Original, Automatic, then
    /// the file's qualities (docs/QUALITY.md, "The menu").
    public var qualities: [MenuChoice] = []
    /// What plays, by the menu's words: "Automatic · 8 Mbps 1080p", "Original".
    public var quality = localized("Automatic")
    /// Why it plays lower than the original when the player chose it
    /// ("Lowered for your connection"); `nil` otherwise.
    public var qualityNote: String?
    /// What the server's conversion makes of the video ("H.264 1280×720"), once it runs.
    public var videoOut: String?
    /// The item playing; it changes when the next episode plays.
    public var itemId: Int?
    /// "Skip Intro" or "Skip Credits" while the playhead is in one; `skip()` skips it.
    public var skipLabel: String?
    /// Skip shows by itself, without the controls: its first 8 seconds in
    /// a segment (`SkipWindow`). After them it shows only with the controls.
    public var skipAlone = false
    /// What plays next, while its card shows.
    public var upNext: UpNextCard?
    /// Something can play next (a show's next episode, a queue's next entry): Next shows.
    public var hasNext = false
    /// Something played before (the show's episode before this one, a
    /// queue's entry before it): Previous shows.
    public var hasPrevious = false
    /// An episode played by itself or in its show's shuffle, on a server
    /// that shuffles: Shuffle shows (`shuffling`, whether it is on).
    public var canShuffle = false
    public var shuffling = false
    /// What the player lists to jump to: the season's episodes, or the
    /// queue's entries around what plays; `nil` until read, or with none.
    public var episodes: EpisodeList?
    /// The file's chapters, the one playing marked.
    public var chapters: [ChapterChoice] = []
    /// The Audio menu: the file's audio tracks, the one playing selected; ids are stream indexes.
    public var audio: [MenuChoice] = []
    /// The Subtitles menu: Off, then the file's subtitle tracks, the one
    /// shown selected; ids are stream indexes (`MenuChoice.off` for Off).
    /// Empty when the file has none.
    public var subtitles: [MenuChoice] = []
    /// The subtitles' offset, in ms (positive: later); see `SubtitleSync`.
    public var subtitleOffsetMs = 0
    /// The subtitles shown can be moved in time: those this player draws, not burned in.
    public var canSyncSubtitles = false
    /// The picture subtitles are burned into the video by the server's conversion.
    public var subtitlesBurnedIn = false
    /// The subtitles shown are text, which the subtitle style is for:
    /// pictures keep their own look, and Off has nothing to style.
    public var textSubtitles = false
    /// The subtitle style, as Settings' Subtitles has it too.
    public var subtitleStyle = SubtitleOverrides()
    /// What the subtitle layer draws now.
    public var cues: ShownSubtitles = .none
    /// "Find Subtitles…" is offered: the file streams from the server.
    public var canFindSubtitles = false
    /// The playback speed, 1 normal (`PlaybackController.setSpeed`), for this title.
    public var speed: Double = 1

    public init() {}

    /// The Speed menu, the speed playing selected; ids are `PlaybackSpeeds.id`.
    public var speeds: [MenuChoice] {
        PlaybackSpeeds.all.map { MenuChoice(id: PlaybackSpeeds.id($0), label: PlaybackSpeeds.label($0),
                                            selected: $0 == speed) }
    }

    /// "1.5×", for the menu's second line.
    public var speedLabel: String { PlaybackSpeeds.label(speed) }

    /// "Off", or the subtitles shown ("English (SRT)").
    public var subtitleLabel: String { subtitles.first(where: \.selected)?.label ?? PlayerTexts.subtitlesOff }

    /// The Subtitle style menus (Size, Background, Font, Position) while
    /// text subtitles show; empty otherwise, as on Android.
    public var subtitleStyleMenus: [SubtitleStyleMenu] {
        textSubtitles ? SubtitleStyleMenu.all(subtitleStyle) : []
    }

    /// "+0.5 s", "−1.2 s", "0.0 s".
    public var subtitleOffsetLabel: String { SubtitleSync.label(subtitleOffsetMs) }

    /// "Direct play", "Direct stream", "Transcoding", "Direct stream · Audio
    /// transcoding", as the other apps say it, or "Downloaded"; `nil` before the server answered.
    public var methodLabel: String? {
        if downloaded { return PlayerTexts.downloaded }
        guard let method else { return nil }
        return Self.label(of: method, audioConverted: audioConverted)
    }

    /// `method` in those words, for what plays without a `PlayerState`
    /// too (a Live TV channel): "· Audio transcoding" after it when the
    /// audio is converted and the video isn't.
    public static func label(of method: PlaybackMethod, audioConverted: Bool) -> String {
        let base = switch method {
        case .direct: localized("Direct play")
        case .remux: localized("Direct stream")
        case .transcode: localized("Transcoding")
        default: method.rawValue.capitalized
        }
        return audioConverted && method != .transcode ? localized("\(base) · Audio transcoding") : base
    }

    /// Whether Skip shows, with the player's controls showing or not: by
    /// itself in its first 8 seconds, then only with the controls.
    public func skipShown(withControls controls: Bool) -> Bool {
        skipLabel != nil && (skipAlone || controls)
    }

    /// Whether the player is past preparing and hasn't failed.
    public var isFailed: Bool {
        if case .failed = phase { return true }
        return false
    }
}

/// The speeds the player offers, the Android app's: 0.5× to 2×, 1× normal.
public enum PlaybackSpeeds {
    public static let all: [Double] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    /// The speed offered nearest `speed`.
    public static func nearest(_ speed: Double) -> Double {
        all.min { abs($0 - speed) < abs($1 - speed) } ?? 1
    }

    /// "0.5", "1", "1.25": a menu choice's id.
    public static func id(_ speed: Double) -> String {
        speed == speed.rounded() ? String(Int(speed)) : String(speed)
    }

    /// "0.5×", "1×", "1.25×".
    public static func label(_ speed: Double) -> String { id(speed) + "×" }

    /// The speed of a menu choice's id; `nil` for none offered.
    public static func speed(id: String) -> Double? { Double(id).flatMap { all.contains($0) ? $0 : nil } }
}

/// The card for what plays next: its words and its countdown.
public struct UpNextCard: Equatable, Sendable {
    public var itemId: Int
    public var title: String
    /// "Up next · S1 E2".
    public var heading: String
    /// Seconds before it plays by itself; `nil` while no countdown runs.
    public var secondsLeft: Int?

    public init(itemId: Int, title: String, heading: String, secondsLeft: Int? = nil) {
        self.itemId = itemId
        self.title = title
        self.heading = heading
        self.secondsLeft = secondsLeft
    }

    /// "Play Next (8)" while counting down, else "Play Next".
    public var playLabel: String { secondsLeft.map { localized("Play Next (\($0))") } ?? localized("Play Next") }
}

/// A chapter in the player's Chapters menu.
public struct ChapterChoice: Equatable, Hashable, Sendable, Identifiable {
    /// Its place in the file's chapters, from 0.
    public var index: Int
    /// The chapter's title, else "Chapter 3".
    public var title: String
    public var startMs: Int
    /// The playhead is in it.
    public var current: Bool

    public var id: Int { index }

    public init(index: Int, title: String, startMs: Int, current: Bool = false) {
        self.index = index
        self.title = title
        self.startMs = startMs
        self.current = current
    }

    /// The menu's line: "Intro · 0:10".
    public var label: String { "\(title) · \(Words.clock(ms: startMs))" }
}

/// A choice in one of the player's menus.
public struct MenuChoice: Equatable, Hashable, Sendable, Identifiable {
    /// The Quality menu's Original.
    public static let original = "original"
    /// The Subtitles menu's Off.
    public static let off = "off"

    public var id: String
    public var label: String
    /// A second line ("The file as it is").
    public var detail: String?
    public var selected: Bool

    public init(id: String, label: String, detail: String? = nil, selected: Bool = false) {
        self.id = id
        self.label = label
        self.detail = detail
        self.selected = selected
    }
}

/// The player's words for people.
/// The player's list of what it plays (the web's Episodes menu): the
/// season's episodes, or a shuffle's, playlist's or collection's entries.
public struct EpisodeList: Equatable, Sendable {
    /// "Episodes", or "Queue".
    public var title: String
    /// In a queue, "3 of 40".
    public var position: String?
    public var entries: [EpisodeEntry]
}

/// One of the list's entries.
public struct EpisodeEntry: Equatable, Sendable, Identifiable {
    /// Its place in the queue, or the episode's id in a season.
    public var id: String { queueIndex.map { "q\($0)" } ?? "e\(itemId)" }
    public var itemId: Int
    /// Its place in the queue; `nil` for a season's episode.
    public var queueIndex: Int?
    public var title: String
    /// "S1 E3", with the show's name in a queue ("The Office · S1 E3"), or a movie's year.
    public var detail: String
    /// It plays now.
    public var current: Bool
    /// A queue played it already.
    public var played: Bool

    public init(_ item: ItemSummary, queueIndex: Int?, current: Bool, played: Bool) {
        itemId = item.id
        self.queueIndex = queueIndex
        title = item.title
        let label = item.kind == .episode ? Words.episode(season: item.parentIndex, episode: item.index) : ""
        let show = queueIndex != nil && item.kind == .episode ? item.grandparentTitle ?? "" : ""
        let year = item.kind == .episode ? "" : item.year.map(String.init) ?? ""
        detail = [show, label, year].filter { !$0.isEmpty }.joined(separator: " · ")
        self.current = current
        self.played = played
    }
}

enum PlayerTexts {
    static var stoppedByServer: String { localized("Playback was stopped by the server's administrator.") }
    static var nothingToPlay: String { localized("This item has no file to play.") }
    static var slowServer: String {
        localized("The server can't convert this video fast enough; a lower quality would play smoothly.")
    }
    static var automaticHint: String { localized("Dynamically adjust to conditions") }
    static var lastEpisode: String { localized("This is the last episode") }
    static var nothingNext: String { localized("Nothing plays next") }
    static var firstEpisode: String { localized("This is the first episode") }
    static var firstInQueue: String { localized("This is the first one") }
    static var shuffleOn: String { localized("Shuffle is now on. Episodes will play in a random order.") }
    static var shuffleOff: String { localized("Shuffle is now off. Episodes will play in order.") }
    static var nothingToShuffle: String { localized("This show has no other episodes to shuffle.") }
    static var episodes: String { localized("Episodes") }
    static var queue: String { localized("Queue") }
    static func position(_ n: Int, of count: Int) -> String { localized("\(n) of \(count)") }
    /// The Subtitles menu's Off (Spanish "Desactivados": los subtítulos).
    static var subtitlesOff: String {
        localized(keyed: LocalizedStringResource("subtitles.off", defaultValue: "Off",
                                                 bundle: .atURL(Bundle.module.bundleURL)))
    }
    static var subtitlesFailed: String { localized("The subtitles couldn't be loaded.") }
    static var burnedIn: String { localized("Burned into the video") }
    static var subtitleAdded: String { localized("Subtitles added") }
    static var downloaded: String { localized("Downloaded") }
    static var reconnecting: String { localized("Reconnecting…") }

    /// The menu's Automatic while it plays `playing`: "Automatic · 8 Mbps 1080p".
    static func automatic(_ playing: String) -> String { localized("Automatic · \(playing)") }

    /// Automatic's second line while it plays below the original: "Now 8 Mbps 1080p".
    static func now(_ playing: String) -> String { localized("Now \(playing)") }

    /// Said once when Automatic goes down to `label`.
    static func lowered(to label: String) -> String { localized("Quality lowered to \(label)") }

    /// Why Automatic plays lower.
    static func lowered(_ reason: LoweredFor) -> String {
        switch reason {
        case .network: localized("Lowered for your connection")
        case .device: localized("Lowered for this device")
        }
    }

    /// Why a fallback plays something else than the original.
    static func fallback(_ reason: FallbackReason) -> String {
        switch reason {
        case .unplayable: localized("This device couldn't play the original file.")
        case .notSmooth: localized("The original didn't play smoothly on this device.")
        }
    }

    static func stopped(_ message: String?) -> String {
        guard let message, !message.isEmpty else { return stoppedByServer }
        return localized("Playback was stopped by the server's administrator. \(message)")
    }

    /// The event stream's `session_stopped`: "Playback was stopped by the
    /// server's administrator: <message>", or "Playback was stopped from
    /// another device" when the profile stopped it itself.
    static func stoppedFromElsewhere(_ message: String?, byAdmin: Bool) -> String {
        guard byAdmin else { return localized("Playback was stopped from another device") }
        guard let message, !message.isEmpty else { return stoppedByServer }
        return localized("Playback was stopped by the server's administrator: \(message)")
    }

    static func failure(_ failure: Failure, detail: String?) -> String {
        switch failure {
        case .unplayable: localized("This video can't be played on this device.")
        case .stuck: localized("The video stops at the same place each time.")
        case .stopped: localized("Playback stopped and couldn't start again.")
        case .network: localized("The server couldn't be reached.")
        case .engine: localized("The player stopped unexpectedly.")
        }
    }

    /// An episode's "S1 E2".
    static func episodeLabel(season: Int?, episode: Int?) -> String {
        switch (season, episode) {
        case let (season?, episode?): localized("S\(season) E\(episode)")
        case let (season?, nil): localized("S\(season)")
        case let (nil, episode?): localized("E\(episode)")
        case (nil, nil): ""
        }
    }
}
