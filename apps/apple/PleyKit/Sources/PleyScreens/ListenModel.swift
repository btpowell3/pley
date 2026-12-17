import Combine
import Foundation
import PleyData
import PleyModel
import PleyNetwork

/// The iPhone's Listen tab (and the iPad's in a narrow window), which
/// takes the place of Playlists: Music, the profile's listening. Recently
/// Played is the albums of its latest tracks in History (`GET /api/history`),
/// newest first; Playlists are all of its playlists, music and video alike
/// (a video one marked so), with New playlist; Artists are the first music
/// library's, the most recently played first; then each music library's
/// own page. A part with nothing in it is left out. Make a Mix sits beside
/// New playlist while the server makes mixes (`GET /api/mixes`) and there is
/// a music library to make one from.
///
/// While the profile has an audiobook library, a Music | Audiobooks switch
/// tops it. Audiobooks: Continue Listening (the books part way through,
/// from Home's row), then each audiobook library's Recently Added, as its
/// rows give them, then the audiobook libraries.
@MainActor
public final class ListenModel: ObservableObject {
    public enum State: Equatable {
        case loading, loaded
        case failed(String)
    }

    /// How many recent albums and artists show.
    public static let rowLimit = 12
    /// How many plays are read for Recently Played.
    public static let historyLimit = 60

    /// Listen's two sides.
    public enum Side: String, CaseIterable, Hashable, Sendable {
        case music, audiobooks

        public var title: String {
            switch self {
            case .music: localized("Music")
            case .audiobooks: localized("Audiobooks")
            }
        }
    }

    @Published public private(set) var state: State = .loading
    /// The side showing; Music until the profile picks Audiobooks.
    @Published public var side: Side = .music
    /// The books part way through, newest first (`continue_listening`), with the time each has left.
    @Published public private(set) var continueListening: [BookCard] = []
    /// The books downloaded to this device, newest first.
    @Published public private(set) var downloadedBooks: [DownloadRow] = []
    /// What the Audiobooks side's search field holds.
    @Published public var bookQuery = ""
    /// The books found for `bookQuery`; `nil` while nothing is asked.
    @Published public private(set) var bookResults: [Tile]?
    /// Why the search for `bookQuery` failed, in place of its results; `nil` when it didn't.
    @Published public private(set) var bookSearchFailure: String?
    /// Each audiobook library's rows (Recently Added), in the profile's order.
    @Published public private(set) var bookRows: [Hub] = []
    /// The profile's audiobook libraries, in its order.
    @Published public private(set) var bookLibraries: [Library] = []
    /// Recently Played, as album tiles.
    @Published public private(set) var recent: [Tile] = []
    @Published public private(set) var artists: [Tile] = []
    /// The profile's music libraries, in its order.
    @Published public private(set) var libraries: [Library] = []
    /// What making a mix offers; `nil` when the server makes none or there is no music.
    @Published public private(set) var mixes: MixInfo?
    public let playlists: PlaylistsModel

    public static var failedTitle: String { localized("Couldn't load your music") }
    public static var emptyTitle: String { localized("No music yet") }
    public static var noBooksTitle: String { localized("No audiobooks yet") }
    public static var continueListeningTitle: String { localized("Continue Listening") }
    public static var downloadedTitle: String { localized("Downloads") }
    public static var searchPrompt: String { localized("Search audiobooks") }
    public static func noBooksFound(_ query: String) -> String { localized("No audiobooks found for “\(query)”") }

    /// Whether the switch shows: the profile has an audiobook library.
    public var hasBooks: Bool { !bookLibraries.isEmpty }

    /// Whether the Audiobooks side has anything to show.
    public var booksEmpty: Bool {
        continueListening.isEmpty && bookRows.isEmpty && bookLibraries.isEmpty && downloadedBooks.isEmpty
    }

    private unowned let app: AppModel
    private var listener: AnyCancellable?
    private var downloadsListener: AnyCancellable?

    public init(app: AppModel) {
        self.app = app
        playlists = PlaylistsModel(app: app)
        listener = app.$change.dropFirst().compactMap { $0 }.sink { [weak self] change in
            guard let self, change.home || change.everything else { return }
            Task { await self.load() }
        }
        downloadsListener = app.downloads.changed.sink { [weak self] in
            // Told before the lists change: read once they have.
            Task { @MainActor in self?.readDownloads() }
        }
        readDownloads()
    }

    /// The audiobooks among the profile's downloads.
    private func readDownloads() {
        let books = DownloadRow.rows(app.downloads.entries).filter { $0.entry.kind == .audiobook }
        if books != downloadedBooks { downloadedBooks = books }
    }

    /// Searches the audiobooks for `bookQuery` (titles, as the server's search finds them).
    public func searchBooks() async {
        let query = bookQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else {
            bookResults = nil
            bookSearchFailure = nil
            return
        }
        guard let api = await app.session.api else { return }
        do {
            let found = try await api.search(query)
            guard query == bookQuery.trimmingCharacters(in: .whitespacesAndNewlines) else { return }
            bookSearchFailure = nil
            bookResults = found.items.filter { $0.kind == .audiobook }.map { Tile($0, shape: .square) }
        } catch {
            // A newer query's search takes over; a failure of this one shows in place of the last results.
            guard !Task.isCancelled, !(error is CancellationError),
                  query == bookQuery.trimmingCharacters(in: .whitespacesAndNewlines) else { return }
            bookResults = []
            bookSearchFailure = describe(error)
        }
    }

