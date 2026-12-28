import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
@testable import PleyScreens
import PleyTesting
import Testing

/// Everything the iPhone app asks for, managing the server included.
private let managing = FixtureServer.allScopes + " server"

/// An administrator's app on `server`, signed in with `scope`, at Home.
@MainActor
private func signedIn(_ server: FixtureServer, scope: String = managing, client: AppClient = .ios,
                      refusing: Bool = false) async throws -> AppModel {
    server.listServerScope()
    server.refuseServerScope(refusing)
    let store = MemoryTokenStore()
    let tokens = server.issueTokens(scope: scope)
    try await store.save(StoredTokens(
        issuer: server.origin, clientID: client.clientID, tokenEndpoint: server.origin + "/api/oauth/token",
        revocationEndpoint: server.origin + "/api/oauth/revoke", accessToken: tokens.accessToken,
        accessExpiresAt: Date().addingTimeInterval(3600), refreshToken: tokens.refreshToken, scope: scope))
    let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())],
                  client: client)
    await app.start()
    try #require(app.root == .signedIn)
    return app
}

@MainActor
@Suite struct AdminAccessTests {
    @Test func onlyAnAdministratorsSignInWithServerManages() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let manages = try await signedIn(server)
        #expect(manages.adminAccess == .manages)

        let without = try await signedIn(server, scope: FixtureServer.allScopes)
        #expect(without.adminAccess == .signInAgain)

        server.setAccountAdmin(false)
        let viewer = try await signedIn(server)
        #expect(viewer.adminAccess == .none)
    }

    @Test func signingInAgainIsOfferedOnlyWhereTheServerWouldAllowIt() async throws {
        // A server from before iPhones could manage it lists `server`
        // without naming them, and would refuse it after the password.
        let server = try await fixture()
        defer { server.stop() }
        let old = try await signedIn(server, scope: FixtureServer.allScopes, refusing: true)
        #expect(old.serverMetadata?.scopesSupported?.contains("server") == true)
        #expect(old.adminAccess == .none)
        // A sign-in that has it manages, whatever the metadata says.
        let manages = try await signedIn(server, refusing: true)
        #expect(manages.adminAccess == .manages)
    }

    @Test func theMacAndAppleTVNeverManage() throws {
        var user = User(id: 2, username: "alex", name: "Alex")
        user.accountAdmin = true
        user.scope = managing
        let origin = "http://192.168.1.20:7539"
        let named = try ServerMetadata.parse(JSONSerialization.data(withJSONObject: [
            "issuer": origin, "authorization_endpoint": origin + "/oauth/authorize",
            "token_endpoint": origin + "/api/oauth/token", "revocation_endpoint": origin + "/api/oauth/revoke",
            "code_challenge_methods_supported": ["S256"], "scopes_supported": ["library", "server"],
            "pley_server_scope_clients": AppClient.allCases.map(\.clientID),
        ]), origin: origin)
        for metadata in [named, nil] {
            #expect(AdminAccess.of(user, client: .ios, metadata: metadata) == .manages)
            #expect(AdminAccess.of(user, client: .macos, metadata: metadata) == .none)
            #expect(AdminAccess.of(user, client: .tvos, metadata: metadata) == .none)
        }
        user.scope = FixtureServer.allScopes
        #expect(AdminAccess.of(user, client: .ios, metadata: named) == .signInAgain)
        #expect(AdminAccess.of(user, client: .ios, metadata: nil) == .none)
        #expect(AdminAccess.of(user, client: .macos, metadata: named) == .none)
    }

    @Test func signingInToManageSaysWhy() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server, scope: FixtureServer.allScopes)
        app.signInToManage()
        #expect(app.notice == AdminWords.signInNotice)
        #expect(app.root == .servers && app.signingIn.count == 1)
    }

    @Test func aPageIsLostOnceTheRoleIsTakenAway() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = DashboardModel(app: app)
        await model.open()
        #expect(model.system.value?.name == "Living Room")
        #expect(!model.lost)
        server.setAccountAdmin(false)
        await model.readTranscoder()
        #expect(model.lost)
        // Me is told: the account no longer manages it.
        #expect(await eventually { app.adminAccess == .none })
        // Nothing more is read.
        let reads = server.journal.count
        await model.readResources()
        await model.cleanUp()
        #expect(server.journal.count == reads)
    }
}

