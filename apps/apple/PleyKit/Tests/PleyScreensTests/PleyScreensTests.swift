import CoreGraphics
import Foundation
import PleyAuth
import PleyCaps
import PleyCommon
import PleyData
import PleyModel
import PleyPlayer
@testable import PleyNetwork
@testable import PleyScreens
import PleyTesting
import Testing

private let testAgent = "pleyApple/9.9.9 (iOS 18.1; iPhone)"

func fixture() async throws -> FixtureServer {
    let server = FixtureServer()
    try await server.start()
    return server
}

/// The sign-in page without a browser: asks the fixture's `/oauth/authorize`
/// and follows its `303` back to the app by hand.
private struct FakeWebAuthenticator: WebAuthenticator {
    func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        let response = try await HTTPTransport(userAgent: testAgent)
            .perform(URLRequest(url: url), redirects: .endpoints, maxBytes: BodyLimit.small)
        guard response.status == 303, let location = response.header("Location"), let back = URL(string: location)
        else { throw AuthError.noBrowser }
        return back
    }
}

/// An app on memory stores, with the fake sign-in sheet and no network search.
/// Its player gets a recorded device's caps, a client id of its own, a
/// folder for late reports in the temporary folder, and `engines`.
@MainActor
func app(_ store: any TokenStore = MemoryTokenStore(), servers: [SavedServer] = [],
         client: AppClient = .ios,
         discover: @escaping @Sendable () -> AsyncStream<DiscoveryState> = { AsyncStream { $0.finish() } },
         engines: @escaping @MainActor () -> any PlayerEngine = { StillEngine() },
         music: @escaping @MainActor () -> any MusicOutput = { QuietMusicOutput() },
         nowPlaying: @escaping @MainActor () -> any NowPlayingSystem = { QuietNowPlaying() },
         settings: AppSettings = freshSettings(), tv: Bool = ShellModel.isTV,
         downloads: (any DownloadsService)? = nil, snapshots: SnapshotStore? = nil,
         shelf: ((@escaping @Sendable (String, Int) async throws -> Data) -> TopShelfWriter?)? = nil,
         deviceLanguages: @escaping () -> [String] = { ["en-US"] },
         applyLanguage: @escaping (Language, Locale) -> Void = { _, _ in },
         applyFormats: @escaping (DateTimeFormats, DateTimeFormats) -> Void = { _, _ in })
    -> AppModel {
    let transport = HTTPTransport(userAgent: testAgent)
    let repository = ServerRepository(store: MemoryServerListStore(servers))
    let session = SessionManager(transport: transport, tokenStore: store, servers: repository, client: client,
                                 sleep: { _ in try await Task.sleep(for: .milliseconds(5)) })
    let late = FileManager.default.temporaryDirectory.appendingPathComponent("pley-screens-\(UUID().uuidString)")
    return AppModel(session: session, servers: repository, transport: transport,
                    authenticator: client.signsInWithBrowser ? FakeWebAuthenticator() : nil, discover: discover,
                    caps: DeviceCaps(probe: RecordedProbe()),
                    playerSetup: .init(clientId: "apple-test", lateReports: late, quality: MemoryQuality(),
                                       ceilings: { _ in MemoryCeiling() }, engines: engines,
                                       liveEngines: { QuietLiveEngine() }, musicOutputs: music,
                                       nowPlaying: nowPlaying, deviceName: { "Living room" }),
                    settings: settings, tv: tv, downloads: downloads, snapshots: snapshots, shelf: shelf,
                    deviceLanguages: deviceLanguages, applyLanguage: applyLanguage, applyFormats: applyFormats)
}

/// Settings of their own, gone with the test.
func freshSettings() -> AppSettings {
    let name = "pley-test-\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defaults.removePersistentDomain(forName: name)
    return AppSettings(defaults: defaults)
}

/// Tokens the fixture gave, kept as a sign-in keeps them.
func keepSignIn(_ server: FixtureServer, in store: any TokenStore) async throws {
    let tokens = server.issueTokens()
    try await store.save(StoredTokens(
        issuer: server.origin, clientID: AppClient.ios.clientID, tokenEndpoint: server.origin + "/api/oauth/token",
        revocationEndpoint: server.origin + "/api/oauth/revoke", accessToken: tokens.accessToken,
        accessExpiresAt: Date().addingTimeInterval(3600), refreshToken: tokens.refreshToken,
        scope: FixtureServer.allScopes))
}

