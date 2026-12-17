import Foundation
import PleyModel
import PleyNetwork
@testable import PleyPlayer
import PleyTesting
import Testing

/// A show (700) of four 60 s episodes, 71 to 74, in season 1. The test
/// server lists them in order, and "shuffled" backwards. With `seasons`,
/// 71 and 72 are season 7001's and 73 and 74 season 7002's.
@MainActor
private func showRig(playing: Int = 72, queue: PlayQueue? = nil, oldServer: Bool = false,
                     seasons: Bool = false) async throws -> Rig {
    let server = FixtureServer()
    try await server.start()
    for number in 1...4 {
        let id = 70 + number
        var episode = FixtureServer.Playable(itemId: id, fileId: id * 10, title: "Episode \(number)",
                                             durationMs: 60_000)
        episode.episode = (show: "Pley Test Show", season: 1, number: number)
        episode.showId = 700
        if seasons { episode.seasonId = number <= 2 ? 7001 : 7002 }
        episode.next = number < 4 ? id + 1 : nil
        server.addPlayable(episode)
    }
    if oldServer { server.withoutEpisodes() }
    return try Rig(server: server, request: PlayRequest(itemId: playing, queue: queue))
}

@MainActor
private func started(_ rig: Rig, loads: Int = 1) async throws {
    if loads == 1 { rig.controller.start() }
    try await until("the media loaded") { rig.engine.loads.count == loads }
    rig.engine.emit(.ready)
    try await until("it plays") { rig.controller.state.phase == .playing }
}

@Suite("Shuffle, Previous and the queue")
@MainActor
struct ShuffleTests {
    @Test func aQueueMovesBackAndToAPlace() {
        let queue = PlayQueue(kind: .shuffle, id: 700, itemIds: [74, 73, 72], position: 1)
        #expect(queue.previousId == 74 && queue.nextId == 72)
        #expect(queue.moved(to: 0)?.current == 74 && queue.moved(to: 0)?.previousId == nil)
        #expect(queue.moved(to: 3) == nil && queue.moved(to: -1) == nil)
        // A show's episode, by itself or shuffled, has a previous and a next for the remote.
        #expect(PlaybackController.controls(.episode).contains(.previous))
        #expect(PlaybackController.controls(.movie, queue: queue).contains(.previous))
        #expect(!PlaybackController.controls(.movie).contains(.previous))
    }

    @Test func shuffleOnPlaysTheShowsOthersAfterThisOneAndOffGoesOnInOrder() async throws {
        let rig = try await showRig()
        defer { rig.cleanUp() }
        try await started(rig)
        try await until("Shuffle shows") { rig.controller.state.canShuffle }
        #expect(!rig.controller.state.shuffling && rig.controller.state.hasPrevious && rig.controller.state.hasNext)

        rig.controller.toggleShuffle()
        try await until("Shuffle is on") { rig.controller.state.shuffling }
        #expect(rig.controller.state.notice == "Shuffle is now on. Episodes will play in a random order.")
        #expect(rig.server.requests("/api/items/700/episodes").contains { $0.query["shuffle"] == "true" })
        // The queue: this one, then the others as the server shuffled them; listed around what plays.
        let list = try #require(await listed(rig))
        #expect(list.title == "Queue" && list.position == "1 of 4")
        #expect(list.entries.map(\.itemId) == [72, 74, 73, 71])
        #expect(list.entries.first?.current == true && list.entries.first?.detail == "Pley Test Show · S1 E2")
        // Nothing came before it in the shuffle.
        #expect(!rig.controller.state.hasPrevious)

        rig.controller.playNext()
        try await started(rig, loads: 2)
        #expect(rig.controller.state.itemId == 74 && rig.controller.state.shuffling)
        try await until("Previous shows") { rig.controller.state.hasPrevious }
        rig.controller.playPrevious()
        try await started(rig, loads: 3)
        #expect(rig.controller.state.itemId == 72)

        // Off: the next episodes, in order, from this one.
        try await until("Shuffle can go off") { rig.controller.state.canShuffle }
        rig.controller.toggleShuffle()
        #expect(!rig.controller.state.shuffling)
        #expect(rig.controller.state.notice == "Shuffle is now off. Episodes will play in order.")
        rig.controller.playNext()
        try await started(rig, loads: 4)
        #expect(rig.controller.state.itemId == 73)
        await rig.controller.close()
    }

