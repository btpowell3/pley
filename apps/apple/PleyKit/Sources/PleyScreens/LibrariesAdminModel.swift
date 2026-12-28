import Foundation
import PleyModel
import PleyNetwork

/// What the pages of managing the libraries share: when a scan runs, and
/// their words.
public enum LibraryAdmin {
    /// How often a scan under way is read again, as the web does.
    public static let scanPollMs = 4_000

    /// The libraries with a scan queued or running: as the list has them, or as the scans say.
    public static func scanning(_ libraries: [Library], _ scans: [ScanStatus]) -> Set<Int> {
        Set(libraries.filter(\.scanning).map(\.id)).union(scans.filter { $0.phase != "done" }.map(\.libraryId))
    }

    /// The scan of `libraryId` among `scans`, if the server has one.
    public static func scan(of libraryId: Int, in scans: [ScanStatus]) -> ScanStatus? {
        scans.first { $0.libraryId == libraryId }
    }

    public static var title: String { localized("Libraries") }
    public static var description: String { localized("Folders Pley watches for movies, shows and music.") }
    public static var sharedOrder: String { localized("Everyone sees them in this order, unless they sort their own.") }
    public static func scanned(_ when: String) -> String { localized("scanned \(when)") }
    public static var neverScanned: String { localized("never scanned") }
    public static var scanningNow: String { localized("Scanning") }
    public static func moveUp(_ name: String) -> String { localized("Move \(name) up") }
    public static func moveDown(_ name: String) -> String { localized("Move \(name) down") }
    public static var scan: String { localized("Scan") }
    public static func scanLibrary(_ name: String) -> String { localized("Scan \(name)") }
    public static var forceRescan: String { localized("Force full rescan") }
    public static func rescanStarted(_ name: String) -> String { localized("Full rescan of “\(name)” started") }
    public static func scanStarted(_ name: String) -> String { localized("Scanning “\(name)”") }
    public static var scanningAll: String { localized("Scanning all libraries") }
    public static var scanAll: String { localized("Scan all") }
    public static var add: String { localized("Add library") }
    public static var couldntLoad: String { localized("Couldn't load libraries") }
    public static var emptyTitle: String { localized("Add your first library") }
    public static var emptyDescription: String {
        localized("Choose a type and the folders that contain your media. Pley scans them and keeps them up to date.")
    }
    public static var deleteTitle: String { localized("Delete library?") }
    public static func deleteMessage(_ name: String) -> String {
        localized("\(name) and its watch history will be removed from Pley. Your media files are not touched.")
    }
    public static func deleted(_ name: String) -> String { localized("Deleted “\(name)”") }
    public static var deleteLibrary: String { localized("Delete library") }
    public static func editTitle(_ name: String) -> String { localized("Edit \(name)") }
    public static var saveChanges: String { localized("Save changes") }
    public static var atLeastOneFolder: String { localized("Add at least one folder.") }
    public static var updated: String { localized("Library updated") }
    public static func added(_ name: String) -> String { localized("“\(name)” added — scanning now") }
    public static var type: String { localized("Type") }
    public static var name: String { localized("Name") }
    public static var folders: String { localized("Folders") }
    public static var browse: String { localized("Browse…") }
    public static func removePath(_ path: String) -> String { localized("Remove \(path)") }
    public static var typePath: String { localized("…or type a folder path") }
    public static var folderPath: String { localized("Folder path") }
    public static var addPath: String { localized("Add") }
    public static func layout(_ layout: String) -> String { localized("Recommended layout: \(layout)") }
    public static var tmdbCollections: String { localized("Make collections from TMDB") }
    public static var tmdbCollectionsHint: String {
        localized("Groups films into collections from TMDB. Turn this off if you use an external tool to manage collections, such as Kometa.")
    }
    public static var tmdbCollectionsOffTitle: String { localized("Remove collections from TMDB?") }
    public static func tmdbCollectionsOffMessage(_ name: String) -> String {
        localized("The collections from TMDB in \(name) will be removed, including any changes you made to them.")
    }
    public static var tmdbCollectionsOffConfirm: String { localized("Remove") }