/// Waits until `condition` holds, for at most 5 seconds.
@MainActor
func eventually(_ condition: @MainActor () -> Bool) async -> Bool {
    for _ in 0..<500 {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return condition()
}

@MainActor
@Suite struct AppModelTests {
    @Test func withNoServerTheServersShow() async {
        let app = app()
        #expect(app.root == .starting)
        await app.start()
        #expect(app.root == .servers && app.signingIn.isEmpty)
    }

    @Test func theLastServerOpensAtStartWhenSignedIn() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [
            SavedServer(origin: "http://192.168.1.2:7539", name: "Old", lastUsed: Date(timeIntervalSince1970: 1)),
            SavedServer(origin: server.origin, name: "Kept name", id: "abc", lastUsed: Date()),
        ])
        await app.start()
        // At start, Home shows straight away: choosing a profile is for after a sign-in.
        #expect(app.root == .signedIn)
        #expect(app.user?.name == "Alex")
        #expect(app.server?.name == "Living Room")
        #expect(app.server?.id == "abc")
    }

    @Test func theLastServerWithoutASignInShowsTheServers() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app(servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        #expect(app.root == .servers && app.signingIn.isEmpty)
        #expect(app.user == nil)
    }

    @Test func aServerThatDoesNotAnswerAtStartSaysSo() async throws {
        let server = try await fixture()
        let origin = server.origin
        server.stop()
        let app = app(servers: [SavedServer(origin: origin, name: "Gone", lastUsed: Date())])
        await app.start()
        #expect(app.root == .servers && app.signingIn.isEmpty)
        #expect(app.notice?.hasPrefix("Gone: ") == true)
    }

    @Test func aSignInTheServerEndsGoesBackToSignInWithWhy() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        #expect(app.root == .signedIn)
        server.refuseEveryToken()
        let home = HomeModel(app: app)
        await home.reload()
        #expect(await eventually { app.signingIn.last != nil })
        guard let entry = app.signingIn.last else { return }
        #expect(entry.origin == server.origin)
        #expect(app.notice == PleyError.signedOut.userMessage)
        #expect(app.user == nil)
        #expect(SignInModel(app: app, entry: entry).notice == PleyError.signedOut.userMessage)
    }

    @Test func signingOutRevokesAndShowsTheServers() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        await app.signOut()
        #expect(app.root == .servers && app.signingIn.isEmpty)
        #expect(server.requests("/api/oauth/revoke").count == 1)
        #expect(try await store.load(issuer: server.origin) == nil)
    }
}

@MainActor
@Suite struct ServersModelTests {
    @Test func aTypedAddressOpensTheServersSignIn() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app()
        await app.start()
        let servers = ServersModel(app: app)
        servers.address = "  \(server.origin)  "
        await servers.add()
        #expect(servers.error == nil)
        #expect(servers.address.isEmpty)
        guard let entry = app.signingIn.last else {
            Issue.record("no sign-in: \(app.root)")
            return
        }
        #expect(entry.origin == server.origin)
        #expect(entry.name == "Living Room")
    }

    @Test func somethingElseIsRefusedInWords() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.answer(path: "/api/server", status: 200, json: #"{"hello":"world"}"#)
        let app = app()
        await app.start()
        let servers = ServersModel(app: app)
        servers.address = server.origin
        await servers.add()
        #expect(servers.error == PleyError.notPley.userMessage)
        #expect(app.root == .servers && app.signingIn.isEmpty)
    }

    @Test func foundAndSavedServersAreListedApart() async throws {
        let found = FoundServer(origin: "http://192.168.1.9:7539", name: "Den", id: "den", version: "1.0.0")
        let state = DiscoveryState(servers: [found], blocked: false, searching: false)
        let app = app(servers: [SavedServer(origin: "http://192.168.1.2:7539", name: "Office", lastUsed: Date())],
                      discover: { AsyncStream { $0.yield(state); $0.finish() } })
        let servers = ServersModel(app: app)
        await servers.load()
        await servers.browse()
        #expect(servers.savedEntries.map(\.name) == ["Office"])
        #expect(servers.foundEntries.map(\.name) == ["Den"])
        #expect(!servers.searching)
    }

    @Test func aRefusedNetworkIsShown() async {
        let app = app(discover: { AsyncStream { $0.yield(DiscoveryState(blocked: true, searching: false)); $0.finish() } })
        let servers = ServersModel(app: app)
        await servers.browse()
        #expect(servers.blocked)
    }

    @Test func forgettingASavedServerSignsOutOfIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        let servers = ServersModel(app: app)
        await servers.load()
        let entry = try #require(servers.savedEntries.first)
        await servers.forget(entry)
        #expect(servers.entries.isEmpty)
        #expect(server.requests("/api/oauth/revoke").count == 1)
        #expect(try await store.load(issuer: server.origin) == nil)
    }
}