    /// Whether there is anything to show.
    public var isEmpty: Bool {
        recent.isEmpty && artists.isEmpty && libraries.isEmpty && playlists.cards.isEmpty
    }

    /// Reads the history, the first music library's artists and the playlists.
    public func load() async {
        guard let api = await app.session.api else { return }
        // On iPhone the shell learns the libraries from Home: opened before
        // Home has shown, this tab reads them itself.
        var all = app.shell.libraries
        if all.isEmpty, let read = try? await app.cached(SnapshotKeys.libraries, { try await $0.libraries() }) {
            all = read
        }
        libraries = all.filter { $0.kind == .music }
        bookLibraries = all.filter { $0.kind == .audiobooks }
        if bookLibraries.isEmpty { side = .music }
        async let books: Void = loadBooks()
        async let lists: Void = playlists.load()
        async let history = try? api.history(offset: 0, limit: Self.historyLimit)
        let musical = !libraries.isEmpty && !app.offline
        async let info: MixInfo? = musical ? (try? await api.mixInfo()) : nil
        var found: [ItemSummary] = []
        if let first = libraries.first {
            let query = LibraryQuery(sort: LibrarySort.lastPlayed.rawValue, order: "desc")
            found = (try? await api.libraryItems(first.id, query, offset: 0, limit: Self.rowLimit))??.page.items ?? []
        }
        let plays = await history
        _ = await lists
        _ = await books
        mixes = await info
        recent = Self.recentAlbums(plays?.entries ?? []).map { Tile($0, shape: .square) }
        artists = found.filter { $0.kind == .artist }.map { Tile($0, shape: .square) }
        if plays == nil && libraries.isEmpty && playlists.cards.isEmpty, case .failed(let why) = playlists.state {
            state = .failed(why)
        } else {
            state = .loaded
        }
    }

    /// Reads the audiobook libraries' rows: each one's Continue Listening,
    /// gathered newest first, and its other rows (Recently Added).
    private func loadBooks() async {
        let app = app
        async let home = homeHubs()
        let rows = await withTaskGroup(of: (Int, [Hub]).self) { group in
            for library in bookLibraries {
                let id = library.id
                group.addTask {
                    (id, (try? await app.cached(SnapshotKeys.libraryHubs(id)) { try await $0.libraryHubs(id) }) ?? [])
                }
            }
            var found: [Int: [Hub]] = [:]
            for await (id, hubs) in group { found[id] = hubs }
            return found
        }
        let all = bookLibraries.flatMap { rows[$0.id] ?? [] }
        let across = (await home)?.filter { $0.key == "continue_listening" } ?? []
        let books = Array(Self.continueListening(across + all).prefix(Self.rowLimit))
        continueListening = books.map { BookCard($0, parts: nil) }
        bookRows = all.filter { !$0.key.hasPrefix("continue") && !$0.items.isEmpty }
        // Each book's parts, for the time it has left.
        let parts = await withTaskGroup(of: (Int, [ItemSummary]?).self) { group in
            for book in books {
                let id = book.id
                group.addTask {
                    (id, try? await app.cached(SnapshotKeys.children(id)) { try await $0.children(id) })
                }
            }
            var found: [Int: [ItemSummary]] = [:]
            for await (id, list) in group { found[id] = list }
            return found
        }
        continueListening = books.map { BookCard($0, parts: parts[$0.id]) }
    }

    /// Home's rows, for its Continue Listening: each library orders its
    /// own, and only Home's has several libraries' books in one order.
    private func homeHubs() async -> [Hub]? {
        guard bookLibraries.count > 1 else { return nil }
        return try? await app.cached(SnapshotKeys.home) { try await HomeRepository(api: $0).load() }
    }

    /// The books part way through in `hubs`, the one heard last first,
    /// each once: Home's `continue_listening`, which the server orders
    /// across every library, else each library's own in turn. The server
    /// stamps a book's parts, not the book, so only its order says which
    /// was heard last.
    public static func continueListening(_ hubs: [Hub]) -> [ItemSummary] {
        var seen = Set<Int>()
        let home = hubs.filter { $0.key == "continue_listening" }
        let rows = home.isEmpty ? hubs.filter { $0.key.hasPrefix("continue_listening:") } : home
        return rows.flatMap(\.items).filter { $0.kind == .audiobook && seen.insert($0.id).inserted }
    }

    /// The albums of the tracks in `entries`, newest play first, each once,
    /// `rowLimit` at most: an album as its tile shows it, its artist under it.
    public static func recentAlbums(_ entries: [HistoryEntry]) -> [ItemSummary] {
        var seen = Set<Int>()
        var out: [ItemSummary] = []
        for entry in entries.sorted(by: { $0.viewedAt > $1.viewedAt }) {
            let track = entry.item
            guard track.kind == .track, let album = track.parentId, seen.insert(album).inserted else { continue }
            var item = ItemSummary(id: album, libraryId: track.libraryId, kind: .album,
                                   title: track.parentTitle ?? track.title)
            item.posterUrl = "/api/items/\(album)/images/poster"
            item.parentId = track.grandparentId
            item.parentTitle = track.grandparentTitle
            out.append(item)
            if out.count == rowLimit { break }
        }
        return out
    }
}
