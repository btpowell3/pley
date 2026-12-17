import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
@testable import PleyScreens
import PleyTesting
import Testing

/// Themes (docs/THEMES.md): each profile's pick, kept on this device under
/// its server, Midnight outside a profile, and the palette shown last for
/// the next start.
@MainActor
@Suite struct AppearanceTests {
    private func signedIn(_ server: FixtureServer, settings: AppSettings) async throws -> AppModel {
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())],
                      settings: settings)
        await app.start()
        try #require(app.root == .signedIn)
        return app
    }

    @Test func aPickIsKeptForTheProfileOnTheServer() {
        let settings = freshSettings()
        let pick = Palette(theme: .twilight, accent: .gold)
        settings.setPalette(pick, origin: "https://a.example", profileId: 1)
        #expect(settings.palette(origin: "https://a.example", profileId: 1) == pick)
        // Another profile, or the same id on another server, picked nothing.
        #expect(settings.palette(origin: "https://a.example", profileId: 2) == .default)
        #expect(settings.palette(origin: "https://b.example", profileId: 1) == .default)
        // Midnight in its own accent is what nothing kept shows.
        settings.setPalette(.default, origin: "https://a.example", profileId: 1)
        #expect(settings.palette(origin: "https://a.example", profileId: 1) == .default)
        settings.lastPalette = Palette(theme: .sunshine)
        #expect(settings.lastPalette == Palette(theme: .sunshine))
    }

    @Test func theProfilesPickShowsInsideItAndMidnightOutside() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let settings = freshSettings()
        let app = try await signedIn(server, settings: settings)
        #expect(app.palette == .default)
        let pick = Palette(theme: .nightshade, accent: .amber)
        app.pick(pick)
        #expect(app.palette == pick && settings.lastPalette == pick)
        // "Who's watching?" is outside a profile: Midnight.
        app.showProfiles()
        #expect(app.palette == .default)
        let profiles = ProfilesModel(app: app)
        await profiles.load()
        await profiles.choose(try #require(profiles.profiles.first(where: \.current)))
        #expect(app.palette == pick)
        // Another profile has its own: none yet.
        app.showProfiles()
        await profiles.load()
        await profiles.choose(try #require(profiles.profiles.first { $0.name == "Kids" }))
        #expect(app.user?.name == "Kids" && app.palette == .default)
        // The next start draws the one shown last before it knows who is signed in.
        app.pick(Palette(theme: .sunshine))
        let next = PleyScreensTests.app(settings: settings)
        #expect(next.palette == Palette(theme: .sunshine))
    }
}