@MainActor
@Suite struct SignInModelTests {
    private func signIn(_ app: AppModel, _ server: FixtureServer) async throws -> SignInModel {
        try await app.open(ServerEntry(origin: server.origin, name: "Living Room", saved: false, found: false))
        guard let entry = app.signingIn.last else { throw AuthError.noCode }
        return SignInModel(app: app, entry: entry)
    }

    @Test func theBrowserSignsInAndTheHouseholdShows() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app()
        let model = try await signIn(app, server)
        #expect(model.canUseBrowser)
        #expect(!model.unencryptedWarning)
        model.signInWithBrowser()
        // The fixture's household has five profiles, so they show first.
        #expect(await eventually { app.root == .profiles })
        #expect(app.user?.name == "Alex")
        app.keepProfile()
        #expect(app.root == .signedIn)
    }

    @Test func aCodeIsShownWithItsQRCodeAndSignsIn() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app(client: .tvos)
        let model = try await signIn(app, server)
        #expect(!model.canUseBrowser)
        model.signInWithCode()
        #expect(await eventually { if case .code = model.phase { true } else { false } })
        guard case .code(let code, let qr) = model.phase else { return }
        #expect(code.userCode.count == 9)
        #expect(model.codeAddress?.hasPrefix(server.origin) == true)
        #expect(qr != nil)
        #expect(model.secondsLeft > 0)
        server.approveDevice()
        #expect(await eventually { app.root == .profiles })
    }

    @Test func aRefusedCodeSaysSoAndCanBeTriedAgain() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app(client: .tvos)
        let model = try await signIn(app, server)
        server.denyDevice()
        model.signInWithCode()
        #expect(await eventually { if case .failed = model.phase { true } else { false } })
        guard case .failed(let why) = model.phase else { return }
        #expect(why == AuthError.refused.message)
        #expect(model.usingCode)
    }

    @Test func cancellingStopsWaiting() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = app(client: .tvos)
        let model = try await signIn(app, server)
        model.signInWithCode()
        #expect(await eventually { if case .code = model.phase { true } else { false } })
        model.cancel()
        guard case .idle = model.phase else {
            Issue.record("still waiting")
            return
        }
        // A poll already sent may still arrive; after it, none (they'd come every 5 ms).
        try await Task.sleep(for: .milliseconds(100))
        let polls = server.requests("/api/oauth/token").count
        try await Task.sleep(for: .milliseconds(200))
        #expect(server.requests("/api/oauth/token").count == polls)
    }

    @Test func countdowns() {
        #expect(SignInModel.minutes(605) == "10:05")
        #expect(SignInModel.minutes(59) == "0:59")
        #expect(SignInModel.minutes(-3) == "0:00")
    }
}

@MainActor
@Suite struct ProfilesModelTests {
    private func signedIn(_ server: FixtureServer) async throws -> AppModel {
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        app.showProfiles()
        return app
    }

