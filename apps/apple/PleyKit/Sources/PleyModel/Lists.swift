import Foundation

/// How a collection orders its items (docs/API.md, `Collection.sort`).
public struct CollectionSort: WireValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let release = CollectionSort(rawValue: "release")
    public static let title = CollectionSort(rawValue: "title")
    public static let custom = CollectionSort(rawValue: "custom")
}

/// A collection (docs/API.md, `Collection`): a TMDB one (`automatic`), a
/// hand-made one, or a smart one filled by `smartFilter`.
public struct CollectionSummary: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var libraryId: Int
    public var title: String
    public var summary: String?
    /// Mirrors a TMDB collection.
    public var automatic: Bool
    public var sort: CollectionSort
    /// A smart collection's library filter, in the compatibility API's syntax.
    public var smartFilter: String?
    /// Its category: the server sends Other for one without; `nil` only from a server older than categories.
    public var category: CollectionCategory?
    /// The items this profile can see.
    public var itemCount: Int
    public var posterUrl: String?
    public var backdropUrl: String?

    public init(id: Int, libraryId: Int, title: String, summary: String? = nil, automatic: Bool = false,
                sort: CollectionSort = .release, smartFilter: String? = nil, category: CollectionCategory? = nil,
                itemCount: Int = 0, posterUrl: String? = nil, backdropUrl: String? = nil) {
        self.id = id
        self.libraryId = libraryId
        self.title = title
        self.summary = summary
        self.automatic = automatic
        self.sort = sort
        self.smartFilter = smartFilter
        self.category = category
        self.itemCount = itemCount
        self.posterUrl = posterUrl
        self.backdropUrl = backdropUrl
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        libraryId = try c.value(.libraryId, or: 0)
        title = try c.value(.title, or: "")
        summary = try c.decodeIfPresent(String.self, forKey: .summary)
        automatic = try c.value(.automatic, or: false)
        sort = try c.value(.sort, or: CollectionSort(rawValue: ""))
        smartFilter = try c.decodeIfPresent(String.self, forKey: .smartFilter)
        category = try c.decodeIfPresent(CollectionCategory.self, forKey: .category)
        itemCount = try c.value(.itemCount, or: 0)
        posterUrl = try c.decodeIfPresent(String.self, forKey: .posterUrl)
        backdropUrl = try c.decodeIfPresent(String.self, forKey: .backdropUrl)
    }

    /// Filled by a filter: the Smart badge.
    public var smart: Bool { !(smartFilter ?? "").isEmpty }
}

/// A category collections are grouped under (docs/API.md, `Category`):
/// Pley's own (Highlights, Box sets) or an administrator's. Categories
/// are made and ordered on the web.
public struct CollectionCategory: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    /// Pley's own (`highlights`, `other`, `box_sets`); `nil` for an administrator's.
    public var key: String?
    /// In the profile's language for Pley's own.
    public var title: String

    public init(id: Int, key: String? = nil, title: String) {
        self.id = id
        self.key = key
        self.title = title
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        key = try c.decodeIfPresent(String.self, forKey: .key)
        title = try c.value(.title, or: "")
    }
}

/// `{ categories }`: `GET /api/collection-categories`, in their order.
public struct CollectionCategoryList: Codable, Hashable, Sendable {
    public var categories: [CollectionCategory]

    public init(categories: [CollectionCategory]) { self.categories = categories }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        categories = try c.value(.categories, or: [])
    }
}

/// A Home row of several libraries' collections of one title, opened
/// together (`GET /api/collections/merged`): every title, in the row's order.
public struct MergedCollection: Codable, Hashable, Sendable {
    /// One of its collections and the library it is in.
    public struct Part: Codable, Hashable, Sendable, Identifiable {
        public var id: Int
        public var libraryId: Int

        public init(id: Int, libraryId: Int) {
            self.id = id
            self.libraryId = libraryId
        }
    }

    public var title: String
    public var collections: [Part]
    public var items: [ItemSummary]

    public init(title: String, collections: [Part], items: [ItemSummary]) {
        self.title = title
        self.collections = collections
        self.items = items
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        title = try c.value(.title, or: "")
        collections = try c.value(.collections, or: [])
        items = try c.value(.items, or: [])
    }
}

/// `{ collections }`: `GET /api/libraries/{id}/collections`, by title.
public struct CollectionList: Codable, Hashable, Sendable {
    public var collections: [CollectionSummary]

    public init(collections: [CollectionSummary]) { self.collections = collections }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        collections = try c.value(.collections, or: [])
    }
}

/// A collection with its items, in its order (`GET /api/collections/{id}`).
public struct CollectionDetail: Codable, Hashable, Sendable, Identifiable {
    public var collection: CollectionSummary
    public var items: [ItemSummary]
    public var id: Int { collection.id }

    public init(collection: CollectionSummary, items: [ItemSummary]) {
        self.collection = collection
        self.items = items
    }

    public init(from decoder: any Decoder) throws {
        collection = try CollectionSummary(from: decoder)
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.value(.items, or: [])
    }

    public func encode(to encoder: any Encoder) throws {
        try collection.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(items, forKey: .items)
    }

    private enum CodingKeys: String, CodingKey { case items }
}

/// What a playlist plays: movies and episodes, or tracks.
public struct PlaylistKind: WireValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let video = PlaylistKind(rawValue: "video")
    public static let audio = PlaylistKind(rawValue: "audio")
}