@MainActor
@Suite struct DashboardModelTests {
    @Test func theDashboardReadsTheServerItsStorageAndEveryonesPlays() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = DashboardModel(app: app)
        await model.open()
        #expect(model.system.value?.transcoder.encoders == ["libx264", "h264_videotoolbox"])
        #expect(model.system.value?.tmdbKey == false)
        #expect(model.storage.value?.blobBytes == 12_000_000)
        #expect(model.plays.count == DashboardModel.historyPage)
        let history = try #require(server.requests("/api/history").last)
        #expect(history.query["all"] == "1" && history.query["limit"] == "10")
        #expect(model.canLoadMore)
        await model.loadMore()
        #expect(model.plays.count == 20)
        #expect(server.requests("/api/history").last?.query["offset"] == "10")
    }

    @Test func morePlaysShownThanAPageAreReadAgainInPages() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.setHistory(count: 230)
        let app = try await signedIn(server)
        let model = DashboardModel(app: app)
        await model.open()
        for _ in 0..<21 { await model.loadMore() }
        #expect(model.plays.count == 220)
        let before = server.requests("/api/history").count
        await model.open()
        // The server answers 200 at most: the rest come in a second page.
        let asked = server.requests("/api/history").dropFirst(before).map { [$0.query["offset"], $0.query["limit"]] }
        #expect(asked == [["0", "200"], ["200", "20"]])
        #expect(model.plays.count == 220)
        #expect(model.canLoadMore)
    }

    @Test func whyTheLibrariesWorkWaits() {
        #expect(DashboardWords.libraryWork(LibraryWorkStatus(waiting: "scanning"), now: 0)
            == "waits while new libraries are scanned or imported")
        #expect(DashboardWords.libraryWork(LibraryWorkStatus(waiting: "playing"), now: 0) == "waits while something plays")
        #expect(DashboardWords.libraryWork(LibraryWorkStatus(), now: 0) == nil)
    }

    @Test func whatPlaysIsShownMovingOnAndStoppedWithAMessage() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        var clock = 1_000
        let model = DashboardModel(app: app, clockMs: { clock })
        await model.readActivity()
        let session = try #require(model.activity.value?.sessions.first)
        #expect(session.username == "Sam" && session.method == .transcode && session.showsStopMessage)
        #expect(model.activity.value?.libraryWork?.waiting == "playing")
        // Its place moves on while it plays: the report's age, and the time since the list came.
        clock = 4_000
        #expect(session.position(receivedAtMs: model.activityAtMs, nowMs: clock) == 600_000 + 1000 + 3000)
        #expect(DashboardWords.transcodeSummary(try #require(session.transcode))
            == "HEVC 3840×2160 → H.264 1920×1080 · EAC3 5.1 (copy) · h264_videotoolbox · videotoolbox decode · 1.4×")

        await model.stop(session, message: "  Dinner's ready  ")
        #expect(server.stoppedSessions.map(\.id) == ["s-sam"])
        #expect(server.stoppedSessions.first?.message == "Dinner's ready")
        #expect(model.activity.value?.sessions.isEmpty == true)
        #expect(app.shell.toast?.text == DashboardWords.stopped)
    }

    @Test func aPlayerThatShowsNoMessageGetsNone() {
        let item = ItemSummary(id: 1, libraryId: 1, kind: .movie, title: "Heat")
        #expect(!DashboardSession(sessionId: "a", item: item, player: "plex").showsStopMessage)
        #expect(!DashboardSession(sessionId: "a", item: item, player: "cast").showsStopMessage)
        #expect(DashboardSession(sessionId: "a", item: item, player: nil).showsStopMessage)
        // Paused, or never reported: where it is.
        let paused = DashboardSession(sessionId: "a", item: item, positionMs: 5000, state: "paused", ageMs: 9000)
        #expect(paused.position(receivedAtMs: 0, nowMs: 60_000) == 5000)
    }

    @Test func resourcesAskOnlyForTheSamplesSinceTheLast() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = DashboardModel(app: app)
        await model.readResources()
        #expect(model.resources.value?.samples.count == 3)
        #expect(model.resources.value?.chartsNetwork == true)
        await model.readResources()
        let samples = try #require(model.resources.value?.samples)
        #expect(samples.count == 4)
        #expect(server.resourceSinces == [nil, String(samples[2].at)])
        #expect(model.resources.value?.clients?.first?.user == "Sam")
    }

    @Test func aFailingLiveReadSaysSinceWhen() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        var now = 1_764_000_000
        let model = DashboardModel(app: app, nowSeconds: { now })
        await model.readTranscoder()
        #expect(model.stale == nil)
        now += 30
        server.answer(path: "/api/transcoder", status: 500, json: #"{"code":"internal","message":"down"}"#)
        await model.readTranscoder()
        #expect(model.stale?.since == 1_764_000_000)
        #expect(model.transcoder.value?.jobs.count == 1, "what showed stays")
        server.clearAnswer(path: "/api/transcoder")
        await model.readTranscoder()
        #expect(model.stale == nil)
    }

    @Test func cleaningUpSaysWhatItFreed() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = DashboardModel(app: app)
        await model.cleanUp()
        #expect(app.shell.toast?.text == DashboardWords.removed(5, bytes: 4_000_000))
        #expect(model.storage.value?.blobBytes == 9_000_000)
        await model.cleanUp()
        #expect(app.shell.toast?.text == DashboardWords.nothingToClean)
    }

    @Test func theNetworksScaleRoundsUp() {
        #expect(DashboardWords.networkScale([]) == 1_000_000 / 8)
        let busy = ResourceSample(at: 0, netOut: 3_000_000)
        #expect(DashboardWords.networkScale([busy]) == 50_000_000 / 8)
        #expect(DashboardWords.versionLabel("0.1.20", commit: "unknown") == "0.1.20")
        #expect(DashboardWords.versionLabel("0.1.20", commit: "abc") == "0.1.20 (abc)")
    }
}