    @Test func theHouseholdIsListedAndALockedProfileCannotBeChosen() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let model = ProfilesModel(app: try await signedIn(server))
        await model.load()
        #expect(model.profiles.map(\.name) == ["Alex", "Sam", "Kids", "Robin", "Guest"])
        let guest = try #require(model.profiles.first { $0.name == "Guest" })
        #expect(!ProfilesModel.canChoose(guest))
        #expect(model.profiles.filter(ProfilesModel.canChoose).count == 4)
    }

    @Test func aPinThatIsNotFourToEightDigitsIsNotSent() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let model = ProfilesModel(app: try await signedIn(server))
        await model.load()
        let sam = try #require(model.profiles.first { $0.name == "Sam" })
        await model.choose(sam)
        #expect(model.pinFor == sam)
        for pin in ["", "123", "123456789", "12a4", "１２３４"] {
            model.pin = pin
            await model.submitPin()
            #expect(model.pinError == ProfileSwitchError.pinFormat.message)
        }
        #expect(server.journal.allSatisfy { $0.grantType != FixtureServer.switchProfileGrant })
    }

    @Test func aWrongPinIsRefusedAndTheRightOneSwitches() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = ProfilesModel(app: app)
        await model.load()
        let sam = try #require(model.profiles.first { $0.name == "Sam" })
        await model.choose(sam)
        model.pin = "9999"
        await model.submitPin()
        #expect(model.pinError == ProfileSwitchError.wrongPin.message)
        #expect(model.pin.isEmpty)
        #expect(app.root == .profiles)
        #expect(app.user?.name == "Alex")
        let version = app.homeVersion

        model.pin = "1234"
        await model.submitPin()
        #expect(model.pinFor == nil)
        #expect(app.user?.name == "Sam")
        #expect(app.root == .signedIn)
        #expect(app.homeVersion == version + 1)
    }

    @Test func aProfileWithoutPinSwitchesAndOneWithAPasswordExplains() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = ProfilesModel(app: app)
        await model.load()
        let robin = try #require(model.profiles.first { $0.name == "Robin" })
        await model.choose(robin)
        #expect(model.error == ProfileSwitchError.needsBrowser.message)
        #expect(app.user?.name == "Alex")

        let kids = try #require(model.profiles.first { $0.name == "Kids" })
        await model.choose(kids)
        #expect(app.user?.name == "Kids")
        #expect(app.root == .signedIn)
    }

    @Test func avatars() {
        #expect(Avatar.initials("Alex") == "A")
        #expect(Avatar.initials("alex  smith jones") == "AS")
        #expect(Avatar.initials("  ") == "?")
        #expect(Avatar.rgb("#38bdf8")?.red == 0x38 / 255.0)
        #expect(Avatar.rgb("#fff")?.green == 1)
        #expect(Avatar.rgb("red") == nil)
        #expect(Avatar.rgb("#12345g") == nil)
        #expect(Avatar.rgb(nil) == nil)
    }
}

@MainActor
@Suite struct HomeModelTests {
    @Test func aFailedRefreshKeepsTheRowsShown() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        let home = HomeModel(app: app)
        await home.reload()
        server.stop()
        await home.reload()
        guard case .loaded(let hubs) = home.state, !hubs.isEmpty else {
            Issue.record("the rows went: \(home.state)")
            return
        }
    }

    @Test func aFailedReloadNeverLeavesTheLastProfilesRows() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        let home = HomeModel(app: app)
        await home.reload()
        guard case .loaded = home.state else {
            Issue.record("not loaded: \(home.state)")
            return
        }
        let profiles = ProfilesModel(app: app)
        await profiles.load()
        await profiles.choose(try #require(profiles.profiles.first { $0.name == "Kids" }))
        #expect(app.user?.name == "Kids")
        server.stop()
        await home.reload()
        guard case .failed = home.state else {
            Issue.record("the last profile's rows stayed: \(home.state)")
            return
        }
    }

    @Test func anotherProfilesHomeStopsTheLastOnesTopRatedRows() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        // The banner's loop asks library 1, then 2, for their Top Rated rows:
        // it waits on library 1 until the next profile's Home has loaded.
        server.hold(path: "/api/libraries/1/hubs", method: "GET")
        let home = HomeModel(app: app)
        await home.reload()
        // The next profile sees only Music, so its Home asks no library's rows.
        server.removeLibrary(id: 1)
        server.removeLibrary(id: 2)
        let profiles = ProfilesModel(app: app)
        await profiles.load()
        await profiles.choose(try #require(profiles.profiles.first { $0.name == "Kids" }))
        await home.reload()
        server.release(path: "/api/libraries/1/hubs", method: "GET")
        try await Task.sleep(for: .milliseconds(500))
        #expect(server.requests("/api/libraries/2/hubs").isEmpty)
    }

    @Test func homeShowsTheRowsWithPosters() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())])
        await app.start()
        let home = HomeModel(app: app)
        await home.reload()
        guard case .loaded(let hubs) = home.state else {
            Issue.record("not loaded: \(home.state)")
            return
        }
        #expect(!hubs.isEmpty)
        let item = try #require(hubs.first?.tiles.first?.item)
        let path = try #require(HomeModel.posterPath(item))
        let image = try await app.images.image(path: path, widthPx: HomeModel.pixels(110, scale: 3))
        #expect(image.width == 330)
    }

    @Test func tilesAskForTheScreensPixels() {
        #expect(HomeModel.pixels(110, scale: 2) == 220)
        #expect(HomeModel.pixels(250, scale: 1) == 250)
        #expect(HomeModel.pixels(130, scale: 0) == 130)
    }
}

