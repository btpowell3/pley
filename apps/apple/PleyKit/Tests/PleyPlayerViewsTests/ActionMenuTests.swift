// The Mac player's action menu: AppKit, so these run on the Mac only.
#if os(macOS)
import AppKit
import PleyData
import PleyModel
@testable import PleyPlayer
@testable import PleyPlayerViews
import Testing

@MainActor
@Suite struct ActionMenuTests {
    private func state(quality: String, audio: Int = 2) -> PlayerState {
        var state = PlayerState()
        state.qualities = [MenuChoice(id: MenuChoice.original, label: "Original", detail: "The file as it is",
                                      selected: quality == MenuChoice.original),
                           MenuChoice(id: "720p", label: "720p", detail: "4 Mbps", selected: quality == "720p")]
        state.audio = (1...audio).map { MenuChoice(id: "\($0)", label: "Track \($0)", selected: $0 == 1) }
        return state
    }

    @Test func theMenuIsFilledFromTheStateEachTimeItOpens() throws {
        var now = state(quality: MenuChoice.original)
        let source = ActionMenuSource(state: { now })
        let menu = NSMenu()
        menu.delegate = source

        source.menuNeedsUpdate(menu)
        #expect(menu.items.map(\.title) == ["Quality", "Audio", "Speed", "Details"])
        var quality = try #require(menu.items.first?.submenu)
        #expect(quality.items.map(\.state) == [.on, .off])
        #expect(quality.items.map(\.subtitle) == ["The file as it is", "4 Mbps"])

        // The state moves on while it plays; the menu is made again only as it opens.
        now = state(quality: "720p", audio: 1)
        #expect(menu.items.map(\.title) == ["Quality", "Audio", "Speed", "Details"])
        source.menuNeedsUpdate(menu)
        #expect(menu.items.map(\.title) == ["Quality", "Speed", "Details"])
        quality = try #require(menu.items.first?.submenu)
        #expect(quality.items.map(\.state) == [.off, .on])
    }

    @Test func theEpisodesComeFirstWithPreviousNextShuffleAndTheList() throws {
        var now = state(quality: MenuChoice.original, audio: 1)
        #expect(PlayerMenus.actionItems(now, controller: nil).first?.title == "Quality")
        now.hasPrevious = true
        now.hasNext = true
        now.canShuffle = true
        now.shuffling = true
        let titles = ["Movie 1", "Movie 2", "Movie 3"]
        now.episodes = EpisodeList(title: "Queue", position: "2 of 3", entries: titles.indices.map { index in
            EpisodeEntry(ItemSummary(id: 51 + index, libraryId: 1, kind: .movie, title: titles[index]),
                         queueIndex: index, current: index == 1, played: index == 0)
        })
        let items = PlayerMenus.actionItems(now, controller: nil)
        #expect(items.map(\.title) == ["Queue", "Quality", "Speed", "Details"])
        let episodes = try #require(items.first?.submenu)
        #expect(episodes.items.map(\.title) == ["Previous", "Next", "Shuffle", "", "2 of 3"] + titles)
        #expect(episodes.items[2].state == .on)
        let entries = Array(episodes.items.suffix(3))
        #expect(entries.map(\.state) == [.off, .on, .off])
        // The one the queue played is dimmed.
        #expect(entries.map(\.isEnabled) == [false, true, true])
        #expect(entries.first?.action == nil)

        // Without a list, a show's episode by itself: the moves alone.
        now.episodes = nil
        now.shuffling = false
        let alone = try #require(PlayerMenus.actionItems(now, controller: nil).first)
        #expect(alone.title == "Episodes")
        #expect(alone.submenu?.items.map(\.title) == ["Previous", "Next", "Shuffle"])
        #expect(alone.submenu?.items.last?.state == .off)
    }

    @Test func speedAndFindSubtitlesAreInTheMenu() throws {
        var now = state(quality: MenuChoice.original)
        now.speed = 1.5
        now.subtitles = [MenuChoice(id: MenuChoice.off, label: "Off", selected: true)]
        now.canFindSubtitles = true
        let items = PlayerMenus.actionItems(now, controller: nil, findSubtitles: {})
        let subtitles = try #require(items.first { $0.title == "Subtitles" }?.submenu)
        #expect(subtitles.items.last?.title == "Find Subtitles…")
        let speed = try #require(items.first { $0.title == "Speed" })
        #expect(speed.subtitle == "1.5×")
        #expect(speed.submenu?.items.filter { $0.state == .on }.map(\.title) == ["1.5×"])
        // Without a window to open the search, it isn't offered.
        let without = PlayerMenus.actionItems(now, controller: nil)
        #expect(without.first { $0.title == "Subtitles" }?.submenu?.items.map(\.title) == ["Off"])
    }

    @Test func theStyleFollowsTheSubtitlesWhileTextShows() throws {
        var now = state(quality: MenuChoice.original)
        now.subtitles = [MenuChoice(id: MenuChoice.off, label: "Off"), MenuChoice(id: "2", label: "English",
                                                                                   selected: true)]
        #expect(!PlayerMenus.actionItems(now, controller: nil).contains { $0.title == "Subtitle Style" })
        now.textSubtitles = true
        now.subtitleStyle = SubtitleOverrides(background: .darkBox)
        let items = PlayerMenus.actionItems(now, controller: nil)
        let titles = items.map(\.title)
        #expect(titles.firstIndex(of: "Subtitle Style") == titles.firstIndex(of: "Subtitles").map { $0 + 1 })
        let style = try #require(items.first { $0.title == "Subtitle Style" }?.submenu)
        #expect(style.items.map(\.title) == ["Size", "Background", "Font", "Position"])
        let background = try #require(style.items.first { $0.title == "Background" })
        #expect(background.subtitle == "Dark box")
        #expect(background.submenu?.items.filter { $0.state == .on }.map(\.title) == ["Dark box"])
    }

    @Test func withoutAStateTheMenuIsEmpty() {
        let source = ActionMenuSource(state: { nil })
        let menu = NSMenu()
        menu.addItem(NSMenuItem(title: "Left over", action: nil, keyEquivalent: ""))
        source.menuNeedsUpdate(menu)
        #expect(menu.items.isEmpty)
    }

    @Test func thePlayerViewSetsItsMenuOnce() {
        let view = PleyPlayerView()
        view.addActionMenu()
        let menu = view.actionPopUpButtonMenu
        #expect(menu?.delegate === view.actionMenuSource)
        // Its items wait for the menu to open; opening it again fills the same menu.
        #expect(menu?.items.isEmpty == true)
        view.actionMenuSource.state = { self.state(quality: "720p") }
        if let menu { view.actionMenuSource.menuNeedsUpdate(menu) }
        #expect(view.actionPopUpButtonMenu === menu)
        #expect(menu?.items.first?.title == "Quality")
    }
}
#endif