    @Test func shuffleTurnedOnOrOffAtTheEndShowsWhatComesNextNow() async throws {
        let rig = try await showRig()
        defer { rig.cleanUp() }
        try await started(rig)
        try await until("Shuffle shows") { rig.controller.state.canShuffle }
        rig.engine.playing(at: 59_000)
        rig.clock.advance(ms: 500)
        rig.controller.tick()
        rig.engine.emit(.ended)
        try await until("the card") { rig.controller.state.upNext?.itemId == 73 }

        // On: the card is the first of the others as the server shuffled them.
        rig.controller.toggleShuffle()
        try await until("the shuffled card") { rig.controller.state.upNext?.itemId == 74 }
        // Off: the next episode in order again.
        try await until("Shuffle can go off") { rig.controller.state.canShuffle }
        rig.controller.toggleShuffle()
        try await until("the card in order") { rig.controller.state.upNext?.itemId == 73 }
        #expect(rig.engine.loads.count == 1)
        await rig.controller.close()
    }

    @Test func aSeasonsShuffleTurnedOffAndOnShufflesThatSeasonAgain() async throws {
        let queue = PlayQueue(kind: .shuffle, id: 7001, itemIds: [72, 71])
        let rig = try await showRig(playing: 72, queue: queue, seasons: true)
        defer { rig.cleanUp() }
        try await started(rig)
        try await until("Shuffle can go off") { rig.controller.state.canShuffle }
        rig.controller.toggleShuffle()
        #expect(!rig.controller.state.shuffling)
        try await until("Shuffle shows") { rig.controller.state.canShuffle }
        rig.controller.toggleShuffle()
        try await until("Shuffle is on") { rig.controller.state.shuffling }
        // The season's other episode alone, not the show's.
        #expect(rig.server.requests("/api/items/7001/episodes").contains { $0.query["shuffle"] == "true" })
        let list = try #require(await listed(rig))
        #expect(list.entries.map(\.itemId) == [72, 71])
        await rig.controller.close()
    }

    @Test func previousPlaysTheShowsEpisodeBeforeAndSaysWhenThereIsNone() async throws {
        let rig = try await showRig(playing: 72)
        defer { rig.cleanUp() }
        try await started(rig)
        try await until("Previous shows") { rig.controller.state.hasPrevious }
        rig.controller.playPrevious()
        try await started(rig, loads: 2)
        #expect(rig.controller.state.itemId == 71)
        try await until("the show's order") { rig.controller.state.canShuffle }
        #expect(!rig.controller.state.hasPrevious)
        rig.controller.playPrevious()
        #expect(rig.controller.state.notice == "This is the first episode")
        #expect(rig.engine.loads.count == 2)
        await rig.controller.close()
    }

    @Test func aListPickPlaysItAtItsPlaceInTheQueue() async throws {
        let queue = PlayQueue(kind: .shuffle, id: 700, itemIds: [74, 73, 72, 71], position: 0)
        let rig = try await showRig(playing: 74, queue: queue)
        defer { rig.cleanUp() }
        try await started(rig)
        let list = try #require(await listed(rig))
        let third = try #require(list.entries.first { $0.queueIndex == 2 })
        rig.controller.play(third)
        try await started(rig, loads: 2)
        #expect(rig.controller.state.itemId == 72)
        let after = try #require(await listed(rig, playing: 72))
        #expect(after.position == "3 of 4")
        // Those played before are dimmed.
        #expect(after.entries.filter(\.played).map(\.itemId) == [74, 73])
        await rig.controller.close()
    }

    @Test func aServerFromBeforeShufflingOffersNone() async throws {
        let rig = try await showRig(oldServer: true)
        defer { rig.cleanUp() }
        try await started(rig)
        try await Task.sleep(for: .milliseconds(200))
        #expect(!rig.controller.state.canShuffle && !rig.controller.state.hasPrevious)
        #expect(rig.controller.state.hasNext)
        rig.controller.playPrevious()
        #expect(rig.engine.loads.count == 1)
        await rig.controller.close()
    }

    /// The player's list once it is read for the item playing.
    private func listed(_ rig: Rig, playing: Int? = nil) async throws -> EpisodeList? {
        try await until("the list") {
            guard let list = rig.controller.state.episodes else { return false }
            return playing == nil || list.entries.contains { $0.current && $0.itemId == playing }
        }
        return rig.controller.state.episodes
    }
}