@Suite struct QRCodeTests {
    @Test func aCodeIsSquareInWholeModulesWithItsQuietZone() throws {
        let text = "http://192.168.1.20:7539/link?code=BCDFGHJK"
        let modules = try #require(QRCode.modules(text))
        // A QR code's side is 21 modules, plus 4 per version above 1.
        #expect(modules.count >= 21 && (modules.count - 21) % 4 == 0)
        #expect(modules.allSatisfy { $0.count == modules.count })
        #expect(QRCode.finder(modules, row: 0, column: 0))
        #expect(QRCode.finder(modules, row: 0, column: modules.count - 7))
        #expect(QRCode.finder(modules, row: modules.count - 7, column: 0))
        #expect(!QRCode.finder(modules, row: modules.count - 7, column: modules.count - 7))

        let image = try #require(QRCode.make(text, scale: 8))
        #expect(image.width == image.height)
        #expect(image.width == (modules.count + 2 * QRCode.quietZone) * 8)
        #expect(image.width % 8 == 0)
    }

    @Test func theQuietZoneIsWhiteAndModulesAreDark() throws {
        let image = try #require(QRCode.make("BCDF-GHJK", scale: 4))
        let data = try #require(image.dataProvider?.data as Data?)
        let side = image.width
        func pixel(_ x: Int, _ y: Int) -> UInt8 { data[y * image.bytesPerRow + x] }
        // The quiet zone, then the top-left finder's corner.
        #expect(pixel(0, 0) == 255)
        #expect(pixel(4 * 4 - 1, 4 * 4 - 1) == 255)
        #expect(pixel(4 * 4, 4 * 4) == 0)
        #expect(pixel(side - 1, side - 1) == 255)
    }
}

@Suite struct PlaceholderTests {
    /// packages/placeholder's examples, which every app's gradient is held to: each title's hue, and
    /// its two colors as CSS makes them, within a step of a byte.
    @Test func colorsAreThePlaceholderFilesExamples() throws {
        let file = try #require(Self.marks)
        // PlaceholderArt draws CSS's 135°: another angle needs it drawn again.
        #expect(file.gradient.angle == 135)
        #expect(!file.examples.isEmpty)
        func bytes(_ c: (red: Double, green: Double, blue: Double)) -> [Int] {
            [c.red, c.green, c.blue].map { Int(($0 * 255).rounded()) }
        }
        func hex(_ text: String) -> [Int] {
            let value = Int(text.dropFirst(), radix: 16) ?? -1
            return [(value >> 16) & 0xFF, (value >> 8) & 0xFF, value & 0xFF]
        }
        func near(_ a: [Int], _ b: [Int]) -> Bool {
            zip(a, b).allSatisfy { abs($0 - $1) <= 1 }
        }
        for example in file.examples {
            #expect(Placeholder.hue(example.seed) == example.hue, "\(example.seed)")
            let colors = Placeholder.colors(example.seed)
            #expect(near(bytes(colors.from), hex(example.from)), "\(example.seed)")
            #expect(near(bytes(colors.to), hex(example.to)), "\(example.seed)")
        }
    }

    @Test func colorsAreTheWebsHsl() {
        func bytes(_ c: (red: Double, green: Double, blue: Double)) -> [Int] {
            [c.red, c.green, c.blue].map { Int(($0 * 255).rounded()) }
        }
        // "" → hsl(0 30% 22%) to hsl(40 35% 12%).
        let colors = Placeholder.colors("")
        #expect(bytes(colors.from) == [73, 39, 39])
        #expect(bytes(colors.to) == [41, 34, 20])
        #expect(bytes(Placeholder.hsl(0, 1, 0.5)) == [255, 0, 0])
        #expect(bytes(Placeholder.hsl(120, 1, 0.5)) == [0, 255, 0])
        #expect(bytes(Placeholder.hsl(240, 1, 0.5)) == [0, 0, 255])
    }

