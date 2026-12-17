import Foundation
import PleyCaps
import PleyData
import PleyModel
import PleyNetwork
@testable import PleyPlayer
import PleyTesting
import Testing

/// A book's parts downloaded, as music takes them.
@MainActor
private final class FakeParts: LocalMedia {
    var parts: [Int: LocalPart] = [:]
    private(set) var played: [(itemId: Int, positionMs: Int)] = []

    func file(_ fileId: Int) -> LocalFile? { nil }
    func detail(_ itemId: Int) async -> ItemDetail? { nil }
    func played(_ itemId: Int, positionMs: Int, durationMs: Int?) { played.append((itemId, positionMs)) }
    func nextAfter(_ itemId: Int) async -> ItemSummary? { nil }
    func part(_ itemId: Int) -> LocalPart? { parts[itemId] }
}

@MainActor
private final class Heard {
    var ms: [Int] = []
}

/// A book on a fixture server: All Melody's three tracks played as its
/// parts (304, 303, 305), the first with `chapters` (three, at first).
@MainActor
private struct BookRig {
    static let chapters = [Chapter(startMs: 0, endMs: 10_000, title: "Opening"),
                           Chapter(startMs: 10_000, endMs: 20_000, title: ""),
                           Chapter(startMs: 20_000, endMs: 552_000, title: "The Rest")]

    let server: FixtureServer
    let output = FakeMusicOutput()
    let reporter = SessionReporter()
    let local = FakeParts()
    let clock = FakeClock()
    /// What `listened` was told, in ms.
    let heard = Heard()
    let music: MusicPlayback
    let book: ItemSummary
    let parts: [ItemSummary]

    init(chapters: [Chapter] = BookRig.chapters) async throws {
        server = FixtureServer()
        try await server.start()
        server.addMusic()
        let api = api(server)
        var book = ItemSummary(id: 900, libraryId: 7, kind: .audiobook, title: "The Book")
        book.authors = ["Ann Leckie", "Someone Else"]
        self.book = book
        parts = try await api.children(302).map { track in
            var part = track
            part.kind = .part
            part.parentId = 900
            part.parentTitle = "The Book"
            return part
        }
        let caps = DeviceCaps(probe: FixedProbe(input: try recordedProbe()))
        let (output, local, first, heard) = (output, local, parts[0].id, heard)
        music = MusicPlayback(environment: MusicEnvironment(
            api: { api }, caps: { await caps.warmUp().report }, clientId: "apple-test-music", reporter: reporter,
            clock: clock, outputs: { output }, random: { _ in 0 },
            chapters: { $0 == first ? chapters : [] }, local: { local },
            listened: { heard.ms.append($0) }))
    }

    func requests() async -> [PlaybackRequest] {
        await reporter.flush()
        return server.playbackRequests.compactMap { try? PleyJSON.decoder.decode(PlaybackRequest.self, from: $0) }
    }

    func reports() async -> [ProgressReport] {
        await reporter.flush()
        return server.progressReports.compactMap { try? PleyJSON.decoder.decode(ProgressReport.self, from: $0.body) }
    }

    /// The `n`th load came, and its sound moves.
    func playing(loads n: Int) async throws {
        try await until("load \(n)") { output.loads.count == n }
        output.emit(.playing(true))
        try await until("it plays") { music.state.playing && !music.state.loading }
    }
}