/// One of the profile's playlists (docs/API.md, `Playlist`).
public struct Playlist: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var title: String
    public var kind: PlaylistKind
    /// Visible entries.
    public var itemCount: Int
    public var durationMs: Int
    /// The pictures of its first entries (at most 4), for a mosaic.
    public var artwork: [String]
    /// A smart playlist's filter of `libraryId`.
    public var smartFilter: String?
    public var libraryId: Int?

    public init(id: Int, title: String, kind: PlaylistKind = .video, itemCount: Int = 0, durationMs: Int = 0,
                artwork: [String] = [], smartFilter: String? = nil, libraryId: Int? = nil) {
        self.id = id
        self.title = title
        self.kind = kind
        self.itemCount = itemCount
        self.durationMs = durationMs
        self.artwork = artwork
        self.smartFilter = smartFilter
        self.libraryId = libraryId
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        title = try c.value(.title, or: "")
        kind = try c.value(.kind, or: .video)
        itemCount = try c.value(.itemCount, or: 0)
        durationMs = try c.value(.durationMs, or: 0)
        artwork = try c.value(.artwork, or: [])
        smartFilter = try c.decodeIfPresent(String.self, forKey: .smartFilter)
        libraryId = try c.decodeIfPresent(Int.self, forKey: .libraryId)
    }

    /// Filled by its filter: read-only.
    public var smart: Bool { !(smartFilter ?? "").isEmpty }
}

/// `{ playlists }`: `GET /api/playlists`, by title.
public struct PlaylistList: Codable, Hashable, Sendable {
    public var playlists: [Playlist]

    public init(playlists: [Playlist]) { self.playlists = playlists }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        playlists = try c.value(.playlists, or: [])
    }
}

/// An entry of a playlist: an item may be in it more than once, each its own entry.
public struct PlaylistEntry: Codable, Hashable, Sendable, Identifiable {
    public var entryId: Int
    public var item: ItemSummary
    public var id: Int { entryId }

    public init(entryId: Int, item: ItemSummary) {
        self.entryId = entryId
        self.item = item
    }
}

/// A playlist with its entries, in its order (`GET /api/playlists/{id}`).
public struct PlaylistDetail: Codable, Hashable, Sendable, Identifiable {
    public var playlist: Playlist
    public var entries: [PlaylistEntry]
    public var id: Int { playlist.id }

    public init(playlist: Playlist, entries: [PlaylistEntry]) {
        self.playlist = playlist
        self.entries = entries
    }

    public init(from decoder: any Decoder) throws {
        playlist = try Playlist(from: decoder)
        let c = try decoder.container(keyedBy: CodingKeys.self)
        entries = try c.value(.entries, or: [])
    }

    public func encode(to encoder: any Encoder) throws {
        try playlist.encode(to: encoder)
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(entries, forKey: .entries)
    }

    private enum CodingKeys: String, CodingKey { case entries }
}

/// `{ added }`: how many entries `POST /api/playlists/{id}/items` added.
public struct PlaylistAdded: Codable, Hashable, Sendable {
    public var added: Int

    public init(added: Int) { self.added = added }
}

extension Words {
    /// "12 items · 3h 12m", "1 item"; the length left out without one.
    public static func playlistMeta(count: Int, durationMs: Int) -> String {
        [localized("\(count) items"), duration(ms: durationMs)].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// A title in full, as Add to playlist names it: "The Office — S2 · E3 —
    /// Office Olympics", "The Office — Season 2", "One More Time — Daft
    /// Punk", "Heat (1995)".
    public static func fullTitle(_ item: ItemSummary) -> String {
        switch item.kind {
        case .episode:
            return [item.grandparentTitle ?? "", episodeLabel(season: item.parentIndex, episode: item.index), item.title]
                .filter { !$0.isEmpty }.joined(separator: " — ")
        case .season:
            return [item.parentTitle ?? "", seasonTitle(item.title, index: item.index)]
                .filter { !$0.isEmpty }.joined(separator: " — ")
        case .track:
            return [item.title, item.grandparentTitle ?? ""].filter { !$0.isEmpty }.joined(separator: " — ")
        case .part:
            return [item.parentTitle ?? "", item.title].filter { !$0.isEmpty }.joined(separator: " — ")
        default:
            return item.year.map { "\(item.title) (\($0))" } ?? item.title
        }
    }
}

/// What making a mix offers (`GET /api/mixes`, docs/API.md "Mixes"). A
/// server without mixes answers `404`.
public struct MixInfo: Codable, Hashable, Sendable {
    /// Whether an AI service chooses the tracks, reading what the mix is for.
    public var ai: Bool
    /// How many artists a mix starts from at most.
    public var maxArtists: Int
    /// How many tracks a mix holds at most.
    public var maxLength: Int

    public init(ai: Bool = false, maxArtists: Int = 5, maxLength: Int = 100) {
        self.ai = ai
        self.maxArtists = maxArtists
        self.maxLength = maxLength
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ai = try c.value(.ai, or: false)
        maxArtists = max(try c.value(.maxArtists, or: 5), 1)
        maxLength = max(try c.value(.maxLength, or: 100), 1)
    }
}

/// A mix made and kept as one of the profile's playlists (`POST /api/mixes`).
public struct MadeMix: Codable, Hashable, Sendable {
    public var playlistId: Int
    /// "Nils Frahm Mix", in the profile's language.
    public var title: String
    public var itemCount: Int
    /// Whether the AI service chose its tracks.
    public var byAi: Bool

    public init(playlistId: Int, title: String, itemCount: Int, byAi: Bool = false) {
        self.playlistId = playlistId
        self.title = title
        self.itemCount = itemCount
        self.byAi = byAi
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        playlistId = try c.decode(Int.self, forKey: .playlistId)
        title = try c.value(.title, or: "")
        itemCount = try c.value(.itemCount, or: 0)
        byAi = try c.value(.byAi, or: false)
    }
}