    public static var mixed: String { localized("Mixed") }
    public static var mixedHint: String { localized("Keeps movies and TV shows together in one library.") }
    public static var mixedWarning: String {
        localized("Mixed libraries may cause issues with detection and metadata matching.")
    }
    /// Under the switch while it is on and not saved: the server doesn't turn a mixed library back.
    public static var mixedForGood: String { localized("Once saved, this can't be undone.") }
    public static func folderType(_ path: String) -> String { localized("Type for \(path)") }

    /// What a folder of a mixed library can hold, in the web's order.
    public static let folderKinds: [FolderKind] = [.automatic, .movies, .shows]

    public static func folderKindName(_ kind: FolderKind) -> String {
        switch kind {
        case .movies: localized("Movies")
        case .shows: localized("TV Shows")
        default: localized("Automatic")
        }
    }

    /// A category's name, and the name a new library of it gets when none is typed.
    public static func kindName(_ category: LibraryKind) -> String {
        switch category {
        case .shows: localized("TV Shows")
        case .mixed: mixed
        case .music: localized("Music")
        case .audiobooks: localized("Audiobooks")
        default: localized("Movies")
        }
    }

    /// Under a library's folders: how files are best laid out in them, or
    /// what a mixed library makes of them.
    public static func foldersHint(_ category: LibraryKind) -> String {
        category == .mixed
            ? localized("Detect movies and TV shows in the same folder, or choose a type for each folder.")
            : layout(layoutExample(category))
    }

    /// How files are best laid out in a kind's folders.
    public static func layoutExample(_ kind: LibraryKind) -> String {
        switch kind {
        case .shows: "Show Name/Season 01/Show Name - S01E01.mkv"
        case .music: "Artist/Album/01 - Track.flac"
        case .audiobooks: "Author/Book Title/01 - Chapter.mp3"
        default: "Movie Name (Year)/Movie Name (Year).mkv"
        }
    }

    /// "412 movies", "38 shows", "12 titles", "120 artists", "56 books".
    public static func count(_ library: Library) -> String {
        let n = library.itemCount
        return switch library.category {
        case .shows: localized("\(n) shows")
        case .mixed: localized("\(n) titles")
        case .music: localized("\(n) artists")
        case .audiobooks: localized("\(n) books")
        default: localized("\(n) movies")
        }
    }

    /// "1,204 / 3,000": a scan's files done.
    public static func progress(_ done: Int, _ total: Int) -> String {
        "\(DashboardWords.number(done)) / \(DashboardWords.number(total))"
    }

    /// What a new library can be, in the web's order.
    public static let kinds: [LibraryKind] = [.movies, .shows, .mixed, .music, .audiobooks]
}

/// Settings → Libraries: the libraries in the order everyone sees them in,
/// with their scans; scanning one or all, and moving them. A scan under way
/// is read again every few seconds while the page shows (`watchScans`), as
/// the web polls.
@MainActor
public final class LibrariesAdminModel: AdminModel {
    @Published public internal(set) var libraries: AdminLoad<[Library]> = .loading
    @Published public internal(set) var scans: AdminLoad<[ScanStatus]> = .loading
    /// Moves made and not saved yet: only the last one's answer is shown.
    private var moving = 0

    public func open() async {
        await readLibraries()
        await readScans()
    }

    private func readLibraries() async {
        await load(\LibrariesAdminModel.libraries) { try await $0.managedLibraries() }
    }

    private func readScans() async {
        await load(\LibrariesAdminModel.scans) { try await $0.activity().scans }
    }

    /// Scans `library`; `force` probes every file again and refreshes the metadata.
    public func scan(_ library: Library, force: Bool) async {
        let said = force ? LibraryAdmin.rescanStarted(library.name) : LibraryAdmin.scanStarted(library.name)
        await change(said: said) { try await $0.scanLibrary(library.id, force: force) }
        await readAgain()
    }

    public func scanAll() async {
        await change(said: LibraryAdmin.scanningAll) { try await $0.scanAllLibraries() }
        await readAgain()
    }