@MainActor
struct BookPlaybackTests {
    @Test func aBookPlaysItsPartsFromWhereItWasLeftAtItsSpeed() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.setSpeed(1.5)
        rig.music.play(book: rig.book, parts: rig.parts, start: 1, atMs: 5_000)
        try await rig.playing(loads: 1)
        #expect(rig.output.loads[0].startMs == 5_000)
        #expect(await rig.requests().map(\.itemId) == [rig.parts[1].id])
        #expect(await rig.requests().first?.startMs == 5_000)
        #expect(rig.output.speeds.last == 1.5)
        let state = rig.music.state
        #expect(state.isBook && state.speed == 1.5)
        #expect(state.artist == "Ann Leckie and Someone Else")
        #expect(state.album == "The Book")
        // A book's parts play in their order, whatever asks.
        rig.music.setShuffle(true)
        #expect(!rig.music.state.shuffle)
        #expect(rig.music.state.queue.map(\.id) == rig.parts.map(\.id))
        // A speed out of range is held to it.
        rig.music.setSpeed(9)
        #expect(rig.music.bookSpeed == 3)
        #expect(rig.output.speeds.last == 3)
    }

    @Test func musicAfterABookPlaysAsRecorded() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.setSpeed(2)
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        rig.music.play(tracks: rig.parts)
        try await rig.playing(loads: 2)
        #expect(rig.output.speeds.last == 1)
        #expect(!rig.music.state.isBook && rig.music.state.speed == 1)
        #expect(rig.music.state.chapters.isEmpty)
        // The books' speed is kept for the next book.
        #expect(rig.music.bookSpeed == 2)
    }

    @Test func nextAndPreviousGoByChapterThenByPart() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        try await until("the chapters") { rig.music.state.chapters.count == 3 }
        #expect(rig.music.state.chapterIndex(at: 12_000) == 1)
        #expect(rig.music.state.chapterEnd(1) == 20_000)

        rig.output.positionMs = 12_000
        rig.music.next()
        #expect(rig.output.calls.last == "seek 20000")
        // Into a chapter by more than 3 s, Previous goes to its start; by less, to the one before.
        rig.output.positionMs = 25_000
        rig.music.previous()
        #expect(rig.output.calls.last == "seek 20000")
        rig.output.positionMs = 21_000
        rig.music.previous()
        #expect(rig.output.calls.last == "seek 10000")
        rig.music.jumpToChapter(0)
        #expect(rig.output.calls.last == "seek 0")

        // The last chapter's Next is the next part, which has no chapters.
        rig.output.positionMs = 30_000
        rig.music.next()
        try await rig.playing(loads: 2)
        #expect(rig.music.state.track?.id == rig.parts[1].id)
        try await until("no chapters") { rig.music.state.chapters.isEmpty }
        // The first chapter's Previous, early on, is the part before.
        rig.output.positionMs = 1_000
        rig.music.previous()
        try await rig.playing(loads: 3)
        #expect(rig.music.state.track?.id == rig.parts[0].id)
    }

    @Test func nextBeforeTheFirstChapterGoesToIt() async throws {
        // An opening the chapters leave out, before the first one starts.
        let rig = try await BookRig(chapters: [Chapter(startMs: 5_000, endMs: 10_000, title: "One"),
                                               Chapter(startMs: 10_000, endMs: 552_000, title: "Two")])
        defer { rig.server.stop() }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        try await until("the chapters") { rig.music.state.chapters.count == 2 }
        rig.output.positionMs = 2_000
        rig.music.next()
        #expect(rig.output.calls.last == "seek 5000")
        rig.output.positionMs = 6_000
        rig.music.next()
        #expect(rig.output.calls.last == "seek 10000")
    }

    @Test func aRemotesNextAndPreviousByChapterReportWhereItIsNow() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        try await until("the chapters") { rig.music.state.chapters.count == 3 }
        let id = try #require(rig.music.sessionId)
        rig.output.positionMs = 12_000
        rig.music.obey(.next, for: id)
        #expect(rig.output.calls.last == "seek 20000")
        try await until("next's report") { await rig.reports().last?.positionMs == 20_000 }
        rig.output.positionMs = 21_000
        rig.music.obey(.previous, for: id)
        #expect(rig.output.calls.last == "seek 10000")
        try await until("previous's report") { await rig.reports().last?.positionMs == 10_000 }
        // The same part, so the same session, still playing.
        #expect(rig.music.sessionId == id)
        #expect(await rig.reports().last?.state == .playing)
    }

    @Test func crossingIntoTheNextChapterChangesTheState() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        var changes: [MusicState] = []
        rig.music.onChange = { changes.append($0) }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        try await until("the chapters") { rig.music.state.chapters.count == 3 }
        #expect(rig.music.state.chapter == 0)
        // Within a chapter, the time alone moves: the state stays.
        let before = changes.count
        rig.music.timeChanged(5_000, durationMs: 0)
        #expect(changes.count == before)
        // Into the next one, the state follows, and with it the system's Now Playing.
        rig.music.timeChanged(10_500, durationMs: 0)
        #expect(rig.music.state.chapter == 1)
        #expect(changes.count == before + 1 && changes.last?.chapter == 1)
        // A seek to another chapter does too.
        rig.music.seek(toMs: 25_000)
        #expect(rig.music.state.chapter == 2)
    }

    @Test func skipsGoBack15AndForward30WithinThePart() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        rig.output.positionMs = 40_000
        rig.music.skip(seconds: -MusicPlayback.bookBack)
        #expect(rig.output.calls.last == "seek 25000")
        rig.music.skip(seconds: MusicPlayback.bookForward)
        #expect(rig.output.calls.last == "seek 55000")
        rig.output.positionMs = 5_000
        rig.music.skip(seconds: -15)
        #expect(rig.output.calls.last == "seek 0")
        let length = rig.music.state.durationMs
        rig.output.positionMs = length - 10_000
        rig.music.skip(seconds: 30)
        #expect(rig.output.calls.last == "seek \(length)")
    }

    @Test func aDownloadedPartPlaysFromTheDevice() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("pley-part-\(UUID().uuidString).m4a")
        try Data(count: 64).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        rig.local.parts[rig.parts[0].id] = LocalPart(fileId: 3_304, file: LocalFile(url: file), durationMs: 552_000)
        rig.music.play(book: rig.book, parts: rig.parts, atMs: 7_000)
        try await rig.playing(loads: 1)
        #expect(rig.output.loads[0].url == file)
        #expect(rig.output.loads[0].startMs == 7_000)
        #expect(rig.music.session?.local == true)
        #expect(await rig.requests().isEmpty)
        // Where it got to is kept with the download.
        rig.output.positionMs = 9_000
        rig.music.reportProgress()
        #expect(rig.local.played.last?.itemId == rig.parts[0].id)
        #expect(rig.local.played.last?.positionMs == 9_000)
        // The next part, not downloaded, plays from the server.
        rig.output.emit(.ended)
        try await rig.playing(loads: 2)
        #expect(await rig.requests().map(\.itemId) == [rig.parts[1].id])
    }

    @Test func theTimeABookPlaysIsCountedButNotMusics() async throws {
        let rig = try await BookRig()
        defer { rig.server.stop() }
        rig.music.play(book: rig.book, parts: rig.parts)
        try await rig.playing(loads: 1)
        rig.clock.advance(ms: 10_000)
        rig.music.reportProgress()
        #expect(rig.heard.ms == [10_000])
        // Stopping, the time up to then counts; stopped, no more does.
        rig.clock.advance(ms: 2_000)
        rig.output.emit(.playing(false))
        try await until("the stop") { rig.heard.ms.reduce(0, +) == 12_000 }
        rig.clock.advance(ms: 60_000)
        rig.music.reportProgress()
        #expect(rig.heard.ms.reduce(0, +) == 12_000)
        // Music isn't listening to a book.
        rig.music.play(tracks: rig.parts)
        try await rig.playing(loads: 2)
        rig.clock.advance(ms: 10_000)
        rig.music.reportProgress()
        #expect(rig.heard.ms.reduce(0, +) == 12_000)
    }

    @Test func nowPlayingOffersABooksSkipsAndChapters() {
        let commands = NowPlayingCenter.commands(for: .book)
        #expect(commands.isSuperset(of: [.skipForward, .skipBackward, .nextTrack, .previousTrack, .changePosition]))
        #expect(NowPlayingCenter.skips(for: .book) == SkipSeconds(back: 15, forward: 30))
        #expect(NowPlayingCenter.skips(for: .video) == SkipSeconds(back: 10, forward: 10))
        let system = FakeNowPlayingSystem()
        let center = NowPlayingCenter(system: system)
        center.take(.music, info: NowPlayingInfo(title: "Song", kind: .audio)) { _ in }
        // From music to a book, the commands change with the owner.
        center.take(.book, info: NowPlayingInfo(title: "Chapter 1", kind: .audio)) { _ in }
        #expect(system.commands == commands)
    }
}