@MainActor
@Suite struct LibrariesAdminTests {
    @Test func theLibrariesComeInTheSharedOrderWithTheirFolders() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = LibrariesAdminModel(app: app)
        await model.open()
        let libraries = try #require(model.libraries.value)
        #expect(libraries.map(\.name) == ["Movies", "TV Shows", "Music"])
        #expect(libraries.first?.paths == ["/mnt/media/Movies"])
        // The app's own read of the libraries may come after it (Apple TV's rail).
        #expect(server.requests("/api/libraries").contains { $0.query["order"] == "shared" })

        await model.move(from: 2, to: 0)
        #expect(model.libraries.value?.map(\.name) == ["Music", "Movies", "TV Shows"])
        #expect(server.adminLibraryNames == ["Music", "Movies", "TV Shows"])

        await model.scan(libraries[0], force: false)
        #expect(app.shell.toast?.text == LibraryAdmin.scanStarted("Movies"))
        #expect(model.scanning.contains(1))
        server.setScan(library: 1, phase: "done")
        await model.poll()
        #expect(!model.scanning.contains(1))
    }

    @Test func theListOfLibrariesSavedOnTheDeviceHasNoFolders() throws {
        let library = Library(id: 1, name: "Movies", kind: .movies, paths: ["/mnt/media/Movies"])
        let saved = try PleyJSON.encoder.encode(library)
        #expect(!String(decoding: saved, as: UTF8.self).contains("mnt"))
        #expect(try PleyJSON.decoder.decode(Library.self, from: saved).paths.isEmpty)
    }

    @Test func aNewLibraryNeedsAFolderAndIsNamedAfterItsKind() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = LibraryAdminModel(app: app, libraryId: nil)
        model.form?.kind = .shows
        await model.save()
        #expect(model.form?.noFolder == true)
        #expect(server.requests("/api/libraries").filter { $0.method == "POST" }.isEmpty)
        model.addPath("  /mnt/media/Anime ")
        model.addPath("/mnt/media/Anime")
        #expect(model.form?.paths == ["/mnt/media/Anime"])
        await model.save()
        #expect(model.finished)
        #expect(server.adminLibraryNames.last == "TV Shows")
    }

    @Test func anAudiobookLibraryIsAddedAsTheWebAddsIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        #expect(LibraryAdmin.kinds == [.movies, .shows, .mixed, .music, .audiobooks])
        #expect(LibraryAdmin.layoutExample(.audiobooks) == "Author/Book Title/01 - Chapter.mp3")
        let model = LibraryAdminModel(app: app, libraryId: nil)
        model.form?.kind = .audiobooks
        model.addPath("/mnt/media/Audiobooks")
        await model.save()
        #expect(model.finished)
        #expect(server.adminLibraryNames.last == "Audiobooks")
        let list = LibrariesAdminModel(app: app)
        await list.open()
        let added = try #require(list.libraries.value?.last)
        #expect(added.kind == .audiobooks && added.tmdbCollections)
        #expect(LibraryAdmin.kindName(added.kind) == "Audiobooks")
        #expect(LibraryAdmin.count(Library(id: 11, name: "Books", kind: .audiobooks, itemCount: 56)) == "56 books")
        #expect(LibraryAdmin.count(Library(id: 11, name: "Books", kind: .audiobooks, itemCount: 1)) == "1 book")
    }

    @Test func aMixedLibraryIsAddedWithATypeForEachFolder() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        await LibrariesModel(app: app).reload()
        let model = LibraryAdminModel(app: app, libraryId: nil)
        #expect(model.kinds == LibraryAdmin.kinds)
        #expect(!model.warnsOfMixed)
        model.form?.category = .mixed
        // Said as it is chosen; the switch's own words are for a library that is there already.
        #expect(model.warnsOfMixed && !model.offersMixed && !model.mixedForGood)
        #expect(model.form?.holdsFilms == true)
        model.addPath("/mnt/media/Films")
        model.addPath("/mnt/media/Everything")
        model.form?.setFolderKind(.movies, of: "/mnt/media/Films")
        await model.save()
        #expect(model.finished)
        let sent = try #require(server.libraryChanges.last)
        #expect(sent["name"] as? String == "Mixed")
        #expect(sent["kind"] as? String == "shows")
        #expect(sent["paths"] as? [String] == ["/mnt/media/Films", "/mnt/media/Everything"])
        #expect(sent["folder_kinds"] as? [String] == ["movies", "auto"])
        #expect(sent["tmdb_collections"] as? Bool == true)

        // Another type again: no folder types.
        let films = LibraryAdminModel(app: app, libraryId: nil)
        films.form?.category = .mixed
        films.form?.category = .movies
        #expect(!films.warnsOfMixed)
        films.addPath("/mnt/media/More")
        await films.save()
        #expect(server.libraryChanges.last?["kind"] as? String == "movies")
        #expect(server.libraryChanges.last?["folder_kinds"] == nil)
    }

    @Test func aLibraryIsMadeMixedAndStaysSo() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = LibraryAdminModel(app: app, libraryId: 2)
        await model.open()
        #expect(model.offersMixed && !model.savedMixed && !model.changed)
        #expect(!model.mixedForGood && !model.warnsOfMixed)
        model.form?.setMixed(true)
        // Said while it is on and not saved yet.
        #expect(model.changed && model.mixedForGood && model.warnsOfMixed)
        #expect(LibraryAdmin.mixedForGood == "Once saved, this can't be undone.")
        // Its folders keep their type until changed; put back, nothing changed.
        #expect(model.form?.folderKind(of: "/mnt/media/Shows") == .shows)
        model.form?.setMixed(false)
        #expect(!model.changed && !model.mixedForGood && !model.warnsOfMixed)
        model.form?.setMixed(true)
        model.addPath("/mnt/media/More")
        await model.save()
        #expect(model.finished)
        let sent = try #require(server.libraryChanges.last)
        #expect(sent["paths"] as? [String] == ["/mnt/media/Shows", "/mnt/media/More"])
        #expect(sent["folder_kinds"] as? [String] == ["shows", "auto"])
        #expect(sent["kind"] == nil && sent["tmdb_collections"] == nil)

        let again = LibraryAdminModel(app: app, libraryId: 2)
        await again.open()
        #expect(again.savedMixed && again.form?.category == .mixed && !again.changed)
        #expect(!again.mixedForGood && !again.warnsOfMixed)
        again.form?.setFolderKind(.automatic, of: "/mnt/media/Shows")
        #expect(again.changed)
        // Removed and added again, a folder is automatic.
        again.form?.setFolderKind(.movies, of: "/mnt/media/More")
        again.removePath("/mnt/media/More")
        again.addPath("/mnt/media/More")
        #expect(again.form?.sentFolderKinds == [.automatic, .automatic])

        // Music can't be one.
        let music = LibraryAdminModel(app: app, libraryId: 3)
        await music.open()
        #expect(!music.offersMixed)
    }

    @Test func anOlderServerIsNotOfferedMixedLibraries() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        server.answer(path: "/api/libraries", status: 200, json: #"[{"id":1,"name":"Movies","kind":"movies"}]"#)
        server.answer(path: "/api/libraries/1", status: 200,
                      json: #"{"id":1,"name":"Movies","kind":"movies","paths":["/mnt/media/Movies"]}"#)
        await LibrariesModel(app: app).reload()
        #expect(LibraryAdminModel(app: app, libraryId: nil).kinds == [.movies, .shows, .music, .audiobooks])
        let model = LibraryAdminModel(app: app, libraryId: 1)
        await model.open()
        #expect(model.form != nil && !model.offersMixed)
    }

    @Test func turningCollectionsOffAsksFirstAndIsSentOnlyWhenChanged() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = LibraryAdminModel(app: app, libraryId: 1)
        await model.open()
        #expect(model.form?.paths == ["/mnt/media/Movies"])
        #expect(!model.changed && !model.asksFirst)
        model.form?.tmdbCollections = false
        #expect(model.changed && model.asksFirst)
        await model.save()
        #expect(model.finished)
        #expect(app.shell.toast?.text == LibraryAdmin.updated)
    }

    @Test func theFolderPickerWalksTheServersFolders() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = LibraryAdminModel(app: app, libraryId: nil)
        let browser = FolderBrowser(api: { try await model.api() })
        browser.go(nil)
        #expect(await eventually { browser.listing.value?.entries.count == 2 })
        #expect(browser.atRoots && browser.chosen == nil)
        browser.go("/mnt/media")
        #expect(await eventually { browser.chosen == "/mnt/media" })
        #expect(browser.listing.value?.entries.map(\.name) == ["Movies", "Shows"])
        browser.up()
        #expect(await eventually { browser.path == "/mnt" })
    }
}