    /// packages/placeholder/placeholder.json, the gradient and the mark every app draws.
    private struct Marks: Decodable {
        struct Poster: Decodable {
            var path: String
            var alpha: Double
        }

        struct Gradient: Decodable {
            var angle: Int
        }

        struct Example: Decodable {
            var seed: String
            var hue: Int
            var from: String
            var to: String
        }

        var gradient: Gradient
        var examples: [Example]
        var grid: Double
        var share: Double
        var shareOverTitle: Double
        var max: Double
        var gap: Double
        var posters: [Poster]
        var glyphs: [String: String]
        var kinds: [String: String]
        var fallback: String

        enum CodingKeys: String, CodingKey {
            case gradient, examples, grid, share, shareOverTitle, max, gap, posters, glyphs, kinds
            case fallback = "default"
        }
    }

    /// placeholder.json, found from this file up the repository.
    private static let marks: Marks? = {
        var directory = URL(fileURLWithPath: #filePath)
        while directory.pathComponents.count > 1 {
            directory.deleteLastPathComponent()
            let file = directory.appendingPathComponent("packages/placeholder/placeholder.json")
            if FileManager.default.fileExists(atPath: file.path) {
                return try? JSONDecoder().decode(Marks.self, from: Data(contentsOf: file))
            }
        }
        return nil
    }()

    @Test func theMarkIsTheOneInThePlaceholderFile() throws {
        let marks = try #require(Self.marks)
        #expect(Double(Placeholder.markGrid) == marks.grid)
        #expect(Double(Placeholder.markShare) == marks.share)
        #expect(Double(Placeholder.markShareOverTitle) == marks.shareOverTitle)
        #expect(Double(Placeholder.markMax) == marks.max)
        #expect(Double(Placeholder.markGap) == marks.gap)
        #expect(Placeholder.markPosters.map { $0.path } == marks.posters.map { $0.path })
        #expect(Placeholder.markPosters.map { $0.alpha } == marks.posters.map { $0.alpha })
        #expect(Dictionary(uniqueKeysWithValues: MarkGlyph.allCases.map { ($0.rawValue, $0.path) }) == marks.glyphs)
        #expect(Placeholder.markKinds.mapValues { $0.rawValue } == marks.kinds)
        #expect(Placeholder.markDefault.rawValue == marks.fallback)
    }

    @Test func eachKindTakesItsLibrarysGlyph() {
        #expect(Placeholder.glyph(kind: .movie) == .movies)
        #expect(Placeholder.glyph(kind: .season) == .shows)
        #expect(Placeholder.glyph(kind: .episode) == .shows)
        #expect(Placeholder.glyph(kind: .artist) == .music)
        #expect(Placeholder.glyph(kind: .album) == .music)
        #expect(Placeholder.glyph(kind: ItemKind(rawValue: "part")) == .audiobooks)
        // Any other kind, one from a newer server too, takes the logo's play.
        #expect(Placeholder.glyph(kind: .extra) == .play)
        #expect(Placeholder.glyph(kind: ItemKind(rawValue: "collection")) == .play)
        #expect(Placeholder.glyph(kind: nil) == .play)
    }

    /// Points on placeholder.json's glyph paths: each glyph's parts are cut out of
    /// the front poster, and the gaps between them stay filled.
    @Test func eachGlyphIsCutOutOfTheFrontPoster() throws {
        let glyphs: [(glyph: MarkGlyph, cut: [CGPoint], filled: [CGPoint])] = [
            (.play, [CGPoint(x: 23, y: 32)], []),
            // The clapperboard's body and stick, and the gap between them.
            (.movies, [CGPoint(x: 23, y: 36), CGPoint(x: 19, y: 29.4)], [CGPoint(x: 23, y: 31)]),
            // The TV and its antenna, and inside the antenna's V.
            (.shows, [CGPoint(x: 23, y: 34.6), CGPoint(x: 20.5, y: 25.6)], [CGPoint(x: 23, y: 26)]),
            // A note's head and the beam, and between the stems.
            (.music, [CGPoint(x: 19.2, y: 37), CGPoint(x: 25, y: 26.7)], [CGPoint(x: 24, y: 32)]),
            // Both pages, and the spine between them.
            (.audiobooks, [CGPoint(x: 19, y: 32), CGPoint(x: 27, y: 32)], [CGPoint(x: 23, y: 32)]),
        ]
        #expect(glyphs.map { $0.glyph } == MarkGlyph.allCases)
        for (glyph, cut, filled) in glyphs {
            let layers = Placeholder.markLayers(glyph)
            #expect(layers.map { $0.alpha } == [0.16, 0.24, 0.36])
            #expect(layers.map { $0.evenOdd } == [false, false, true])
            let front = try #require(layers.last?.path)
            // Left of every glyph it is filled; its corners are rounded.
            #expect(front.contains(CGPoint(x: 14, y: 32), using: .evenOdd), "\(glyph)")
            #expect(!front.contains(CGPoint(x: 12.3, y: 15.8), using: .evenOdd), "\(glyph)")
            for point in cut {
                #expect(!front.contains(point, using: .evenOdd), "\(glyph) at \(point)")
            }
            for point in filled {
                #expect(front.contains(point, using: .evenOdd), "\(glyph) at \(point)")
            }
        }
    }

    @Test func thePathsAreReadWhole() {
        func near(_ a: CGRect, _ b: CGRect) -> Bool {
            [a.minX - b.minX, a.minY - b.minY, a.maxX - b.maxX, a.maxY - b.maxY].allSatisfy { abs($0) < 0.001 }
        }
        let layers = Placeholder.markLayers(.play)
        // Each poster spans what placeholder.json gives it, so none of its commands was dropped.
        #expect(near(layers[0].path.boundingBox, CGRect(x: 46, y: 21.5, width: 6, height: 21)))
        #expect(near(layers[1].path.boundingBox, CGRect(x: 36, y: 18.5, width: 8, height: 27)))
        #expect(near(Placeholder.path(Placeholder.markPosters[2].path).boundingBox,
                     CGRect(x: 12, y: 15.5, width: 22, height: 33)))
        // The posters behind keep their left corners square, under the one in front; their right ones are rounded.
        #expect(layers[1].path.contains(CGPoint(x: 36.2, y: 18.7)))
        #expect(layers[0].path.contains(CGPoint(x: 49, y: 32)))
        #expect(!layers[0].path.contains(CGPoint(x: 51.8, y: 21.7)))
        // Every glyph stays 3 units inside the front poster.
        for glyph in MarkGlyph.allCases {
            let box = Placeholder.path(glyph.path).boundingBox
            #expect(!box.isEmpty && CGRect(x: 15, y: 18.5, width: 16, height: 27).contains(box), "\(glyph)")
        }
    }
}

