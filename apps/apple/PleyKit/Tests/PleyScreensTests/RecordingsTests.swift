import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
import PleyPlayer
@testable import PleyScreens
import PleyTesting
import Testing

/// The rules every app's Recordings view follows: every case of
/// packages/tv/test/fixtures/recordings.json.
private struct RecordingsFixture: Decodable {
    struct Show: Decodable {
        var group: String
        var title: String
        var count: Int
        var unwatched: Int
        var latest: Int
        var episodes: [Int]
    }

    struct Out: Decodable {
        var recent: [Int]
        var shows: [Show]
        var films: [Int]
        var startMs: [String: Int]
        var empty: Bool
    }

    struct Case: Decodable, CustomTestStringConvertible {
        var name: String
        var recordings: [LiveRecording]
        var out: Out
        var testDescription: String { name }
    }

    struct LiveOut: Decodable {
        var shown: Bool
        var views: [String]
        var opens: String?
    }

    struct Live: Decodable, CustomTestStringConvertible {
        var name: String
        var available: Bool
        var hasRecordings: Bool
        var out: LiveOut
        var testDescription: String { name }
    }

    var recentLimit: Int
    var cases: [Case]
    var live: [Live]

    static let url = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("packages/tv/test/fixtures/recordings.json")

    static let loaded: RecordingsFixture = {
        // swiftlint:disable:next force_try
        try! PleyJSON.decoder.decode(RecordingsFixture.self, from: Data(contentsOf: url))
    }()

    /// The recordings of the fixture's case `name`, as the server answers them.
    static func json(_ name: String) throws -> Data {
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = object?["cases"] as? [[String: Any]] ?? []
        let found = try #require(cases.first { $0["name"] as? String == name })
        return try JSONSerialization.data(withJSONObject: found["recordings"] ?? [])
    }

    static let first = "only what plays: done, with an item; newest first; shows grouped, films apart"
}

@Suite("Recordings' rules, as every app has them")
struct RecordingRulesTests {
    @Test func theRecentLimitIsTheFixtures() {
        #expect(RecordingRules.recentLimit == RecordingsFixture.loaded.recentLimit)
    }

    @Test(arguments: RecordingsFixture.loaded.cases)
    fileprivate func rows(_ c: RecordingsFixture.Case) {
        let rows = RecordingRules.rows(c.recordings)
        #expect(rows.recent.map(\.id) == c.out.recent)
        #expect(rows.films.map(\.id) == c.out.films)
        #expect(rows.shows.map(\.group) == c.out.shows.map(\.group))
        for (show, expected) in zip(rows.shows, c.out.shows) {
            #expect(show.title == expected.title)
            #expect(show.count == expected.count)
            #expect(show.unwatched == expected.unwatched)
            #expect(show.latest.id == expected.latest)
            #expect(show.episodes.map(\.id) == expected.episodes)
        }
        let starts = Dictionary(uniqueKeysWithValues: c.recordings.filter(RecordingRules.plays)
            .map { (String($0.id), RecordingRules.startMs($0)) })
        #expect(starts == c.out.startMs)
        #expect(rows.isEmpty == c.out.empty)
    }