@MainActor
@Suite struct UsersAdminTests {
    @Test func usersAreListedAndAnAccountsChangesAreSentAsMade() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let list = UsersAdminModel(app: app)
        await list.open()
        #expect(list.users.value?.map(\.name) == ["Alex", "Robin", "Sam", "Kids"])
        #expect(list.selfId == 2)

        let model = UserAdminModel(app: app, userId: 3)
        await model.open()
        let page = try #require(model.page.value)
        #expect(!page.isSelf && !page.otherAdmin)
        #expect(model.devices.value?.count == 1 && model.apps.value?.first?.label == "Pley for Android")

        await model.rename("Samuel")
        #expect(model.page.value?.user.name == "Samuel")
        await model.rename("")
        await model.setLibraries(all: false, ids: [1])
        await model.setLibraries(all: false, ids: [1, 2])
        var limit = AccessChoice(page.user)
        limit.maxAge = 10
        await model.setAgeLimit(limit)
        await model.removePin()
        #expect(server.userChanges.count == 5)
        #expect(server.userChanges[0]["display_name"] as? String == "Samuel")
        #expect(server.userChanges[1]["display_name"] is NSNull)
        #expect(server.userChanges[2]["library_ids"] as? [Int] == [1, 2])
        #expect(server.userChanges[2]["all_libraries"] == nil)
        #expect(server.userChanges[3]["max_age"] as? Int == 10)
        #expect(server.userChanges[4]["pin"] is NSNull)
        #expect(model.page.value?.user.hasPin == false)