    /// Moves the library at `from` to `to`: shown at once, then saved as
    /// the order everyone sees. The server's answer is shown once no later
    /// move waits; a refused move puts back what the server has.
    public func move(from: Int, to: Int) async {
        guard var list = libraries.value, list.indices.contains(from), list.indices.contains(to), from != to else {
            return
        }
        list.insert(list.remove(at: from), at: to)
        libraries = .ready(list)
        moving += 1
        defer { moving -= 1 }
        var answer: [Library]?
        await change { answer = try await $0.orderLibraries(list.map(\.id)) }
        if let answer {
            if moving == 1 { libraries = .ready(answer) }
        } else {
            await readLibraries()
        }
    }

    /// Moves the library `libraryId` `by` places (up when negative), as the
    /// web's arrows and VoiceOver's actions do.
    public func move(_ libraryId: Int, by: Int) async {
        guard let from = libraries.value?.firstIndex(where: { $0.id == libraryId }) else { return }
        await move(from: from, to: from + by)
    }

    /// Run while the page is on screen: the libraries and scans are read
    /// again each time it shows after the first, then the scans every few
    /// seconds while one is under way.
    public func watchScans() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(LibraryAdmin.scanPollMs))
            if !lost, !scanning.isEmpty { await poll() }
        }
    }

    /// Reads the scans again; the libraries too when a scan ended or one the
    /// list has as scanning isn't under way any more.
    func poll() async {
        let before = scanning
        guard let now = try? await api().activity().scans else { return }
        scans = .ready(now)
        let running = Set(now.filter { $0.phase != "done" }.map(\.libraryId))
        let list = libraries.value ?? []
        if moving == 0, !before.subtracting(running).isEmpty || list.contains(where: { $0.scanning && !running.contains($0.id) }) {
            await readLibraries()
        }
    }

    /// The libraries with a scan under way, as the list and the scans say.
    public var scanning: Set<Int> { LibraryAdmin.scanning(libraries.value ?? [], scans.value ?? []) }

    private func readAgain() async {
        await readScans()
        if moving == 0 { await readLibraries() }
    }
}

/// What the library form holds: what is typed and picked, not saved yet.
public struct LibraryForm: Equatable, Sendable {
    public var name = ""
    public var kind = LibraryKind.movies
    public var paths: [String] = []
    /// It holds movies and shows together.
    public private(set) var mixed = false
    /// What each of a mixed library's `paths` holds, but for the automatic ones.
    private var folderKinds: [String: FolderKind] = [:]
    /// Pley makes the library's collections from TMDB; only a film or mixed library shows and sends it.
    public var tmdbCollections = true
    /// Saving was tried without a folder: said before anything is sent, as the web does.
    public var noFolder = false

    public init() {}

    public init(_ library: Library) {
        name = library.name
        kind = library.kind
        paths = library.paths
        mixed = library.category == .mixed
        for (path, kind) in zip(library.paths, library.folderKinds) { setFolderKind(kind, of: path) }
        tmdbCollections = library.tmdbCollections
    }

    /// What the library holds, as Type picks it: a mixed one is made as a
    /// TV library, its folders automatic.
    public var category: LibraryKind {
        get { mixed ? .mixed : kind }
        set {
            guard newValue != category else { return }
            mixed = newValue == .mixed
            kind = mixed ? .shows : newValue
            folderKinds = [:]
        }
    }

    /// Makes a movie or TV library a mixed one, its folders keeping their
    /// type until changed, or puts it back.
    public mutating func setMixed(_ on: Bool) {
        mixed = on
        folderKinds = [:]
        if on {
            for path in paths { setFolderKind(kind == .movies ? .movies : .shows, of: path) }
        }
    }

    public func folderKind(of path: String) -> FolderKind { folderKinds[path] ?? .automatic }

    public mutating func setFolderKind(_ kind: FolderKind, of path: String) {
        folderKinds[path] = kind == .automatic ? nil : kind
    }

    /// Without `path`, and what was chosen for it.
    public mutating func remove(_ path: String) {
        paths.removeAll { $0 == path }
        folderKinds[path] = nil
    }

    /// What each of `paths` holds, as it is sent with them; `nil` unless mixed.
    public var sentFolderKinds: [FolderKind]? { mixed ? paths.map { folderKind(of: $0) } : nil }

