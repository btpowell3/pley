import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
@testable import PleyScreens
import PleyTesting
import Testing

/// A signed-in app on `server`, at Home.
@MainActor
private func signedIn(_ server: FixtureServer) async throws -> AppModel {
    let store = MemoryTokenStore()
    try await keepSignIn(server, in: store)
    let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
    await app.start()
    try #require(app.root == .signedIn)
    return app
}

/// A music library's Library tab: Artists or Albums, as the web's.
@Suite struct MusicShowsParamsTests {
    @Test func albumsGoToTheWebsQueryAndBack() {
        let albums = LibraryParams().showing(.albums)
        #expect(albums.queryString == "list=albums")
        #expect(LibraryParams.parse("list=albums") == albums)
        #expect(LibraryParams.parse("tab=recommended&list=albums&sort=year")
            == LibraryParams(tab: .recommended, shows: .albums, sort: .year))
        #expect(LibraryParams.parse("list=songs").shows == .artists)
        #expect(albums.query.kind == "album")
        #expect(LibraryParams().query.kind == nil)
        // The query names the kind only for albums, so the artists' address stays as it was.
        #expect(albums.query.items(offset: 0, limit: 10).first == URLQueryItem(name: "kind", value: "album"))
        #expect(!LibraryParams().query.items(offset: 0, limit: 10).contains { $0.name == "kind" })
    }

    @Test func choosingWhatToListStartsAtTitle() {
        let byYear = LibraryParams(shows: .albums, sort: .year, order: .ascending)
        #expect(byYear.valid(for: .music) == byYear)
        let artists = byYear.showing(.artists)
        #expect(artists.sort == .title && artists.order == nil)
        // Artists have no year to sort by; albums do.
        #expect(LibraryParams.sorts(for: .music, shows: .albums) == [.title, .year, .added, .userRating, .lastPlayed])
        #expect(LibraryParams(sort: .year).valid(for: .music).sort == .title)
        // Only music lists albums.
        #expect(LibraryParams(shows: .albums).valid(for: .movies).shows == .artists)
    }
}

@MainActor
@Suite struct MusicAlbumsTests {
    @Test func aMusicLibraryListsItsAlbumsAndRemembersIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addLibrary(id: 7, name: "Records", kind: "music", count: 40)
        let app = try await signedIn(server)
        let model = LibraryModel(app: app, libraryId: 7)
        await model.load()
        #expect(model.offersShows)
        #expect(model.grid?.tile(at: 0)?.item.kind == .artist)
        model.show(.albums)
        #expect(model.sorts.contains(.year))
        #expect(await eventually { model.grid?.tile(at: 0)?.item.kind == .album })
        #expect(model.grid?.tile(at: 0)?.subtitle == "Artist 1")
        #expect(server.requests("/api/libraries/7/items").last?.query["kind"] == "album")
        model.sort(by: .year)
        #expect(await eventually { server.requests("/api/libraries/7/items").last?.query["sort"] == "year" })

        // Opened again: on the albums, as it was left.
        let again = LibraryModel(app: app, libraryId: 7)
        await again.load()
        #expect(again.params.shows == .albums && again.params.sort == .year)

        // A library of films offers no choice.
        let films = LibraryModel(app: app, libraryId: 1)
        await films.load()
        #expect(!films.offersShows)
    }

    @Test func aServerThatDoesntListAlbumsKeepsToArtists() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addLibrary(id: 7, name: "Records", kind: "music", count: 40)
        server.setListsAlbums(false)
        let app = try await signedIn(server)
        let model = LibraryModel(app: app, libraryId: 7, view: "list=albums")
        await model.load()
        #expect(await eventually { !model.offersShows && model.params.shows == .artists })
        #expect(await eventually { model.grid?.tile(at: 0)?.item.kind == .artist })
        model.show(.albums)
        #expect(model.params.shows == .artists)
    }
}