        await model.signOutEverywhere()
        #expect(server.signedOutUsers == [3])
        #expect(model.devices.value?.isEmpty == true)
    }

    @Test func aRefusedPasswordStaysToBeChanged() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = UserAdminModel(app: app, userId: 3)
        await model.open()
        #expect(!(await model.setPassword("password1")))
        #expect(app.shell.toast?.style == .error)
        #expect(await model.setPassword("a better one"))
    }

    @Test func anotherAdministratorsAccountIsOnlyRead() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let robin = UserAdminModel(app: app, userId: 1)
        await robin.open()
        #expect(robin.page.value?.otherAdmin == true)
        await robin.rename("Rob")
        await robin.setDisabled(true)
        await robin.delete()
        await robin.signOutEverywhere()
        #expect(server.userChanges.isEmpty && server.signedOutUsers.isEmpty)
        #expect(server.adminUserNames.contains("robin"))

        let mine = UserAdminModel(app: app, userId: 2)
        await mine.open()
        #expect(mine.page.value?.isSelf == true && mine.page.value?.lastAdmin == false)
        // One's own sign-ins stay in the web app's Account: they aren't even read.
        #expect(server.requests("/api/users/2/devices").isEmpty && mine.devices.value?.isEmpty == true)
    }

    @Test func aNewAccountSaysWhatsWrongBeforeItIsSent() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let model = NewUserModel(app: app)
        await model.open()
        await model.create()
        #expect(model.problem == UsersWords.enterUsername)
        model.form.username = "jo"
        model.form.password = "jo"
        await model.create()
        #expect(model.problem == AccessWords.passwordProblem(.tooShort))
        model.form.password = "long enough"
        model.form.access.allLibraries = false
        await model.create()
        #expect(model.problem == UsersWords.pickLibrary)
        model.form.access.libraryIds = [1]
        model.form.access.showLabels = ["Kids"]
        model.form.access.hideLabels = ["kids"]
        await model.create()
        #expect(model.problem == AccessWords.labelsInBoth(["Kids"]))
        model.form.access.hideLabels = []
        #expect(model.form.requests == .ask)
        model.form.kind = .managed
        #expect(model.form.requests == .off)
        await model.create()
        #expect(model.problem == nil)
        #expect(model.created?.username == "jo")
        #expect(server.adminUserNames.last == "jo")
    }
}

