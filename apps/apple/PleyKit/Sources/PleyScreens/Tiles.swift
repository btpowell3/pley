import Foundation
import PleyModel

/// How a row's or a grid's tiles are shaped (Android's `RowShape`, the
/// web's `hubAspect`).
public enum RowShape: String, Sendable, Hashable {
    /// 16:9 stills: Continue Watching, and rows of episodes.
    case landscape
    /// 2:3 posters: movies, shows and seasons.
    case poster
    /// Music.
    case square

    /// The shape of `hub`'s tiles: Continue Watching as stills, music and
    /// audiobooks as squares (their libraries' rows and Continue Listening
    /// too), the rest by their first item.
    public static func of(_ hub: Hub, libraryKind: LibraryKind? = nil) -> RowShape {
        if hub.key.hasPrefix("continue_listening") { return .square }
        if hub.key.hasPrefix("continue") { return .landscape }
        if libraryKind == .music || libraryKind == .audiobooks { return .square }
        switch hub.items.first?.kind {
        case .episode?: return .landscape
        case .artist?, .album?, .track?, .audiobook?, .part?: return .square
        default: return .poster
        }
    }
}

/// One tile as the screens draw it, every word made already, so a view's
/// body only lays it out (and SwiftUI compares tiles cheaply).
public struct Tile: Identifiable, Hashable, Sendable {
    public var id: Int { item.id }
    /// What it opens and plays.
    public let item: ItemSummary
    public let shape: RowShape
    /// The caption's first line: the title, an episode's show in a still.
    public let title: String
    /// Its second line: "2016", "3 seasons", "S2 · E5 · 26 min left"; empty for none.
    public private(set) var subtitle: String
    /// Server paths of its picture, the best first: the next is tried when one is missing.
    public let pictures: [String]
    /// Played so far, 0 to 1; 0 when not in progress.
    public let progress: Double
    /// Watched, all of it.
    public let watched: Bool
    /// A show's or season's episodes not watched yet.
    public let unwatched: Int
    /// Its file's quality over its picture ("4K", "DV"): in a listing sorted
    /// by bitrate or filtered by resolution or dynamic range; else none.
    public let badges: [String]
    /// What VoiceOver says: "Arrival, 2016"; its state ("watched") is `spokenValue`.
    public let spokenLabel: String
    public let spokenValue: String

    /// `item` as a tile of `shape` (Android's `ArtworkTileModel.of`);
    /// `line`, when given, is its second line instead (a file's, sorted by
    /// bitrate), and `badges` go over its picture.
    public init(_ item: ItemSummary, shape: RowShape, line: String? = nil, badges: [String] = []) {
        self.item = item
        self.shape = shape
        let inProgress = Words.isInProgress(item)
        let left = inProgress ? Words.timeLeft(positionMs: item.userState.positionMs, durationMs: item.durationMs) : ""
        if shape == .landscape, item.kind == .episode {
            let show = item.grandparentTitle.flatMap { $0.isEmpty ? nil : $0 } ?? item.title
            title = show
            subtitle = [Words.episodeLabel(season: item.parentIndex, episode: item.index),
                        left.isEmpty ? (show != item.title ? item.title : "") : left]
                .filter { !$0.isEmpty }.joined(separator: " · ")
        } else {
            title = item.title
            subtitle = left.isEmpty ? Words.cardSubtitle(item) : left
        }
        if let line { subtitle = line }
        pictures = shape == .landscape ? Self.stills(item) : Self.posters(item)
        progress = inProgress ? Words.progress(item) : 0
        unwatched = item.kind == .show || item.kind == .season ? Words.unwatchedCount(item) : 0
        // A rewatch shows its progress, not the check.
        watched = item.userState.watched && unwatched == 0 && !inProgress
        self.badges = badges
        let spoken = Words.tileSpoken(item)
        // The badges are read after the title: "Dune, 2021, 4K, DV".
        spokenLabel = ([spoken.label] + badges).joined(separator: ", ")
        spokenValue = spoken.value
    }

