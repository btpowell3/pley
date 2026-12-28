import Foundation

/// What a library holds (docs/API.md, `LibraryKind`).
public struct LibraryKind: WireValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let movies = LibraryKind(rawValue: "movies")
    public static let shows = LibraryKind(rawValue: "shows")
    public static let music = LibraryKind(rawValue: "music")
    /// Only given to a request that says it shows them (`X-Pley-Features: audiobooks`).
    public static let audiobooks = LibraryKind(rawValue: "audiobooks")
    /// Movies and shows together. Never a library's `kind`, which stays the
    /// one it was made as: `Library.category` tells.
    public static let mixed = LibraryKind(rawValue: "mixed")
}

/// What a folder of a mixed library holds (docs/API.md, `folder_kinds`).
public struct FolderKind: WireValue {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    /// The server tells its movies from its shows.
    public static let automatic = FolderKind(rawValue: "auto")
    public static let movies = FolderKind(rawValue: "movies")
    public static let shows = FolderKind(rawValue: "shows")
}

/// A library (docs/API.md, `Library`), as `GET /api/libraries` lists them
/// in the profile's order.
public struct Library: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var name: String
    public var kind: LibraryKind
    /// Top-level items (movies, shows, artists) this profile can see.
    public var itemCount: Int
    /// Unix seconds; `nil` before its first scan.
    public var scannedAt: Int?
    /// A scan is queued or running.
    public var scanning: Bool
    /// Its folders on the server: empty but for a sign-in that manages
    /// the server (docs/API.md, "What apps see").
    public var paths: [String]
    /// Pley makes its collections from TMDB (a film or mixed library's).
    public var tmdbCollections: Bool
    /// It holds movies and shows together; `nil` from a server older than mixed libraries.
    public var mixed: Bool?
    /// What each of a mixed library's `paths` holds, in their order.
    public var folderKinds: [FolderKind]

    /// What it holds, for its symbol and words: `mixed`, else its `kind`.
    public var category: LibraryKind { mixed == true ? .mixed : kind }

    public init(id: Int, name: String, kind: LibraryKind, itemCount: Int = 0, scannedAt: Int? = nil,
                scanning: Bool = false, paths: [String] = [], tmdbCollections: Bool = true, mixed: Bool? = nil,
                folderKinds: [FolderKind] = []) {
        self.id = id
        self.name = name
        self.kind = kind
        self.itemCount = itemCount
        self.scannedAt = scannedAt
        self.scanning = scanning
        self.paths = paths
        self.tmdbCollections = tmdbCollections
        self.mixed = mixed
        self.folderKinds = folderKinds
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        name = try c.value(.name, or: "")
        kind = try c.value(.kind, or: LibraryKind(rawValue: ""))
        itemCount = try c.value(.itemCount, or: 0)
        scannedAt = try c.decodeIfPresent(Int.self, forKey: .scannedAt)
        scanning = try c.value(.scanning, or: false)
        paths = try c.value(.paths, or: [])
        tmdbCollections = try c.value(.tmdbCollections, or: true)
        mixed = try c.decodeIfPresent(Bool.self, forKey: .mixed)
        folderKinds = try c.value(.folderKinds, or: [])
    }

    /// Without its folders: the libraries' list is saved on the device for
    /// every screen to browse, and nothing of managing the server is kept.
    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(kind, forKey: .kind)
        try c.encode(itemCount, forKey: .itemCount)
        try c.encodeIfPresent(scannedAt, forKey: .scannedAt)
        try c.encode(scanning, forKey: .scanning)
        try c.encode(tmdbCollections, forKey: .tmdbCollections)
        try c.encodeIfPresent(mixed, forKey: .mixed)
    }

    private enum CodingKeys: String, CodingKey {
        case id, name, kind, itemCount, scannedAt, scanning, paths, tmdbCollections, mixed, folderKinds
    }
}

/// `{ total, items }`: a page of `GET /api/libraries/{id}/items`.
public struct LibraryItems: Codable, Hashable, Sendable {
    /// Every item the listing has, not just this page's.
    public var total: Int
    public var items: [ItemSummary]

    public init(total: Int, items: [ItemSummary]) {
        self.total = total
        self.items = items
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.value(.items, or: [])
        total = try c.value(.total, or: items.count)
    }
}

/// `{ genres, years, resolutions, dynamic_ranges }`: what a library's items
/// can be filtered by (`GET /api/libraries/{id}/filters`). Music has no
/// resolutions or dynamic ranges.
public struct LibraryFilters: Codable, Hashable, Sendable {
    public var genres: [String]
    /// Newest first.
    public var years: [Int]
    /// Best first: only those the titles have, and only when there are two or more.
    public var resolutions: [String]
    /// Broadest first: each that keeps some of the titles but not all.
    public var dynamicRanges: [String]

    public init(genres: [String] = [], years: [Int] = [], resolutions: [String] = [], dynamicRanges: [String] = []) {
        self.genres = genres
        self.years = years
        self.resolutions = resolutions
        self.dynamicRanges = dynamicRanges
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        genres = try c.value(.genres, or: [])
        years = try c.value(.years, or: [])
        resolutions = try c.value(.resolutions, or: [])
        dynamicRanges = try c.value(.dynamicRanges, or: [])
    }

    /// The resolutions to choose from that this app knows, in the server's order.
    public var resolutionChoices: [ResolutionFilter] { resolutions.compactMap(ResolutionFilter.init(rawValue:)) }

    /// The dynamic ranges to choose from that this app knows, in the server's order.
    public var dynamicRangeChoices: [DynamicRangeFilter] {
        dynamicRanges.compactMap(DynamicRangeFilter.init(rawValue:))
    }
}

/// The `resolution` of `GET /api/libraries/{id}/items`: a title's best
/// file's (a show's best episode's), Android's `ResolutionFilter`.
public enum ResolutionFilter: String, CaseIterable, Hashable, Sendable {
    case uhd = "4k"
    /// Up to 1440p.
    case fullHD = "1080"
    case hd = "720"
    case sd

    /// How every app names it: "4K", "1080p", "720p", "SD".
    public var label: String {
        switch self {
        case .uhd: "4K"
        case .fullHD: "1080p"
        case .hd: "720p"
        case .sd: "SD"
        }
    }
}

/// The `dynamic_range` of `GET /api/libraries/{id}/items`: a title's best
/// file's (a show's best episode's), Android's `DynamicRangeFilter`.
/// `hdr` is any but SDR; HDR10 and HDR10+ read as plain "HDR" and "HDR+",
/// as on the posters.
public enum DynamicRangeFilter: String, CaseIterable, Hashable, Sendable {
    case hdr
    case dolbyVision = "dolby_vision"
    case hdr10plus
    case hdr10
    case hlg
    case sdr

    /// How every app names it; Any HDR in the language shown.
    public var label: String {
        switch self {
        case .hdr: localized("Any HDR")
        case .dolbyVision: "Dolby Vision"
        case .hdr10plus: "HDR+"
        case .hdr10: "HDR"
        case .hlg: "HLG"
        case .sdr: "SDR"
        }
    }
}

/// `{ ids }`: a library order (`PUT /api/me/libraries/order`).
public struct LibraryOrder: Codable, Hashable, Sendable {
    public var ids: [Int]

    public init(ids: [Int]) { self.ids = ids }
}

/// `{ items }`: a list of items (My List, an item's children, related titles).
public struct ItemList: Codable, Hashable, Sendable {
    public var items: [ItemSummary]

    public init(items: [ItemSummary]) { self.items = items }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        items = try c.value(.items, or: [])
    }
}
