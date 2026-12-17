import Combine
import Foundation
import PleyData
import PleyModel
import PleyNetwork
import PleyPlayer

/// Audiobooks' words, the web's and Android's.
public enum BookWords {
    public static var play: String { localized("Play") }
    public static var resume: String { localized("Resume") }
    public static var listenAgain: String { localized("Listen again") }
    public static var fromStart: String { localized("From the start") }
    public static var markFinished: String { localized("Mark as finished") }
    public static var markUnfinished: String { localized("Mark as unfinished") }
    public static var chapters: String { localized("Chapters") }
    public static var parts: String { localized("Parts") }
    public static var speed: String { localized("Speed") }
    public static var previousChapter: String { localized("Previous chapter") }
    public static var nextChapter: String { localized("Next chapter") }
    public static var notFound: String { localized("This audiobook isn't available") }
    public static var downloadBook: String { localized("Download book") }

    /// "Chapter 3" for a chapter without a title of its own.
    public static func chapterTitle(_ chapter: Chapter, index: Int) -> String {
        let title = (chapter.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return title.isEmpty ? localized("Chapter \(index + 1)") : title
    }

    /// "Part 2" for a part whose title is only its file's name.
    public static func partTitle(_ part: ItemSummary, position: Int) -> String {
        let title = part.title.trimmingCharacters(in: .whitespacesAndNewlines)
        return title.isEmpty ? localized("Part \(position + 1)") : title
    }

    /// "The Expanse, book 2"; the series alone without its place in it.
    public static func series(_ book: Book?) -> String? {
        guard let series = book?.series?.trimmingCharacters(in: .whitespaces), !series.isEmpty else { return nil }
        guard let index = book?.seriesIndex else { return series }
        let number = index.formatted(.number.precision(.fractionLength(0...2)).locale(ShownLanguage.locale))
        return localized("\(series), book \(number)")
    }

    /// "By Ann Leckie".
    public static func writtenBy(_ names: [String]) -> String? {
        let list = Words.names(names)
        return list.isEmpty ? nil : localized("By \(list)")
    }

    /// "Read by Adjoa Andoh".
    public static func readBy(_ names: [String]) -> String? {
        let list = Words.names(names)
        return list.isEmpty ? nil : localized("Read by \(list)")
    }

    /// "37% heard": never 100 % before the end.
    public static func heard(_ fraction: Double) -> String {
        let floored = min(0.99, (fraction * 100).rounded(.down) / 100)
        let percent = floored.formatted(.percent.precision(.fractionLength(0)).locale(ShownLanguage.locale))
        return localized("\(percent) heard")
    }

    /// "1.25×": a speed as the speed button says it.
    public static func speedLabel(_ speed: Double) -> String {
        let number = speed.formatted(.number.precision(.fractionLength(0...2)).locale(ShownLanguage.locale))
        return localized("\(number)×")
    }

    /// "Speed 1.25×", for VoiceOver.
    public static func speedSpoken(_ speed: Double) -> String { localized("Speed \(speedLabel(speed))") }

    /// "Back 15 seconds", "Forward 30 seconds".
    public static func back(_ seconds: Int) -> String { localized("Back \(seconds) seconds") }
    public static func forward(_ seconds: Int) -> String { localized("Forward \(seconds) seconds") }

    /// "Part 2 of 5": the part a book goes on from.
    public static func partOf(_ position: Int, _ count: Int) -> String {
        localized("Part \(position + 1) of \(count)")
    }
}

/// A row of a book's page: a chapter of a book in one file, or a part.
public struct BookRow: Hashable, Sendable, Identifiable {
    public enum Kind: Hashable, Sendable { case chapter, part }

    public var kind: Kind
    /// Its place among the chapters, or among the parts.
    public var position: Int
    /// The part it plays (a chapter's: the book's one part).
    public var partId: Int
    /// Where it starts in its part.
    public var startMs: Int
    public var title: String
    /// "1:02:03"; empty when not known.
    public var duration: String
    /// A part's share heard, 0 to 1; 0 for a chapter.
    public var fraction: Double
    /// A part heard to its end.
    public var heard: Bool
    /// "Chapter 3, Into the Woods, 34 minutes": what VoiceOver reads.
    public var spoken: String