@MainActor
@Suite struct InvitationsTests {
    @Test func anInvitationIsMadeListedAndDeleted() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        let new = NewInvitationModel(app: app)
        await new.open()
        new.form.access.allLibraries = false
        await new.create()
        #expect(new.problem == InvitationsWords.pickLibrary)
        new.form.access.libraryIds = [1, 2]
        new.form.uses = 3
        new.form.note = "  for Sam "
        await new.create()
        let made = try #require(new.created)
        #expect(made.note == "for Sam" && made.usesLeft == 3)
        #expect(new.link == "\(server.origin)/invite/\(made.code)")

        let list = InvitationsModel(app: app, clock: { 1_764_000_000 })
        await list.open()
        let shown = try #require(list.invitations.value?.first)
        #expect(InvitationState(shown, now: list.now) == .active)
        #expect(InvitationState(shown, now: 1_764_000_000 + 8 * 86_400) == .expired)
        await list.delete(shown)
        #expect(server.inviteCodes.isEmpty && list.invitations.value?.isEmpty == true)
    }
}

@Suite struct AccessRulesTests {
    private let systems = RatingSystems(region: "US", systems: [
        RatingSystem(country: "US", name: "United States", ratings: [
            SystemRating(name: "G", age: 0), SystemRating(name: "PG", age: 10), SystemRating(name: "PG-13", age: 13)]),
        RatingSystem(country: "CA", name: "Canada", ratings: [
            SystemRating(name: "G", age: 0), SystemRating(name: "PG", age: 10, kind: "film"),
            SystemRating(name: "PG", age: 8, kind: "tv")]),
    ])

