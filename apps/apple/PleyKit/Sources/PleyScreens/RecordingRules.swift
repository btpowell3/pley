import Foundation
import PleyModel
import PleyPlayer

/// Live TV's views: the guide and the channels (`LiveViewKind`, the one
/// kept), and the recordings, which are never kept.
public enum LiveTab: String, CaseIterable, Sendable {
    case guide, channels, recordings

    /// The kept view as a tab.
    public init(_ view: LiveViewKind) {
        switch view {
        case .guide: self = .guide
        case .channels: self = .channels
        }
    }

    /// The kept view this tab is; `nil` for Recordings.
    public var view: LiveViewKind? {
        switch self {
        case .guide: .guide
        case .channels: .channels
        case .recordings: nil
        }
    }

    public var title: String {
        switch self {
        case .guide: LiveViewKind.guide.title
        case .channels: LiveViewKind.channels.title
        case .recordings: RecordingWords.tab
        }
    }
}

/// A show of the Recordings view: what isn't a film, gathered by its
/// `group`. It is titled as its newest recording, whose picture it shows.
public struct RecordingShow: Hashable, Sendable, Identifiable {
    public let group: String
    public let title: String
    /// Its episodes, newest first.
    public let episodes: [LiveRecording]
    public let unwatched: Int

    public var id: String { group }
    public var count: Int { episodes.count }
    /// Its newest recording.
    public var latest: LiveRecording { episodes[0] }
}

/// The Recordings view's rows, from the recordings that play: Recently
/// recorded, Shows and Films.
public struct RecordingRows: Hashable, Sendable {
    public var recent: [LiveRecording] = []
    public var shows: [RecordingShow] = []
    public var films: [LiveRecording] = []

    public init(recent: [LiveRecording] = [], shows: [RecordingShow] = [], films: [LiveRecording] = []) {
        self.recent = recent
        self.shows = shows
        self.films = films
    }

    /// Nothing plays at all.
    public var isEmpty: Bool { recent.isEmpty && shows.isEmpty && films.isEmpty }
}

/// The Recordings view's rules, the same in every app
/// (packages/tv/test/fixtures/recordings.json): what plays, the rows, where
/// a recording starts, and when Live TV shows.
public enum RecordingRules {
    /// Recently recorded shows this many.
    public static let recentLimit = 20

    /// Only a recording done, with its item, plays.
    public static func plays(_ recording: LiveRecording) -> Bool {
        recording.state == "done" && recording.itemId != nil
    }

    /// Newest first by start, the later id first on the same start.
    static func newer(_ a: LiveRecording, _ b: LiveRecording) -> Bool {
        a.start != b.start ? a.start > b.start : a.id > b.id
    }

    /// The rows of `recordings`: the newest `recentLimit`, the shows
    /// (ordered by their newest recording, each with its episodes newest
    /// first), and the films, newest first.
    public static func rows(_ recordings: [LiveRecording]) -> RecordingRows {
        let playing = recordings.filter(plays).sorted(by: newer)
        var order: [String] = []
        var byGroup: [String: [LiveRecording]] = [:]
        for recording in playing where !recording.film {
            if byGroup[recording.group] == nil { order.append(recording.group) }
            byGroup[recording.group, default: []].append(recording)
        }
        // `playing` is newest first: each show's first is its newest, and the shows come in its order.
        let shows = order.map { group -> RecordingShow in
            let episodes = byGroup[group] ?? []
            return RecordingShow(group: group, title: episodes[0].title, episodes: episodes,
                                 unwatched: episodes.filter { !$0.watched }.count)
        }
        return RecordingRows(recent: Array(playing.prefix(recentLimit)), shows: shows,
                             films: playing.filter(\.film))
    }

    /// Where `recording` plays from: where it was stopped, unless it was watched.
    public static func startMs(_ recording: LiveRecording) -> Int {
        recording.watched ? 0 : max(recording.positionMs, 0)
    }

    /// What plays `recording`: its item, from `startMs`; `nil` for one that doesn't play.
    public static func request(_ recording: LiveRecording) -> PlayRequest? {
        guard plays(recording), let item = recording.itemId else { return nil }
        return PlayRequest(itemId: item, startMs: startMs(recording))
    }

    // MARK: Live TV