    public var id: String { "\(kind == .chapter ? "chapter" : "part")-\(partId)-\(position)" }
}

/// An audiobook's page (the web's BookView, Android's book page): its
/// cover, its series and place in it, who wrote and reads it, its year,
/// length and parts, and how far the profile is in it (a bar, the share
/// heard, the time left, and the part it goes on from); then its chapters
/// (a book in one file) or its parts.
public struct BookPage: Hashable, Sendable {
    public var id: Int
    public var title: String
    public var posters: [String]
    public var series: String?
    public var writtenBy: String?
    public var readBy: String?
    /// "2019 · 11h 32m · 3 parts".
    public var facts: String
    public var summary: String?
    public var genres: [String]
    /// How much is heard, 0 to 1.
    public var fraction: Double
    public var started: Bool
    public var finished: Bool
    /// "37% heard · 7h 10m left"; empty before it's started and once finished.
    public var progress: String
    /// "Part 2 of 5", where Resume goes on from a book of several parts; else empty.
    public var resumesIn: String
    /// Play, Resume or Listen again.
    public var playLabel: String
    /// Chapters (a book in one file with chapters) or parts.
    public var rows: [BookRow]
    public var rowsTitle: String
    public var partsLoading: Bool

    public init(_ detail: ItemDetail, parts: [ItemSummary]?, chapters: [Chapter], onDeck: ItemSummary?) {
        let list = parts ?? []
        let s = detail.summary
        let total = s.durationMs ?? list.reduce(0) { $0 + ($1.durationMs ?? 0) }
        let heardMs = list.reduce(0) { $0 + ($1.userState.watched ? ($1.durationMs ?? 0) : $1.userState.positionMs) }
        id = detail.id
        title = detail.title
        posters = Tile.posters(s)
        series = BookWords.series(detail.book)
        writtenBy = BookWords.writtenBy(detail.book?.authors ?? s.authors ?? [])
        readBy = BookWords.readBy(detail.book?.narrators ?? [])
        let count = list.isEmpty ? s.leafCount ?? 0 : list.count
        facts = [detail.year.map(String.init), total > 0 ? Words.duration(ms: total) : nil,
                 count > 1 ? localized("\(count) parts") : nil].compactMap { $0 }.joined(separator: " · ")
        summary = s.summary.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        genres = detail.genres
        finished = !list.isEmpty && list.allSatisfy(\.userState.watched)
        started = !finished && heardMs > 0
        fraction = finished ? 1 : total > 0 ? min(max(Double(heardMs) / Double(total), 0), 1) : 0
        progress = started
            ? [BookWords.heard(fraction), Words.timeLeft(positionMs: heardMs, durationMs: total)]
                .filter { !$0.isEmpty }.joined(separator: " · ")
            : ""
        let resume = Self.resumePoint(list, onDeck: onDeck)
        resumesIn = started && list.count > 1 ? BookWords.partOf(resume.index, list.count) : ""
        playLabel = finished ? BookWords.listenAgain : started ? BookWords.resume : BookWords.play
        partsLoading = parts == nil
        if list.count == 1, chapters.count > 1 {
            rowsTitle = BookWords.chapters
            rows = Self.chapterRows(chapters, part: list[0])
        } else {
            rowsTitle = BookWords.parts
            rows = list.enumerated().map { n, part in
                let title = BookWords.partTitle(part, position: n)
                let duration = (part.durationMs ?? 0) > 0 ? Words.clock(ms: part.durationMs!) : ""
                return BookRow(kind: .part, position: n, partId: part.id, startMs: 0, title: title, duration: duration,
                               fraction: part.userState.watched ? 1 : Words.progress(part),
                               heard: part.userState.watched,
                               spoken: [title, Words.spokenDuration(ms: part.durationMs)].filter { !$0.isEmpty }
                                   .joined(separator: ", "))
            }
        }
    }

    /// Where Play goes on in a book of `parts`: the server's on-deck part
    /// (the one part way through, else the first not heard), from where it
    /// stopped; the first part with the server's answer missing (offline),
    /// worked out the same way; a book heard to its end from its start.
    public static func resumePoint(_ parts: [ItemSummary], onDeck: ItemSummary?) -> (index: Int, atMs: Int) {
        guard !parts.isEmpty, !parts.allSatisfy(\.userState.watched) else { return (0, 0) }
        if let onDeck, let at = parts.firstIndex(where: { $0.id == onDeck.id }) {
            let part = parts[at]
            return (at, part.userState.watched ? 0 : max(part.userState.positionMs, onDeck.userState.positionMs))
        }
        if let at = parts.firstIndex(where: { !$0.userState.watched && $0.userState.positionMs > 0 }) {
            return (at, parts[at].userState.positionMs)
        }
        return (parts.firstIndex { !$0.userState.watched } ?? 0, 0)
    }