    /// The tile with the profile's watch mark changed, as the screens show
    /// a mark at once, before the server's answer.
    public func marked(watched: Bool) -> Tile {
        var item = item
        item.userState.watched = watched
        if watched {
            item.userState.positionMs = 0
            if let leaves = item.leafCount { item.viewedLeafCount = leaves }
        } else if item.leafCount != nil {
            item.viewedLeafCount = 0
        }
        return Tile(item, shape: shape, line: shape == .poster && item.media != nil ? subtitle : nil, badges: badges)
    }

    /// A poster: its own, else its parent's (an episode's season), else its grandparent's (the show).
    public static func posters(_ item: ItemSummary) -> [String] {
        var out: [String] = []
        if let own = item.posterUrl, !own.isEmpty { out.append(own) }
        if let parent = item.parentId { out.append("/api/items/\(parent)/images/poster") }
        if let grandparent = item.grandparentId { out.append("/api/items/\(grandparent)/images/poster") }
        return out
    }

    /// A 16:9 still: a movie's backdrop first (its thumbnail is a frame
    /// grab), else its own thumbnail, then an episode's show backdrop, or
    /// another kind's own backdrop.
    public static func stills(_ item: ItemSummary) -> [String] {
        let backdrop = item.backdropUrl.flatMap { $0.isEmpty ? nil : $0 }
        var out: [String] = []
        if item.kind == .movie, let backdrop { out.append(backdrop) }
        if let thumb = item.thumbUrl, !thumb.isEmpty { out.append(thumb) }
        if item.kind == .episode, let show = item.grandparentId { out.append("/api/items/\(show)/images/backdrop") }
        if item.kind != .episode, let backdrop, !out.contains(backdrop) { out.append(backdrop) }
        return out
    }
}

extension Tile {
    /// `recording` as a wide tile, which plays it: its title, the line
    /// `RecordingRules.line` writes, its picture, its progress or its check.
    public init(recording: LiveRecording) {
        var item = ItemSummary(id: recording.itemId ?? 0, libraryId: 0, kind: recording.film ? .movie : .episode,
                               title: recording.title)
        item.parentIndex = recording.season
        item.index = recording.episode
        item.durationMs = recording.durationMs
        item.userState.positionMs = recording.watched ? 0 : recording.positionMs
        item.userState.watched = recording.watched
        self.item = item
        shape = .landscape
        title = recording.title
        subtitle = RecordingRules.line(recording)
        pictures = recording.itemId.map { [RecordingRules.picture($0)] } ?? []
        progress = RecordingRules.progress(recording)
        watched = recording.watched
        unwatched = 0
        badges = []
        spokenLabel = [recording.title, RecordingRules.spokenLine(recording)].filter { !$0.isEmpty }
            .joined(separator: ", ")
        // "watched", or the time left.
        spokenValue = Words.tileSpoken(item).value
    }

    /// `show` as a wide tile, which opens its page: its newest recording's
    /// picture, its title, "N episodes", and its unwatched count.
    public init(show: RecordingShow) {
        let latest = show.latest
        var item = ItemSummary(id: latest.itemId ?? 0, libraryId: 0, kind: .show, title: show.title)
        item.leafCount = show.count
        item.viewedLeafCount = show.count - show.unwatched
        item.userState.watched = show.unwatched == 0
        self.item = item
        shape = .landscape
        title = show.title
        subtitle = RecordingWords.episodes(show.count)
        pictures = latest.itemId.map { [RecordingRules.picture($0)] } ?? []
        progress = 0
        watched = show.unwatched == 0
        unwatched = show.unwatched
        badges = []
        // "Quiz Night, 2 episodes" and "1 unwatched episode", or "watched".
        let spoken = Words.tileSpoken(item)
        spokenLabel = spoken.label
        spokenValue = spoken.value
    }
}