    /// Whether Live TV shows: it has channels, or the profile sees recordings.
    public static func showsLiveTv(available: Bool, hasRecordings: Bool) -> Bool {
        available || hasRecordings
    }

    /// Whether Live TV shows for `summary`.
    public static func showsLiveTv(_ summary: LiveSummary?) -> Bool {
        guard let summary else { return false }
        return showsLiveTv(available: summary.available, hasRecordings: summary.hasRecordings)
    }

    /// Live TV's views: Guide and Channels with channels, and Recordings
    /// while there are some; none when Live TV doesn't show.
    public static func tabs(available: Bool, hasRecordings: Bool) -> [LiveTab] {
        (available ? [.guide, .channels] : []) + (hasRecordings ? [.recordings] : [])
    }

    /// The view Live TV opens on: the kept one with channels, Recordings
    /// without; `nil` when Live TV doesn't show.
    public static func opens(available: Bool, hasRecordings: Bool, kept: LiveViewKind) -> LiveTab? {
        if available { return LiveTab(kept) }
        return hasRecordings ? .recordings : nil
    }

    // MARK: Tiles

    /// The line under a recording's title: an episode's number and its
    /// subtitle; else its subtitle; else its channel, day and time. A season
    /// the guide gives without an episode numbers nothing.
    public static func line(_ recording: LiveRecording, zone: TimeZone = .current) -> String {
        let subtitle = recording.subtitle.flatMap { $0.isEmpty ? nil : $0 }
        if recording.episode != nil {
            return [Words.episodeLabel(season: recording.season, episode: recording.episode), subtitle ?? ""]
                .filter { !$0.isEmpty }.joined(separator: " · ")
        }
        if let subtitle { return subtitle }
        return aired(recording, zone: zone)
    }

    /// Its channel and the day it was recorded: "Pley One · Fri 30 Oct".
    /// With neither an episode's number nor a subtitle, the time too, or two
    /// of one day would read the same: "Pley One · Fri 30 Oct · 1:19 PM".
    public static func aired(_ recording: LiveRecording, zone: TimeZone = .current) -> String {
        let start = Date(timeIntervalSince1970: TimeInterval(recording.start))
        let named = recording.episode != nil || recording.subtitle?.isEmpty == false
        return [recording.channelName, DateFormats.date(start, .weekday, zone: zone),
                named ? "" : DateFormats.time(start, zone: zone)]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// What VoiceOver says for a recording's line: the episode in words.
    static func spokenLine(_ recording: LiveRecording) -> String {
        guard recording.episode != nil else { return line(recording) }
        let subtitle = recording.subtitle.flatMap { $0.isEmpty ? nil : $0 }
        return [Words.spokenEpisode(season: recording.season, episode: recording.episode), subtitle ?? ""]
            .filter { !$0.isEmpty }.joined(separator: ", ")
    }

    /// The picture of `itemId`: the guide's, or a frame of the recording.
    public static func picture(_ itemId: Int) -> String { "/api/items/\(itemId)/images/thumb" }

    /// How much of `recording` was played, 0 to 1: 0 once watched.
    public static func progress(_ recording: LiveRecording) -> Double {
        guard !recording.watched, recording.positionMs > 0, let duration = recording.durationMs, duration > 0 else {
            return 0
        }
        return min(1, Double(recording.positionMs) / Double(duration))
    }
}

/// The Recordings view's words.
public enum RecordingWords {
    public static var tab: String { localized("Recordings") }
    public static var recent: String { localized("Recently recorded") }
    public static var shows: String {
        localized(keyed: LocalizedStringResource("live.recordings.shows", defaultValue: "Shows",
                                                 bundle: .atURL(Bundle.module.bundleURL)))
    }
    public static var films: String { localized("Films") }
    public static var emptyTitle: String { localized("Nothing recorded yet") }
    public static var emptyHint: String { localized("Programs recorded from the guide in Pley's web app show here.") }
    public static var didntLoad: String { localized("The recordings didn't load") }
    /// The empty state's words: its title, then its hint.
    public static var empty: String { "\(emptyTitle)\n\(emptyHint)" }
    /// "12 episodes".
    public static func episodes(_ count: Int) -> String { localized("\(count) episodes") }
}