    static func chapterRows(_ chapters: [Chapter], part: ItemSummary) -> [BookRow] {
        let sorted = chapters.sorted { $0.startMs < $1.startMs }
        return sorted.enumerated().map { n, chapter in
            let end = n + 1 < sorted.count ? sorted[n + 1].startMs : chapter.endMs > chapter.startMs
                ? chapter.endMs : part.durationMs ?? 0
            let length = max(end - chapter.startMs, 0)
            let title = BookWords.chapterTitle(chapter, index: n)
            return BookRow(kind: .chapter, position: n, partId: part.id, startMs: chapter.startMs, title: title,
                           duration: length > 0 ? Words.clock(ms: length) : "", fraction: 0, heard: false,
                           spoken: [title, Words.spokenDuration(ms: length)].filter { !$0.isEmpty }
                               .joined(separator: ", "))
        }
    }
}

/// An audiobook's page: the book (`GET /api/items/{id}`), its parts
/// (`/children`), where it goes on (`/on-deck`), and for a book in one
/// file, that file's chapters. Play goes on where the profile is in the
/// book on any device, or plays and pauses it while it is in the player;
/// From the start and Mark as finished are beside it; a row plays the
/// book from that chapter or part. Download fetches every part.
@MainActor
public final class BookModel: ObservableObject {
    public enum State: Equatable {
        case loading, loaded, notFound
        case failed(String)
    }

    /// The book's Download button, as its parts' downloads are.
    public enum DownloadButton: Hashable, Sendable {
        case download
        /// On its way: in words, and how far, 0 to 1.
        case progress(String, Double)
        case downloaded
        /// A part stopped: why; Try again.
        case failed(String)
    }

    @Published public private(set) var state: State = .loading
    @Published public private(set) var page: BookPage?

    public let app: AppModel
    public let itemId: Int
    private var detail: ItemDetail?
    private var parts: [ItemSummary]?
    private var chapters: [Chapter] = []
    private var onDeck: ItemSummary?
    private var listeners: Set<AnyCancellable> = []

    public init(app: AppModel, itemId: Int) {
        self.app = app
        self.itemId = itemId
        // A download's progress shows on its button; what plays, on its row.
        app.downloads.changed.sink { [weak self] in
            Task { @MainActor in self?.objectWillChange.send() }
        }.store(in: &listeners)
        app.$change.dropFirst().compactMap { $0 }.sink { [weak self] change in
            guard let self else { return }
            let mine = change.names(self.itemId, parent: nil) || change.parentIds.contains(self.itemId)
                || self.parts?.contains { change.itemIds.contains($0.id) } == true
            if mine || change.everything { Task { await self.load() } }
        }.store(in: &listeners)
    }

    /// Whether this book is the one in the player, not played to its end.
    public var inPlayer: Bool {
        let state = app.music.state
        return state.book?.id == itemId && !state.ended
    }

    /// Whether Play shows Pause: this book plays.
    public var playing: Bool { inPlayer && app.music.state.playing }

    public var canPlay: Bool { !(parts?.isEmpty ?? true) }

    /// Whether `row` is what plays now.
    public func isPlaying(_ row: BookRow) -> Bool {
        let state = app.music.state
        guard inPlayer, state.track?.id == row.partId else { return false }
        if row.kind == .part { return true }
        return state.chapterIndex(at: app.music.progress.positionMs) == row.position
    }

    public func load() async {
        guard let api = await app.session.api else { return }
        if case .failed = state { state = .loading }
        do {
            let id = itemId
            let app = app
            let online = !app.offline
            async let found = app.cached(SnapshotKeys.item(id)) { try await $0.item(id) }
            async let list = app.cached(SnapshotKeys.children(id)) { try await $0.children(id) }
            async let deck: ItemSummary? = online ? (try? await api.onDeck(id)) ?? nil : nil
            let book = try await found
            guard book.kind == .audiobook else {
                state = .notFound
                return
            }
            // Without its parts the page can't play: a failure shows, with Try again.
            var children = try await list
            onDeck = await deck
            if let local = app.downloads.local {
                // Where a downloaded part was left here is the latest this device knows, offline.
                for (n, part) in children.enumerated() where app.offline {
                    if let saved = await local.detail(part.id) { children[n].userState = saved.userState }
                }
            }
            detail = book
            parts = children.filter { $0.kind == .part }
            chapters = []
            if let only = parts, only.count == 1 {
                let partId = only[0].id
                let file = try? await app.cached(SnapshotKeys.item(partId)) { try await $0.item(partId) }
                chapters = file?.files.first?.chapters ?? []
                if chapters.isEmpty { chapters = await app.downloads.local?.detail(partId)?.files.first?.chapters ?? [] }
            }
            rebuild()
            state = .loaded
        } catch is CancellationError {
        } catch PleyError.signedOut {
        } catch PleyError.api(status: 404, _, _) {
            page = nil
            state = .notFound
        } catch {
            if page == nil { state = .failed(describe(error)) }
        }
    }