@Suite struct WordsTests {
    @Test func messagesReadAsSentences() {
        #expect(asSentence("no answer in time") == "No answer in time.")
        #expect(asSentence("  wrong PIN!") == "Wrong PIN!")
        #expect(asSentence("Waiting…") == "Waiting…")
        #expect(asSentence("") == "")
    }

    /// The capital is the language's: Turkish writes "i" as "İ", English as "I".
    @Test func aSentenceTakesItsLanguagesCapital() {
        #expect(asSentence("indirme kaydedilemedi", locale: Locale(identifier: "tr")) == "İndirme kaydedilemedi.")
        #expect(asSentence("it may need an update", locale: Locale(identifier: "en")) == "It may need an update.")
        // Korean has no capitals: the sentence only takes its period.
        #expect(asSentence("다운로드를 저장할 수 없습니다", locale: Locale(identifier: "ko")) == "다운로드를 저장할 수 없습니다.")
    }

    /// Chinese and Japanese end a sentence with their own full stop, "。".
    @Test func aSentenceEndsWithItsScriptsFullStop() {
        #expect(asSentence("Pleyサーバーではありません", locale: Locale(identifier: "ja")) == "Pleyサーバーではありません。")
        #expect(asSentence("PINが違います。", locale: Locale(identifier: "ja")) == "PINが違います。")
        #expect(asSentence("这不是 Pley 服务器", locale: Locale(identifier: "zh-Hans")) == "这不是 Pley 服务器。")
    }
}
