import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
@testable import PleyScreens
import PleyTesting
import Testing

/// A signed-in app on `server`, at Home, with its event stream.
@MainActor
private func signedIn(_ server: FixtureServer) async throws -> AppModel {
    let store = MemoryTokenStore()
    try await keepSignIn(server, in: store)
    let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
    await app.start()
    try #require(app.root == .signedIn)
    return app
}

/// Libraries of movies and shows together: their page's tabs and their words.
@MainActor
@Suite struct MixedLibraryTests {
    @Test func itsSymbolAndCountAreItsOwn() {
        let library = Library(id: 9, name: "Documentaries", kind: .shows, itemCount: 34, mixed: true)
        #expect(LibraryEntry.symbol(library.category) == "books.vertical")
        let entries = LibraryPicker.entries(libraries: [library], liveTv: nil)
        #expect(entries.map(\.symbol) == ["books.vertical"])
        #expect(entries.map(\.detail) == ["34 titles"])
        #expect(LibraryPicker.label(showing: .library(9), last: nil, libraries: [library])
            == ("Documentaries", "books.vertical"))
        #expect(LibraryAdmin.kindName(library.category) == "Mixed")
        #expect(LibraryAdmin.count(library) == "34 titles")
    }

    @Test func itsPageListsMoviesAndShowsAsTitles() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addMixedLibrary(id: 9, name: "Documentaries", count: 4)
        let app = try await signedIn(server)
        let model = LibraryModel(app: app, libraryId: 9)
        await model.load()
        #expect(model.tabs.map { model.title(of: $0) } == ["Recommended", "Titles", "Collections"])
        // It opens where the others do, with movies and shows in one list.
        #expect(model.params.tab == .library)
        #expect(model.grid?.total == 4)
        #expect(model.grid?.tile(at: 0)?.item.kind == .movie && model.grid?.tile(at: 1)?.item.kind == .show)

        // An ordinary library keeps its own name for it.
        let movies = LibraryModel(app: app, libraryId: 1)
        await movies.load()
        #expect(movies.tabs.map { movies.title(of: $0) } == ["Recommended", "Library", "Collections"])
    }

    @Test func itsCollectionsCountTitles() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addMixedLibrary(id: 9, name: "Documentaries", count: 4)
        server.addCollection(id: 811, libraryId: 9, title: "Space", itemIds: [900_000, 900_001])
        let app = try await signedIn(server)
        await LibrariesModel(app: app).reload()
        let model = LibraryModel(app: app, libraryId: 9, view: "tab=collections")
        await model.load()
        #expect(model.collections.cards.map(\.subtitle) == ["2 titles"])
        let page = CollectionModel(app: app, collectionId: 811)
        await page.load()
        #expect(page.count == "2 titles")
    }
}