    @Test func aNameAtTwoAgesSaysWhichItIsFor() {
        let levels = Access.ageLevels(systems, "CA")
        #expect(levels.map(\.age) == [0, 8, 10])
        #expect(levels.map(\.rating) == ["G", "PG (TV)", "PG (film)"])
        #expect(Access.ageLevels(systems, "age").count == 22)
    }

    @Test func aLimitShowsInItsSystemOrAsAnAge() {
        #expect(Access.shownSystem(systems, nil, 13) == "US")
        // The US has no rating for 8: it shows as an age, never as no limit.
        #expect(Access.shownSystem(systems, nil, 8) == Access.ageSystem)
        var access = AccessChoice()
        access.maxAge = 13
        #expect(Access.limitMode(systems, access) == .rating)
        #expect(AccessWords.limit(access, systems) == AccessWords.upTo("PG-13"))
        let byAge = access.withAge(12)
        #expect(Access.limitMode(systems, byAge) == .age)
        let canadian = access.withSystem(systems, "CA")
        #expect(canadian.maxAge == 10)
        #expect(AccessChoice().with(.rating, systems, birthday: false).maxAge == 0)
    }

    @Test func aBirthdaysLimitGoesUpOnTheFirstOfItsMonth() {
        #expect(Access.birthdayLimit("2016-03", today: (2026, 2)) == 9)
        #expect(Access.birthdayLimit("2016-03", today: (2026, 3)) == 10)
        #expect(Access.birthdayLimit("2000-01", today: (2026, 12)) == nil)
        #expect(Access.parseBirthMonth("2016-13") == nil)
        let born = AccessChoice().withBirthMonth("2016-03", today: (2026, 12))
        #expect(born.maxAge == 10 && Access.limitMode(systems, born) == .birthday)
        #expect(Access.birthYears(nil, today: (2026, 1)).first == 2026)
        #expect(Access.birthYears("1990-05", today: (2026, 1)).last == 1990)
    }

    @Test func labelsMatchAsTheServerMatchesThem() {
        #expect(Access.labelKey("Kids") == "kids")
        #expect(Access.labelKey("École") != "école")
        #expect(Access.adding(" kids ", to: ["Kids"]) == ["Kids"])
        #expect(Access.adding("Horror", to: ["Kids"]) == ["Kids", "Horror"])
        #expect(Access.inBoth(["Kids", "Horror"], ["KIDS"]) == ["Kids"])
    }

    @Test func passwordsAndPinsAreCheckedAsTheServerChecksThem() {
        #expect(Access.passwordProblem("short") == .tooShort)
        #expect(Access.passwordProblem("samantha", username: " Samantha ") == .sameAsUsername)
        #expect(Access.passwordProblem("correct horse") == nil)
        #expect(Access.pinOk("1234") && Access.pinOk("12345678"))
        #expect(!Access.pinOk("123") && !Access.pinOk("12a4") && !Access.pinOk("123456789"))
        #expect(Access.requestsByDefault(managed: false, maxAge: nil) == .ask)
        #expect(Access.requestsByDefault(managed: false, maxAge: 12) == .off)
    }
}