    // MARK: Playing

    /// Play: pauses or plays on the book in the player; else goes on
    /// where the profile is in it, or starts it again once heard to its end.
    public func play() async {
        if inPlayer {
            app.music.toggle()
            return
        }
        guard let parts, let detail else { return }
        let point = BookPage.resumePoint(parts, onDeck: onDeck)
        await app.playBook(detail.summary, parts: parts, start: point.index, atMs: point.atMs)
    }

    /// From the start of its first part.
    public func playFromStart() async {
        guard let parts, let detail else { return }
        await app.playBook(detail.summary, parts: parts, start: 0, atMs: 0)
    }

    /// A row: the chapter or part playing pauses or plays on; another
    /// plays the book from its start (a part part way through, from where it stopped).
    public func play(_ row: BookRow) async {
        guard let parts, let detail, let at = parts.firstIndex(where: { $0.id == row.partId }) else { return }
        if isPlaying(row) {
            app.music.toggle()
            return
        }
        if row.kind == .chapter, inPlayer, app.music.state.track?.id == row.partId {
            app.music.jumpToChapter(row.position)
            app.music.play()
            return
        }
        let part = parts[at]
        let start = row.kind == .chapter ? row.startMs : part.userState.watched ? 0 : part.userState.positionMs
        await app.playBook(detail.summary, parts: parts, start: at, atMs: start)
    }

    /// Marks every part heard (`finished`) or not, then reads the book again.
    public func markFinished(_ finished: Bool) async {
        guard let api = await app.session.api else { return }
        do {
            try await api.setWatched(itemId, finished)
            await load()
        } catch is CancellationError {
        } catch {
            app.shell.show(asSentence(describe(error)))
        }
    }

    // MARK: Downloads

    /// The book's Download button; `nil` where there is none (Apple TV, no
    /// parts, or offline and not downloaded).
    public var downloadButton: DownloadButton? {
        guard app.downloads.available, let parts, !parts.isEmpty else { return nil }
        let ids = Set(parts.map(\.id))
        let mine = app.downloads.entries.filter { ids.contains($0.itemId) }
        guard !mine.isEmpty else { return app.offline ? nil : .download }
        if let failed = mine.first(where: { $0.state == .failed }) { return .failed(DownloadWords.status(failed)) }
        if mine.allSatisfy({ $0.state == .done }) {
            // A part the server added since: Download fetches only what's missing.
            return mine.count == parts.count || app.offline ? .downloaded : .download
        }
        let size = mine.reduce(Int64(0)) { $0 + $1.sizeBytes }
        let down = mine.reduce(Int64(0)) { $0 + ($1.state == .done ? $1.sizeBytes : $1.downloadedBytes) }
        let fraction = size > 0 ? min(max(Double(down) / Double(size), 0), 1) : 0
        let doing = mine.first { $0.state == .downloading } ?? mine.first { $0.state != .done } ?? mine[0]
        return .progress(DownloadWords.status(doing), fraction)
    }

    /// Downloads every part, in order; the toast says where they go.
    public func download() async {
        guard let parts else { return }
        do {
            try await app.downloads.download(parts.map(\.id))
            app.shell.show(DownloadWords.started)
        } catch is CancellationError {
        } catch {
            app.shell.show(asSentence(describe(error)))
        }
    }

    /// Deletes every part's download.
    public func removeDownload() {
        for part in parts ?? [] { app.downloads.remove(part.id) }
    }

    public func retryDownload() {
        let ids = Set((parts ?? []).map(\.id))
        for entry in app.downloads.entries where ids.contains(entry.itemId) && entry.state == .failed {
            app.downloads.retry(entry.itemId)
        }
    }

    private func rebuild() {
        guard let detail else { return }
        page = BookPage(detail, parts: parts, chapters: chapters, onDeck: onDeck)
    }
}
