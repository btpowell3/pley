import Foundation
import PleyData
import PleyModel
import PleyNetwork

/// Make a Mix (docs/APPLE.md, Music), as on the web: up to five of a
/// music library's artists, picked from every one of them with a search
/// to narrow the list, how many songs, and, when an AI service makes the
/// server's mixes, what the mix is for. The server makes it from them and
/// the artists most like them and keeps it as one of the profile's
/// playlists (`POST /api/mixes`), which then opens.
@MainActor
public final class MixModel: ObservableObject {
    /// The lengths offered, as on the web.
    public static let lengths = [25, 50, 100]
    /// What the mix is for, in at most this many characters (the server's
    /// limit, which counts Unicode scalars: see `limited`).
    public static let maxPrompt = 200
    /// Artists read at a time, and at most.
    static let pageSize = 500
    static let maxArtists = 5_000

    /// The library whose artists are listed: one of `libraries`.
    @Published public private(set) var libraryId: Int
    /// Every artist of the library, by title; `nil` while they load.
    @Published public private(set) var artists: [ItemSummary]?
    /// The artists picked, in the order they were.
    @Published public private(set) var chosen: [Int] = []
    @Published public var search = ""
    @Published public var length = 50
    /// What the mix is for: sent only when an AI service makes the mix.
    @Published public var prompt = ""
    @Published public private(set) var busy = false
    /// Why the artists couldn't be read, or the mix made.
    @Published public private(set) var failure: String?

    public let app: AppModel
    public let info: MixInfo
    /// The profile's music libraries, to pick from when there are several.
    public let libraries: [Library]
    private var names: [Int: String] = [:]

    public init(app: AppModel, info: MixInfo, libraryId: Int, libraries: [Library] = []) {
        self.app = app
        self.info = info
        self.libraryId = libraryId
        self.libraries = libraries
        if !lengths.contains(length) { length = lengths.last ?? length }
    }

    /// The lengths offered, up to the most the server makes (it refuses more).
    public var lengths: [Int] { Self.lengths(upTo: info.maxLength) }

    static func lengths(upTo most: Int) -> [Int] {
        let offered = Self.lengths.filter { $0 <= most }
        return offered.isEmpty ? [most] : offered
    }

    /// `words` cut to `maxPrompt` as the server counts: by Unicode scalars,
    /// where an emoji can be several of them. Whole characters are kept.
    public static func limited(_ words: String) -> String {
        var out = ""
        var count = 0
        for character in words {
            count += character.unicodeScalars.count
            guard count <= maxPrompt else { break }
            out.append(character)
        }
        return out
    }

    /// How many artists a mix starts from at most.
    public var most: Int { info.maxArtists }

    /// What the sheet says it does: an AI service's mixes are its own.
    public var explanation: String {
        info.ai
            ? localized("Pick up to five artists. An AI service picks and orders songs by them and the artists most like them, from your library alone, and the mix goes in your playlists.")
            : localized("Pick up to five artists. Pley mixes their songs with those of the artists most like them, and keeps the mix in your playlists.")
    }

    /// The artists the search finds (all of them without one), accents and case aside.
    public var shown: [ItemSummary] {
        let words = search.trimmingCharacters(in: .whitespaces)
        guard let artists else { return [] }
        guard !words.isEmpty else { return artists }
        return artists.filter { $0.title.range(of: words, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
    }

    /// An artist's name, for the chips of those picked.
    public func name(_ id: Int) -> String { names[id] ?? "" }

    public func isChosen(_ id: Int) -> Bool { chosen.contains(id) }

    /// Whether `id` can't be picked: `most` are picked already.
    public func isFull(_ id: Int) -> Bool { !isChosen(id) && chosen.count >= most }

    /// Picks `id`, or puts it back.
    public func toggle(_ id: Int) {
        if let at = chosen.firstIndex(of: id) {
            chosen.remove(at: at)
        } else if chosen.count < most {
            chosen.append(id)
        }
    }

    public var canMake: Bool { !chosen.isEmpty && !busy }

    /// Lists another of the music libraries' artists; those picked are put back.
    public func select(library id: Int) async {
        guard id != libraryId, libraries.contains(where: { $0.id == id }) else { return }
        libraryId = id
        chosen = []
        await load()
    }

    /// Reads every artist of the library, by title.
    public func load() async {
        let id = libraryId
        artists = nil
        failure = nil
        do {
            guard let api = await app.session.api else { throw PleyError.signedOut }
            let query = LibraryQuery(sort: LibrarySort.title.rawValue, order: SortOrder.ascending.rawValue)
            var found: [ItemSummary] = []
            while found.count < Self.maxArtists {
                guard let page = try await api.libraryItems(id, query, offset: found.count, limit: Self.pageSize)?.page
                else { break }
                found += page.items
                if page.items.isEmpty || found.count >= page.total { break }
            }
            guard id == libraryId else { return }
            let list = found.filter { $0.kind == .artist }
            for artist in list { names[artist.id] = artist.title }
            artists = list
        } catch is CancellationError {
        } catch {
            guard id == libraryId else { return }
            artists = []
            failure = describe(error)
        }
    }

    /// Makes the mix; the playlist's id, or `nil` when it couldn't be made
    /// (`failure` says why). A note says what was made: "Nils Frahm Mix: 50 songs".
    public func make() async -> Int? {
        guard canMake else { return nil }
        busy = true
        failure = nil
        defer { busy = false }
        let words = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            guard let api = await app.session.api else { throw PleyError.signedOut }
            let mix = try await api.makeMix(artistIds: chosen, length: length,
                                            prompt: info.ai && !words.isEmpty ? Self.limited(words) : nil)
            app.note(ServerChange(playlists: true))
            app.shell.show(Self.made(mix))
            return mix.playlistId
        } catch is CancellationError {
            return nil
        } catch {
            failure = localized("Couldn't make the mix: \(describe(error))")
            return nil
        }
    }

    /// "Nils Frahm Mix: 50 songs".
    public static func made(_ mix: MadeMix) -> String {
        localized("\(mix.title): \(mix.itemCount) songs")
    }

    /// "50 songs", a length offered.
    public static func songs(_ count: Int) -> String {
        localized("\(count) songs")
    }
}