    /// It can hold films, which get collections from TMDB.
    public var holdsFilms: Bool { mixed || kind == .movies }
}

/// A library's page of Settings → Libraries, or a new one's: its type
/// (for a new one), name and folders, picked on the server or typed, with
/// each folder's type in a mixed library, sent together; its scans; and
/// deleting it. `libraryId` is `nil` for a new one.
@MainActor
public final class LibraryAdminModel: AdminModel {
    public let libraryId: Int?
    @Published public internal(set) var library: AdminLoad<Library?> = .loading
    @Published public internal(set) var scan: ScanStatus?
    /// The form, from the library as first read; `nil` until then.
    @Published public var form: LibraryForm?
    /// The library was made, saved or deleted: the page closes.
    @Published public private(set) var finished = false

    public init(app: AppModel, libraryId: Int?) {
        self.libraryId = libraryId
        if libraryId == nil { form = LibraryForm() }
        super.init(app: app)
        if libraryId == nil { library = .ready(nil) }
    }

    public var isNew: Bool { libraryId == nil }

    /// What a new library can be: a server older than mixed libraries, whose
    /// libraries don't say whether they are, makes none.
    public var kinds: [LibraryKind] {
        let older = app.shell.libraries.contains { $0.mixed == nil }
        return older ? LibraryAdmin.kinds.filter { $0 != .mixed } : LibraryAdmin.kinds
    }

    /// Mixed is offered for the library shown: a movie or TV one, on a
    /// server that has mixed libraries.
    public var offersMixed: Bool {
        guard let library = library.value ?? nil, library.mixed != nil else { return false }
        return library.kind == .movies || library.kind == .shows
    }

    /// It was saved as a mixed library, and stays one.
    public var savedMixed: Bool { (library.value ?? nil)?.category == .mixed }

    /// Mixed is chosen and not saved yet: the form warns of what it can cost.
    public var warnsOfMixed: Bool { !savedMixed && form?.mixed == true }

    /// The switch is on and not saved yet: the form says that saving is for good.
    public var mixedForGood: Bool { offersMixed && warnsOfMixed }

    /// A scan of it is queued or running.
    public var scanning: Bool {
        library.value??.scanning == true || (scan.map { $0.phase != "done" } ?? false)
    }

    public func open() async {
        guard let id = libraryId else { return }
        await load(\LibraryAdminModel.library) { api -> Library? in try await api.managedLibrary(id) }
        scan = (try? await api().activity().scans).flatMap { LibraryAdmin.scan(of: id, in: $0) }
        if form == nil, let library = library.value ?? nil { form = LibraryForm(library) }
    }

    /// Adds `path` (picked or typed), once.
    public func addPath(_ path: String) {
        let trimmed = path.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, var form, !form.paths.contains(trimmed) else { return }
        form.paths.append(trimmed)
        form.noFolder = false
        self.form = form
    }

    public func removePath(_ path: String) {
        form?.remove(path)
    }

    /// The form differs from the library as saved (a new one's always can be sent).
    public var changed: Bool {
        guard let form else { return false }
        guard let library = library.value ?? nil else { return true }
        return form.name.trimmingCharacters(in: .whitespacesAndNewlines) != library.name || form.paths != library.paths
            || form.sentFolderKinds != LibraryForm(library).sentFolderKinds || changesCollections
    }

    /// Make collections from TMDB was turned on or off, for a library that shows it.
    private var changesCollections: Bool {
        guard let form, let library = library.value ?? nil else { return false }
        return form.holdsFilms && form.tmdbCollections != library.tmdbCollections
    }

    /// Saving turns the library's collections from TMDB off, which removes
    /// them, edits and all: the page asks before it saves.
    public var asksFirst: Bool {
        changesCollections && form?.tmdbCollections == false
    }

