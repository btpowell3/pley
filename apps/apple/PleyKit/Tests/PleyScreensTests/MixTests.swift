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

/// Make a Mix: offered where the server makes mixes, and made from the artists picked.
@MainActor
@Suite struct MixTests {
    @Test func makeAMixIsOfferedOnlyWhereTheServerMakesThem() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addLibrary(id: 7, name: "Records", kind: "music", count: 40)
        let app = try await signedIn(server)
        let music = LibraryModel(app: app, libraryId: 7)
        await music.load()
        #expect(await eventually { music.mixes == MixInfo(ai: false, maxArtists: 5, maxLength: 100) })
        let films = LibraryModel(app: app, libraryId: 1)
        await films.load()
        try await Task.sleep(for: .milliseconds(200))
        #expect(films.mixes == nil)
        #expect(server.requests("/api/mixes").count == 1)
        await LibrariesModel(app: app).reload()
        let listen = ListenModel(app: app)
        await listen.load()
        #expect(listen.mixes != nil)

        // A server before mixes: none offered.
        server.setMixes(ai: nil)
        let older = LibraryModel(app: app, libraryId: 7)
        await older.load()
        try await Task.sleep(for: .milliseconds(200))
        #expect(older.mixes == nil)
        await listen.load()
        #expect(listen.mixes == nil)
    }

    @Test func aMixIsMadeFromTheArtistsPickedAndOpens() async throws {
        let server = try await fixture()
        defer { server.stop() }
        // More artists than one page holds: every one is listed.
        server.addLibrary(id: 7, name: "Records", kind: "music", count: 620)
        let app = try await signedIn(server)
        let model = MixModel(app: app, info: MixInfo(), libraryId: 7)
        await model.load()
        #expect(model.artists?.count == 620)
        let artists = try #require(model.artists)

        model.search = "z 0060"
        #expect(model.shown.map(\.title) == (600...609).map { "Z 00\($0)" })
        model.search = ""
        #expect(!model.canMake)
        for artist in artists.prefix(6) { model.toggle(artist.id) }
        // Five at most.
        #expect(model.chosen == artists.prefix(5).map(\.id))
        #expect(model.isFull(artists[5].id) && !model.isFull(artists[0].id))
        model.toggle(artists[1].id)
        #expect(model.chosen.count == 4)
        #expect(model.name(artists[0].id) == artists[0].title)

        model.length = 25
        model.prompt = "A long drive"
        let id = try #require(await model.make())
        let asked = try #require(server.mixesAsked.last)
        #expect(asked.artistIds == model.chosen && asked.length == 25)
        // Without an AI service, what it is for isn't sent.
        #expect(asked.prompt == nil)
        #expect(server.playlistEntries(id)?.count == 3)
        #expect(app.shell.toast?.text == "Artist \(artists[0].id) Mix: 3 songs")
    }

    @Test func withAnAIServiceWhatTheMixIsForIsSent() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.addLibrary(id: 7, name: "Records", kind: "music", count: 3)
        server.setMixes(ai: true)
        let app = try await signedIn(server)
        let music = LibraryModel(app: app, libraryId: 7)
        await music.load()
        #expect(await eventually { music.mixes != nil })
        let info = try #require(music.mixes)
        #expect(info.ai)
        let model = MixModel(app: app, info: info, libraryId: 7)
        await model.load()
        model.toggle(try #require(model.artists?.first).id)
        model.prompt = "  A long drive  "
        #expect(await model.make() != nil)
        #expect(server.mixesAsked.last?.prompt == "A long drive")
        #expect(server.mixesAsked.last?.length == 50)
    }

    @Test func theLengthAndWhatItIsForKeepToTheServersLimits() {
        // A server that makes 60 tracks at most is offered no 100.
        #expect(MixModel.lengths(upTo: 100) == [25, 50, 100])
        #expect(MixModel.lengths(upTo: 60) == [25, 50])
        #expect(MixModel.lengths(upTo: 10) == [10])
        // The server counts Unicode scalars: a family of four is seven of them, kept whole or not at all.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}"
        let words = String(repeating: "a", count: MixModel.maxPrompt - 3) + family
        #expect(MixModel.limited(words) == String(repeating: "a", count: MixModel.maxPrompt - 3))
        #expect(MixModel.limited("A long drive") == "A long drive")
    }

    @Test func mixesDecodeAsTheServerSendsThem() throws {
        let info = try PleyJSON.decoder.decode(MixInfo.self, from: Data(#"{"ai":true,"max_artists":5,"max_length":100}"#.utf8))
        #expect(info == MixInfo(ai: true, maxArtists: 5, maxLength: 100))
        let made = try PleyJSON.decoder.decode(MadeMix.self, from: Data(
            #"{"playlist_id":12,"title":"Nils Frahm Mix","item_count":50,"by_ai":false}"#.utf8))
        #expect(made == MadeMix(playlistId: 12, title: "Nils Frahm Mix", itemCount: 50))
        #expect(MixModel.made(made) == "Nils Frahm Mix: 50 songs")
    }
}
