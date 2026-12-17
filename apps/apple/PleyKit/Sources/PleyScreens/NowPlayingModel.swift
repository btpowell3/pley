import Foundation
import PleyModel
import PleyPlayer

/// Now Playing's words and rows, from `AppModel.music`'s state: the mini
/// player (iPhone, iPad and Mac), the Now Playing sheet and window, and
/// Apple TV's Now Playing tab all show these.
public struct NowPlayingModel: Equatable, Sendable {
    /// One entry of Up next: its place in the queue, for `jump(to:)`.
    public struct Row: Identifiable, Hashable, Sendable {
        public var id: Int { position }
        public let position: Int
        public let itemId: Int
        public let title: String
        /// "Artist · Album".
        public let byline: String
        public let duration: String
        /// The track's own picture, else its album's.
        public let artPath: String?
        /// "Next: Second, Test Artist, 0:20".
        public let spoken: String
    }

    public let title: String
    public let artist: String?
    public let album: String?
    public let artistId: Int?
    public let albumId: Int?
    public let artPath: String?
    /// "Artist · Album", as the mini player says it.
    public let byline: String
    public let playing: Bool
    public let loading: Bool
    public let ended: Bool
    /// Why it doesn't play, as a sentence; `nil` while it does.
    public let error: String?
    public let shuffle: Bool
    public let hasNext: Bool
    public let upNext: [Row]
    /// What VoiceOver reads for the mini player: "Now playing, Song, Artist".
    public let spoken: String
    /// The audiobook playing, whose page the title opens; `nil` for music.
    public let bookId: Int?

    public var isBook: Bool { bookId != nil }

    public init(_ state: MusicState) {
        let track = state.track
        bookId = state.book?.id
        // A book shows its own title (the chapter is `BookPlaying`'s, as it moves with the place).
        title = state.book?.title ?? track?.title ?? ""
        artist = state.artist
        album = state.album
        artistId = state.artistId
        albumId = state.albumId
        artPath = state.artPath
        byline = [state.artist, state.album].compactMap { $0 }.joined(separator: " · ")
        playing = state.playing
        loading = state.loading
        ended = state.ended
        error = state.error?.text
        shuffle = state.shuffle
        hasNext = state.hasNext || state.chapter.map { $0 + 1 < state.chapters.count } ?? false
        upNext = state.isBook ? [] : state.upNext.map { position, item in
            let byline = [item.grandparentTitle, item.parentTitle].compactMap { $0 }.filter { !$0.isEmpty }
                .joined(separator: " · ")
            let duration = (item.durationMs ?? 0) > 0 ? Words.clock(ms: item.durationMs!) : ""
            let spoken = [item.title, item.grandparentTitle, Words.spokenDuration(ms: item.durationMs)]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
            return Row(position: position, itemId: item.id, title: item.title, byline: byline, duration: duration,
                       artPath: MusicState.artPath(item), spoken: spoken)
        }
        spoken = [localized("Now playing"), title, state.artist].compactMap { $0 }.filter { !$0.isEmpty }
            .joined(separator: ", ") + (state.error.map { ". " + $0.text } ?? "")
    }

    /// "1:05", the elapsed time.
    public static func elapsed(_ ms: Int) -> String { Words.clock(ms: max(ms, 0)) }

    /// "−2:10", the time left.
    public static func left(_ positionMs: Int, _ durationMs: Int) -> String {
        "−" + Words.clock(ms: max(durationMs - positionMs, 0))
    }

    /// "1 minute of 3 minutes", for VoiceOver's scrubber.
    public static func spokenTime(_ positionMs: Int, _ durationMs: Int) -> String {
        let at = positionMs < 1_000 ? localized("0 seconds") : Words.spokenDuration(ms: positionMs)
        let of = Words.spokenDuration(ms: durationMs)
        return of.isEmpty ? at : localized("\(at) of \(of)")
    }
}

/// What Now Playing shows of a book at its place: the chapter (or part)
/// playing, the scrubber's span (the chapter, in a part with chapters),
/// and the time left in the whole book at its speed.
public struct BookPlaying: Equatable, Sendable {
    /// One line of the Chapters list: a chapter of the part playing, or a part.
    public struct Entry: Identifiable, Hashable, Sendable {
        public enum Kind: Hashable, Sendable { case chapter, part }
        public var kind: Kind
        /// Its place among the chapters, or in the queue.
        public var position: Int
        public var title: String
        /// "1:02:03"; empty when not known.
        public var duration: String
        public var current: Bool

        public var id: String { "\(kind == .chapter ? "c" : "p")\(position)" }
    }

    /// The chapter's title, else the part's.
    public let title: String
    /// "Chapter 3 of 12", "Part 2 of 5"; empty for a book of one part without chapters.
    public let place: String
    /// "40 of 58": the chapter (or part) playing among them, beside Chapters; empty as `place` is.
    public let count: String
    /// The scrubber's span in the part: the chapter, else the whole part.
    public let startMs: Int
    public let durationMs: Int
    /// "7h 10m left": the book's time left at its speed.
    public let bookLeft: String
    /// The chapters of the part (a book in one file), else the parts.
    public let entries: [Entry]
    public let entriesAreChapters: Bool
    /// Whether Next chapter has somewhere to go: a chapter after this one,
    /// or a part after this one.
    public let hasNext: Bool

    public init(_ state: MusicState, positionMs: Int) {
        let window = AppModel.nowPlayingWindow(state, positionMs: positionMs)
        let at = state.chapterIndex(at: positionMs)
        let part = state.track
        title = window.title ?? part.map { BookWords.partTitle($0, position: state.index) } ?? ""
        startMs = window.startMs
        durationMs = window.durationMs
        hasNext = state.hasNext || at.map { $0 + 1 < state.chapters.count } ?? false
        if let at {
            place = localized("Chapter \(at + 1) of \(state.chapters.count)")
            count = localized("\(at + 1) of \(state.chapters.count)")
        } else if state.queue.count > 1 {
            place = BookWords.partOf(state.index, state.queue.count)
            count = localized("\(state.index + 1) of \(state.queue.count)")
        } else {
            place = ""
            count = ""
        }
        let after = state.queue.indices.contains(state.index + 1)
            ? state.queue[(state.index + 1)...].reduce(0) { $0 + ($1.durationMs ?? 0) } : 0
        let left = max(state.durationMs - positionMs, 0) + after
        let speed = state.speed > 0 ? state.speed : 1
        bookLeft = Words.timeLeft(positionMs: 0, durationMs: Int(Double(left) / speed))
        if !state.chapters.isEmpty {
            entriesAreChapters = true
            entries = state.chapters.enumerated().map { n, chapter in
                let length = max(state.chapterEnd(n) - chapter.startMs, 0)
                return Entry(kind: .chapter, position: n, title: BookWords.chapterTitle(chapter, index: n),
                             duration: length > 0 ? Words.clock(ms: length) : "", current: n == at)
            }
        } else {
            entriesAreChapters = false
            entries = state.queue.enumerated().map { n, item in
                Entry(kind: .part, position: n, title: BookWords.partTitle(item, position: n),
                      duration: (item.durationMs ?? 0) > 0 ? Words.clock(ms: item.durationMs!) : "",
                      current: n == state.index)
            }
        }
    }
}