    /// Makes the library, or saves its name, folders and collections from
    /// TMDB; a name left empty is its type's, as the web does. Without a
    /// folder, nothing is sent and the form says so.
    public func save() async {
        guard var form else { return }
        if form.paths.isEmpty {
            form.noFolder = true
            self.form = form
            return
        }
        let typed = form.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = typed.isEmpty ? LibraryAdmin.kindName(form.category) : typed
        if let libraryId {
            // Sent only when it changes: turning it on reads the library's metadata again.
            let collections = changesCollections ? form.tmdbCollections : nil
            let change = LibraryChange(name: name, paths: form.paths, folderKinds: form.sentFolderKinds,
                                       tmdbCollections: collections)
            finished = await self.change(said: LibraryAdmin.updated) { _ = try await $0.changeLibrary(libraryId, change) }
        } else {
            // Only a film or mixed library shows the switch: another kind keeps the server's default.
            let new = NewLibrary(name: name, kind: form.kind, paths: form.paths, folderKinds: form.sentFolderKinds,
                                 tmdbCollections: form.tmdbCollections || !form.holdsFilms)
            finished = await change(said: LibraryAdmin.added(name)) { _ = try await $0.addLibrary(new) }
        }
    }

    /// Scans the library; `force` probes every file again and refreshes the metadata.
    public func scanNow(force: Bool) async {
        guard let library = library.value ?? nil else { return }
        let said = force ? LibraryAdmin.rescanStarted(library.name) : LibraryAdmin.scanStarted(library.name)
        await change(said: said) { try await $0.scanLibrary(library.id, force: force) }
        await open()
    }

    /// Deletes the library (asked first): its items and watch history go, its files stay.
    public func delete() async {
        guard let library = library.value ?? nil else { return }
        finished = await change(said: LibraryAdmin.deleted(library.name)) { try await $0.deleteLibrary(library.id) }
    }

    /// Reads the library and its scan again every few seconds while it is
    /// scanned; run it while the page is on screen.
    public func watchScans() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(LibraryAdmin.scanPollMs))
            if !lost, scanning { await poll() }
        }
    }

    /// Reads the library and its scan again, as the list's `poll` does: a
    /// read that fails keeps what shows, without a toast every few seconds
    /// while the server can't be reached.
    func poll() async {
        guard let id = libraryId, let api = try? await api(), let fresh = try? await api.managedLibrary(id),
              let scans = try? await api.activity().scans
        else { return }
        library = .ready(fresh)
        scan = LibraryAdmin.scan(of: id, in: scans)
    }
}

/// Picking a folder on the server, as the web's FolderPicker does (`POST
/// /api/fs`): `path` `nil` is the server's drives and places to start from.
@MainActor
public final class FolderBrowser: ObservableObject {
    @Published public private(set) var path: String?
    @Published public private(set) var listing: AdminLoad<FolderListing> = .loading
    private let api: () async throws -> PleyAPI
    private var task: Task<Void, Never>?

    public init(api: @escaping () async throws -> PleyAPI) {
        self.api = api
    }

    /// At the drives: nothing to go up to, nothing to choose.
    public var atRoots: Bool { path == nil }

    /// The folder shown, once read: what Select chooses.
    public var chosen: String? {
        if case .ready(let listing) = listing { return listing.path }
        return nil
    }

    /// Shows the folders in `path` (typed, or tapped), or the drives for `nil` or a blank one.
    public func go(_ path: String?) {
        let asked = path?.trimmingCharacters(in: .whitespacesAndNewlines)
        let wanted = asked?.isEmpty == false ? asked : nil
        task?.cancel()
        self.path = wanted
        listing = .loading
        task = Task {
            do {
                let found = try await api().folders(in: wanted)
                guard !Task.isCancelled else { return }
                listing = .ready(found)
            } catch is CancellationError {
            } catch {
                guard !Task.isCancelled else { return }
                listing = .failed(asSentence(describe(error)), stale: nil)
            }
        }
    }

    /// The folder above the one shown; the drives from a drive's top, or from a folder that couldn't be read.
    public func up() {
        if case .ready(let listing) = listing { go(listing.parent) } else { go(nil) }
    }

    public static var title: String { localized("Choose a folder") }
    public static var select: String { localized("Select this folder") }
    public static var upOneLevel: String { localized("Up one level") }
    public static var placeholder: String { localized("Type a path, e.g. D:\\Media\\Movies or /mnt/media") }
    public static var go: String { localized("Go") }
    public static var backToTop: String { localized("Back to top") }
    public static var empty: String { localized("No sub-folders here.") }
}