    @Test(arguments: RecordingsFixture.loaded.live)
    fileprivate func liveTv(_ c: RecordingsFixture.Live) {
        #expect(RecordingRules.showsLiveTv(available: c.available, hasRecordings: c.hasRecordings) == c.out.shown)
        #expect(RecordingRules.tabs(available: c.available, hasRecordings: c.hasRecordings).map(\.rawValue)
                    == c.out.views)
        // Whatever view is kept, "kept" is it.
        for kept in LiveViewKind.allCases {
            let opens = RecordingRules.opens(available: c.available, hasRecordings: c.hasRecordings, kept: kept)
            switch c.out.opens {
            case "kept"?: #expect(opens == LiveTab(kept))
            case let other?: #expect(opens?.rawValue == other)
            case nil: #expect(opens == nil)
            }
        }
    }

    @Test func aRecordingPlaysItsItemWhereItWasStoppedUnlessWatched() throws {
        let resumed = LiveRecording(id: 2, itemId: 1002, positionMs: 600_000, watched: false)
        #expect(RecordingRules.request(resumed) == PlayRequest(itemId: 1002, startMs: 600_000))
        let watched = LiveRecording(id: 32, itemId: 1032, positionMs: 5_000, watched: true)
        #expect(RecordingRules.request(watched) == PlayRequest(itemId: 1032, startMs: 0))
        // Under way, or without its item: nothing to play.
        #expect(RecordingRules.request(LiveRecording(id: 5, state: "recording", itemId: nil)) == nil)
        #expect(RecordingRules.request(LiveRecording(id: 8, state: "missing", itemId: 1008)) == nil)
    }

    @Test func aTilesLineIsTheEpisodeTheSubtitleOrTheChannelDayAndTime() {
        let episode = LiveRecording(id: 1, itemId: 1001, title: "Quiz Night", subtitle: "Pilot", season: 1, episode: 1)
        #expect(RecordingRules.line(episode) == "S1 · E1 · Pilot")
        let numbered = LiveRecording(id: 2, itemId: 1002, title: "Quiz Night", season: 1, episode: 2)
        #expect(RecordingRules.line(numbered) == "S1 · E2")
        let subtitled = LiveRecording(id: 3, itemId: 1003, title: "Evening News", subtitle: "Late edition")
        #expect(RecordingRules.line(subtitled) == "Late edition")
        let utc = TimeZone(identifier: "UTC")!
        let plain = LiveRecording(id: 4, itemId: 1004, title: "The Long Film", start: 1_765_000_000,
                                  channelName: "Pley Movies")
        let start = Date(timeIntervalSince1970: 1_765_000_000)
        let day = DateFormats.date(start, .weekday, zone: utc)
        let time = DateFormats.time(start, zone: utc)
        #expect(RecordingRules.line(plain, zone: utc) == "Pley Movies · \(day) · \(time)")
        // Under an episode or a subtitle, its show's page has the channel and the day alone.
        let titled = LiveRecording(id: 7, itemId: 1007, title: "Evening News", subtitle: "Late edition",
                                   start: 1_765_000_000, channelName: "Pley Movies")
        #expect(RecordingRules.aired(titled, zone: utc) == "Pley Movies · \(day)")
        #expect(RecordingRules.aired(plain, zone: utc) == RecordingRules.line(plain, zone: utc))
        // A season without an episode numbers nothing, for VoiceOver either.
        let season = LiveRecording(id: 5, itemId: 1005, title: "Quiz Night", subtitle: "Pilot", season: 2)
        #expect(RecordingRules.line(season) == "Pilot" && RecordingRules.spokenLine(season) == "Pilot")
        let bare = LiveRecording(id: 6, itemId: 1006, title: "Quiz Night", season: 2, start: 1_765_000_000,
                                 channelName: "Pley Movies")
        #expect(RecordingRules.line(bare, zone: utc) == "Pley Movies · \(day) · \(time)")
        #expect(RecordingRules.spokenLine(bare) == RecordingRules.line(bare))
    }

    @Test func tilesShowTheirPictureProgressAndMarks() throws {
        let recording = LiveRecording(id: 2, itemId: 1002, title: "Quiz Night", season: 1, episode: 2,
                                      positionMs: 600_000, durationMs: 1_800_000)
        let tile = Tile(recording: recording)
        #expect(tile.pictures == ["/api/items/1002/images/thumb"])
        #expect(tile.shape == .landscape && tile.title == "Quiz Night" && tile.subtitle == "S1 · E2")
        #expect(abs(tile.progress - 1.0 / 3) < 0.001 && !tile.watched)
        #expect(tile.spokenLabel == "Quiz Night, Season 1 Episode 2")
        var watched = recording
        watched.watched = true
        let done = Tile(recording: watched)
        #expect(done.progress == 0 && done.watched && done.spokenValue == "watched")

        let rows = RecordingRules.rows(RecordingsFixture.loaded.cases[0].recordings)
        let show = Tile(show: rows.shows[0])
        #expect(show.title == "Quiz Night" && show.subtitle == "2 episodes" && show.unwatched == 1)
        #expect(show.pictures == ["/api/items/1002/images/thumb"])
        #expect(!show.watched)
    }

    @Test func recordingsDecodeLeniently() throws {
        let data = Data("""
            [{"id": 9, "state": "done", "item_id": 77, "title": "Late Show", "subtitle": null, "season": null,
              "episode": 4, "start": 1700000000, "stop": 1700001800, "channel_name": "Pley One", "film": false,
              "group": "lateshow", "position_ms": 1000, "watched": false, "duration_ms": 1800000,
              "mine": true, "keep": false, "owners": [{"user_id": 1, "username": "x", "series": false, "keep": true}],
              "something_new": {"a": 1}},
             {"id": 10}]
            """.utf8)
        let list = try PleyJSON.decoder.decode([LiveRecording].self, from: data)
        #expect(list[0] == LiveRecording(id: 9, state: "done", itemId: 77, title: "Late Show", episode: 4,
                                         start: 1_700_000_000, channelName: "Pley One", group: "lateshow",
                                         positionMs: 1000, durationMs: 1_800_000))
        #expect(list[1].state.isEmpty && list[1].itemId == nil && !RecordingRules.plays(list[1]))
    }

    @Test func theSummarySaysWhetherThereAreRecordings() throws {
        let with = try PleyJSON.decoder.decode(LiveSummary.self, from: Data("""
            {"available": false, "allowed": true, "channels": 0, "sources": 0, "recent": [], "can_record": false,
             "has_recordings": true, "why_not_record": "off"}
            """.utf8))
        #expect(with.hasRecordings && !with.available)
        let without = try PleyJSON.decoder.decode(LiveSummary.self, from: Data(#"{"available": true}"#.utf8))
        #expect(!without.hasRecordings)
    }

    @Test func theServerSaysWhenRecordingsChanged() throws {
        let event = ServerEvent.parse(Data(#"{"type": "live_recordings_changed"}"#.utf8))
        #expect(event == .liveRecordingsChanged)
    }
}

/// Live TV on the fixture server, signed in.
@MainActor
private func liveRepository(_ server: FixtureServer) async throws -> LiveTvRepository {
    let store = MemoryTokenStore()
    try await keepSignIn(server, in: store)
    let session = SessionManager(transport: HTTPTransport(userAgent: "pleyApple/9.9.9 (iOS 18.1; iPhone)"),
                                 tokenStore: store, servers: ServerRepository(store: MemoryServerListStore()),
                                 client: .ios)
    _ = try await session.open(origin: server.origin)
    return LiveTvRepository(api: { @Sendable in
        guard let api = await session.api else { throw PleyError.signedOut }
        return api
    })
}

@MainActor
@Suite struct RecordingsScreensTests {
    private func started() async throws -> FixtureServer {
        let server = FixtureServer()
        try await server.start()
        return server
    }

    @Test func liveTVShowsWithRecordingsAloneButTakesNoChannelsFromARemote() {
        let shell = ShellModel(settings: freshSettings(), tv: true)
        shell.setLiveTv(LiveSummary(available: false, allowed: true, hasRecordings: true))
        #expect(shell.showsLiveTv && shell.sections.contains(.liveTv))
        #expect(!shell.hasChannels)
        let entries = LibraryPicker.entries(libraries: [], liveTv: LiveSummary(hasRecordings: true))
        #expect(entries.map(\.section) == [.liveTv] && entries[0].detail == "Recordings")
        shell.setLiveTv(LiveSummary(available: false, allowed: true, hasRecordings: false))
        #expect(!shell.showsLiveTv && !shell.sections.contains(.liveTv))
        shell.setLiveTv(LiveSummary(available: true, allowed: true, channels: 3))
        #expect(shell.showsLiveTv && shell.hasChannels)
    }

    @Test func withRecordingsAloneLiveTVOpensOnThemAndReadsNoChannels() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveLineup(count: 0)
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        let live = try await liveRepository(server)
        let settings = freshSettings()
        settings.keepLiveView(origin: server.origin, profileId: 1, view: "channels")
        let model = LiveTvModel(live: live, settings: settings, origin: server.origin, profileId: 1)
        model.start()
        #expect(await eventually { model.status == .ready && model.recordings.status == .ready })
        #expect(model.tabs == [.recordings] && model.tab == .recordings && model.recordingsOnly)
        #expect(model.pageTitle == "Recordings")
        #expect(model.recordings.rows.recent.map(\.id) == [2, 4, 3, 1])
        // Neither the guide nor the channels can be picked.
        model.show(tab: .guide)
        #expect(model.tab == .recordings)
        try await Task.sleep(for: .milliseconds(200))
        #expect(server.requests("/api/live/groups").isEmpty)
        #expect(server.requests("/api/live/browse").isEmpty)
        #expect(server.requests("/api/live/guide").isEmpty)
        // The kept view is left as it was.
        #expect(settings.liveView(origin: server.origin, profileId: 1).view == "channels")
    }

    @Test func withChannelsTheKeptViewOpensAndRecordingsAreNeverKept() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        let live = try await liveRepository(server)
        let settings = freshSettings()
        settings.keepLiveView(origin: server.origin, profileId: 1, view: "channels")
        let model = LiveTvModel(live: live, settings: settings, origin: server.origin, profileId: 1)
        model.start()
        #expect(await eventually { model.status == .ready && model.paging.pages.total != nil })
        #expect(model.tabs == [.guide, .channels, .recordings])
        #expect(model.tab == .channels && model.view == .channels)
        // Recordings are read only once they show.
        #expect(server.requests("/api/live/recordings").isEmpty)
        model.show(tab: .recordings)
        #expect(model.tab == .recordings && model.view == .channels)
        #expect(await eventually { model.recordings.status == .ready })
        #expect(settings.liveView(origin: server.origin, profileId: 1).view == "channels")
        // Coming back to Live TV opens the kept view.
        let again = LiveTvModel(live: live, settings: settings, origin: server.origin, profileId: 1)
        #expect(again.tab == .channels)
        // The guide is kept as before.
        model.show(tab: .guide)
        #expect(model.tab == .guide && model.view == .guide)
        #expect(settings.liveView(origin: server.origin, profileId: 1).view == "guide")
        #expect(await eventually { !model.programs.isEmpty })
    }

    /// Recording is off by default: no Recordings until there are some, and none once they are gone.
    @Test func theRecordingsViewComesAndGoesWithTheRecordings() async throws {
        let server = try await started()
        defer { server.stop() }
        let live = try await liveRepository(server)
        let settings = freshSettings()
        settings.keepLiveView(origin: server.origin, profileId: 1, view: "channels")
        let model = LiveTvModel(live: live, settings: settings, origin: server.origin, profileId: 1)
        model.start()
        #expect(await eventually { model.status == .ready && model.paging.pages.total != nil })
        #expect(model.tabs == [.guide, .channels] && model.tab == .channels)
        model.show(tab: .recordings)
        #expect(model.tab == .channels)
        // The first recording: its view comes, and what shows stays, not read again.
        let groups = server.requests("/api/live/groups").count
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        model.heard(ServerChange(recordings: true))
        #expect(await eventually { model.tabs == [.guide, .channels, .recordings] })
        #expect(model.tab == .channels)
        model.show(tab: .recordings)
        #expect(await eventually { model.recordings.rows.recent.count == 4 })
        // The last one deleted while it shows: the kept view.
        server.setLiveRecordings([])
        model.heard(ServerChange(recordings: true))
        #expect(await eventually { model.tabs == [.guide, .channels] })
        #expect(model.tab == .channels && model.view == .channels && model.status == .ready)
        #expect(model.pageTitle == model.title)
        #expect(server.requests("/api/live/groups").count == groups)
        #expect(settings.liveView(origin: server.origin, profileId: 1).view == "channels")
    }

    /// Recordings under way or to come only: the view is there, and says nothing plays yet.
    @Test func recordingsThatDontPlayYetKeepTheirEmptyView() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveRecordings(json: try RecordingsFixture.json(
            "nothing plays yet: under way, to come and failed recordings leave every row empty"))
        let model = LiveTvModel(live: try await liveRepository(server), settings: freshSettings(),
                                origin: server.origin, profileId: 1)
        model.start()
        #expect(await eventually { model.tabs == [.guide, .channels, .recordings] })
        model.show(tab: .recordings)
        #expect(await eventually { model.recordings.isEmpty })
        #expect(model.tab == .recordings)
    }

    @Test func liveTVWithoutChannelsFollowsItsRecordings() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveLineup(count: 0)
        let model = LiveTvModel(live: try await liveRepository(server), settings: freshSettings(),
                                origin: server.origin, profileId: 1)
        model.start()
        #expect(await eventually { model.status == .noChannels })
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        model.heard(ServerChange(recordings: true))
        #expect(await eventually { model.status == .ready && model.recordingsOnly && model.tab == .recordings })
        // The last one gone: the page says there are no channels, rather than nothing.
        server.setLiveRecordings([])
        model.heard(ServerChange(recordings: true))
        #expect(await eventually { model.status == .noChannels })
    }

    @Test func choosingARecordingPlaysItsItemWhereItStoppedWithoutItsPage() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveLineup(count: 0)
        // The fixture's items play: recording 2 is item 101 here, stopped at ten minutes.
        server.setLiveRecordings([
            ["id": 2, "state": "done", "item_id": 101, "title": "Quiz Night", "season": 1, "episode": 2,
             "start": 5000, "film": false, "group": "quiznight", "position_ms": 600_000, "watched": false,
             "duration_ms": 1_800_000],
        ])
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Fixture", lastUsed: Date())])
        await app.start()
        #expect(await eventually { app.shell.showsLiveTv })
        let model = app.liveTvModel()
        model.start()
        #expect(await eventually { model.recordings.status == .ready })
        let recording = try #require(model.recordings.rows.recent.first)
        let request = try #require(model.recordings.request(recording))
        #expect(model.recordings.request(itemId: 101) == request)
        await app.play(request)
        #expect(app.player != nil)
        #expect(await eventually { !server.playbackRequests.isEmpty })
        let body = try #require(server.playbackRequests.last)
        let sent = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
        #expect(sent["item_id"] as? Int == 101 && sent["start_ms"] as? Int == 600_000)
        // No page was opened.
        #expect(app.shell.paths.values.allSatisfy { $0.isEmpty })
        await app.closePlayer()
    }

    @Test func aShowsPageListsItsEpisodesNewestFirst() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        let model = RecordingsModel(live: try await liveRepository(server))
        model.start()
        #expect(await eventually { model.status == .ready })
        let show = try #require(model.show("quiznight"))
        #expect(show.title == "Quiz Night" && show.episodes.map(\.id) == [2, 1])
        #expect(show.episodes.map(RecordingRules.startMs) == [600_000, 0])
        #expect(model.show("thelongfilm") == nil)
    }

    /// A show's page closes once the list came without it, never for a list still to come or refused.
    @Test func aShowIsGoneWithItsLastRecording() async throws {
        let server = try await started()
        defer { server.stop() }
        let film: [String: Any] = ["id": 3, "state": "done", "item_id": 1003, "title": "The Long Film", "start": 3000,
                                   "film": true, "group": "thelongfilm"]
        let episode: [String: Any] = ["id": 2, "state": "done", "item_id": 1002, "title": "Quiz Night", "start": 5000,
                                      "film": false, "group": "quiznight"]
        server.setLiveRecordings([episode, film])
        let live = try await liveRepository(server)
        let model = RecordingsModel(live: live)
        #expect(!model.isGone("quiznight"))
        model.start()
        #expect(await eventually { model.status == .ready })
        #expect(!model.isGone("quiznight"))
        server.setLiveRecordings([film])
        model.heard(ServerChange(recordings: true))
        #expect(await eventually { model.isGone("quiznight") })
        #expect(!model.isEmpty)
        server.refuseLiveRecordings(status: 500)
        let failing = RecordingsModel(live: live)
        failing.start()
        #expect(await eventually {
            if case .failed = failing.status { return true }
            return false
        })
        #expect(!failing.isGone("quiznight"))
    }

    @Test func theEventReadsTheRecordingsAndTheSummaryAgain() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveLineup(count: 0)
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Fixture", lastUsed: Date())],
                      tv: true)
        await app.start()
        #expect(await eventually { app.shell.liveTv != nil })
        #expect(!app.shell.showsLiveTv)
        // A recording finished: Live TV shows, with it.
        server.setLiveRecordings(json: try RecordingsFixture.json(RecordingsFixture.first))
        app.serverEvents.heard(.liveRecordingsChanged)
        #expect(await eventually { app.shell.showsLiveTv && app.shell.sections.contains(.liveTv) })
        #expect(app.change?.recordings == true)
        let model = app.liveTvModel()
        model.start()
        #expect(await eventually { model.recordings.rows.recent.count == 4 })
        // Another changed while the view shows: it is read again.
        server.setLiveRecordings(json: try RecordingsFixture.json("the same start: the later id first; a show takes its newest recording's title"))
        app.serverEvents.heard(.liveRecordingsChanged)
        #expect(await eventually { app.change?.recordings == true && app.change?.serial != nil })
        model.heard(app.change)
        #expect(await eventually { model.recordings.rows.recent.map(\.id) == [32, 31] })
    }

    /// Watching a recording changes where it plays from: the server names its item, not the recordings.
    @Test func aRecordingWatchedIsReadAgain() async throws {
        let server = try await started()
        defer { server.stop() }
        server.setLiveLineup(count: 0)
        func recording(at positionMs: Int) -> [String: Any] {
            ["id": 2, "state": "done", "item_id": 1002, "title": "Quiz Night", "season": 1, "episode": 2,
             "start": 5000, "film": false, "group": "quiznight", "position_ms": positionMs, "watched": false,
             "duration_ms": 1_800_000]
        }
        server.setLiveRecordings([recording(at: 0)])
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Fixture", lastUsed: Date())])
        await app.start()
        #expect(await eventually { app.shell.showsLiveTv })
        let model = app.liveTvModel()
        model.start()
        #expect(await eventually { model.recordings.status == .ready })
        #expect(model.recordings.request(itemId: 1002)?.startMs == 0)
        let asked = server.requests("/api/live/recordings").count
        // Another item was watched: nothing here changes.
        app.serverEvents.heard(.userStateChanged(itemIds: [77], children: false))
        #expect(await eventually { app.change?.itemIds.contains(77) == true })
        model.heard(app.change)
        try await Task.sleep(for: .milliseconds(200))
        #expect(server.requests("/api/live/recordings").count == asked)
        // The recording was, here or on another device: it plays from there.
        server.setLiveRecordings([recording(at: 600_000)])
        app.serverEvents.heard(.userStateChanged(itemIds: [1002], children: false))
        #expect(await eventually { app.change?.itemIds.contains(1002) == true })
        model.heard(app.change)
        #expect(await eventually { model.recordings.request(itemId: 1002)?.startMs == 600_000 })
    }

    @Test func aServerWithoutRecordingsHasNone() async throws {
        let server = try await started()
        defer { server.stop() }
        server.refuseLiveRecordings(status: 404)
        let model = RecordingsModel(live: try await liveRepository(server))
        model.start()
        #expect(await eventually { model.status == .ready })
        #expect(model.isEmpty)
    }

    @Test func nothingRecordedYetAndAFailureSaySo() async throws {
        let server = try await started()
        defer { server.stop() }
        // Recordings under way and to come only: nothing plays yet.
        server.setLiveRecordings(json: try RecordingsFixture.json(
            "nothing plays yet: under way, to come and failed recordings leave every row empty"))
        let live = try await liveRepository(server)
        let empty = RecordingsModel(live: live)
        empty.start()
        #expect(await eventually { empty.status == .ready })
        #expect(empty.isEmpty)
        #expect(RecordingWords.empty == "Nothing recorded yet\nPrograms recorded from the guide in Pley's web app show here.")
        server.refuseLiveRecordings(status: 500)
        let failing = RecordingsModel(live: live)
        failing.start()
        #expect(await eventually {
            if case .failed = failing.status { return true }
            return false
        })
        #expect(RecordingWords.didntLoad == "The recordings didn't load")
        // Try again, once the server answers.
        server.refuseLiveRecordings(status: nil)
        failing.reload()
        #expect(await eventually { failing.status == .ready })
    }
}
