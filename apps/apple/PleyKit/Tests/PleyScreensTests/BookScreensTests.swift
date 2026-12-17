import Foundation
import PleyData
import PleyModel
import PleyPlayer
@testable import PleyScreens
import Testing

/// Audiobooks' screens: a book's page, Now Playing's chapter, Listen's
/// Audiobooks side, the downloads' rows and where a book opens.
@MainActor
@Suite struct BookScreensTests {
    private func part(_ id: Int, _ title: String, ms: Int, at position: Int = 0, heard: Bool = false) -> ItemSummary {
        var part = ItemSummary(id: id, libraryId: 7, kind: .part, title: title)
        part.parentId = 900
        part.parentTitle = "Ancillary Justice"
        part.durationMs = ms
        part.userState.positionMs = position
        part.userState.watched = heard
        return part
    }

    private func book(leaves: Int = 3) -> ItemDetail {
        var summary = ItemSummary(id: 900, libraryId: 7, kind: .audiobook, title: "Ancillary Justice")
        summary.year = 2013
        summary.leafCount = leaves
        summary.summary = "  "
        var detail = ItemDetail(summary: summary)
        detail.book = Book(authors: ["Ann Leckie"], narrators: ["Adjoa Andoh"], series: "Imperial Radch",
                           seriesIndex: 1)
        return detail
    }

    @Test func aBooksPageSaysWhoWroteItAndHowFarItIs() {
        let hour = 3_600_000
        let parts = [part(901, "Part 01", ms: hour, heard: true), part(902, "", ms: hour, at: hour / 2),
                     part(903, "Part 03", ms: hour)]
        let page = BookPage(book(), parts: parts, chapters: [], onDeck: parts[1])
        #expect(page.series == "Imperial Radch, book 1")
        #expect(page.writtenBy == "By Ann Leckie")
        #expect(page.readBy == "Read by Adjoa Andoh")
        #expect(page.facts == "2013 · 3h · 3 parts")
        #expect(page.summary == nil)
        #expect(page.started && !page.finished)
        #expect(page.fraction == 0.5)
        #expect(page.progress == "50% heard · 1h 30m left")
        #expect(page.resumesIn == "Part 2 of 3")
        #expect(page.playLabel == "Resume")
        #expect(page.rowsTitle == "Parts")
        #expect(page.rows.map(\.title) == ["Part 01", "Part 2", "Part 03"])
        #expect(page.rows[0].heard && page.rows[0].fraction == 1)
        #expect(page.rows[1].fraction == 0.5 && page.rows[1].duration == "1:00:00")

        let heard = parts.map { p -> ItemSummary in
            var p = p
            p.userState.watched = true
            return p
        }
        let done = BookPage(book(), parts: heard, chapters: [], onDeck: nil)
        #expect(done.finished && done.playLabel == "Listen again" && done.progress.isEmpty && done.fraction == 1)
        let fresh = BookPage(book(), parts: [part(901, "Part 01", ms: hour)], chapters: [], onDeck: nil)
        #expect(fresh.playLabel == "Play" && fresh.resumesIn.isEmpty && fresh.facts == "2013 · 1h")
    }

    @Test func aBookInOneFileListsItsChapters() {
        let chapters = [Chapter(startMs: 0, endMs: 0, title: "Opening Credits"), Chapter(startMs: 60_000, endMs: 0),
                        Chapter(startMs: 1_860_000, endMs: 0, title: "Two")]
        let page = BookPage(book(leaves: 1), parts: [part(901, "Ancillary Justice", ms: 3_600_000)],
                            chapters: chapters, onDeck: nil)
        #expect(page.rowsTitle == "Chapters")
        #expect(page.rows.map(\.title) == ["Opening Credits", "Chapter 2", "Two"])
        #expect(page.rows.map(\.duration) == ["1:00", "30:00", "29:00"])
        #expect(page.rows[1].startMs == 60_000)
        #expect(page.rows[1].spoken == "Chapter 2, 30 minutes")
    }

    @Test func playGoesOnWhereTheProfileIsInTheBook() {
        let parts = [part(901, "1", ms: 100_000, heard: true), part(902, "2", ms: 100_000, at: 40_000),
                     part(903, "3", ms: 100_000)]
        // The server's on-deck part, from where it stopped.
        #expect(BookPage.resumePoint(parts, onDeck: parts[1]) == (1, 40_000))
        // Without it (offline): the part part way through, else the first not heard.
        #expect(BookPage.resumePoint(parts, onDeck: nil) == (1, 40_000))
        var fresh = parts
        fresh[1].userState.positionMs = 0
        #expect(BookPage.resumePoint(fresh, onDeck: nil) == (1, 0))
        // Heard to its end, it starts again.
        let heard = parts.map { p -> ItemSummary in
            var p = p
            p.userState.watched = true
            return p
        }
        #expect(BookPage.resumePoint(heard, onDeck: parts[2]) == (0, 0))
        #expect(BookPage.resumePoint([], onDeck: nil) == (0, 0))
    }

    @Test func nowPlayingShowsTheChapterAndTheBooksTimeLeft() {
        var state = MusicState()
        var bookItem = ItemSummary(id: 900, libraryId: 7, kind: .audiobook, title: "Ancillary Justice")
        bookItem.authors = ["Ann Leckie"]
        state.book = bookItem
        state.queue = [part(901, "One", ms: 3_600_000), part(902, "Two", ms: 1_800_000)]
        state.track = state.queue[0]
        state.index = 0
        state.durationMs = 3_600_000
        state.speed = 1.5
        state.chapters = [Chapter(startMs: 0, endMs: 0, title: "Opening"), Chapter(startMs: 600_000, endMs: 0)]
        let playing = BookPlaying(state, positionMs: 900_000)
        #expect(playing.title == "Chapter 2")
        #expect(playing.place == "Chapter 2 of 2" && playing.count == "2 of 2")
        #expect(playing.startMs == 600_000 && playing.durationMs == 3_000_000)
        // 45 min left in this part and 30 in the next, at 1.5 times: 50 minutes.
        #expect(playing.bookLeft == "50 min left")
        #expect(playing.entriesAreChapters && playing.entries.map(\.current) == [false, true])
        // The last chapter of a part with another after it: Next chapter goes on to that part.
        #expect(playing.hasNext && BookPlaying(state, positionMs: 0).hasNext)
        let window = AppModel.nowPlayingWindow(state, positionMs: 100_000)
        #expect(window.title == "Opening" && window.startMs == 0 && window.durationMs == 600_000)
        let page = NowPlayingModel(state)
        #expect(page.isBook && page.bookId == 900 && page.title == "Ancillary Justice")
        #expect(page.byline == "Ann Leckie · Ancillary Justice")
        #expect(page.upNext.isEmpty)

        state.chapters = []
        let parts = BookPlaying(state, positionMs: 0)
        #expect(parts.title == "One" && parts.place == "Part 1 of 2" && parts.count == "1 of 2")
        #expect(parts.durationMs == 3_600_000)
        #expect(!parts.entriesAreChapters && parts.entries.count == 2)
        #expect(parts.hasNext)
        // The last chapter of the last part: nowhere to go.
        state.index = 1
        state.track = state.queue[1]
        state.chapters = [Chapter(startMs: 0, endMs: 0), Chapter(startMs: 600_000, endMs: 0)]
        #expect(BookPlaying(state, positionMs: 0).hasNext)
        #expect(!BookPlaying(state, positionMs: 900_000).hasNext)
        // The mini player's Next goes by the chapter playing, as Now Playing's does.
        state.chapter = 0
        #expect(NowPlayingModel(state).hasNext)
        state.chapter = 1
        #expect(!NowPlayingModel(state).hasNext)
        state.chapter = nil
        state.chapters = []
        #expect(!BookPlaying(state, positionMs: 0).hasNext)
        #expect(BookWords.speedLabel(1.25) == "1.25×" && BookWords.speedLabel(2) == "2×")
    }

    @Test func aBookOpensItsOwnPageAndLeavesThePickerForListen() {
        let bookItem = ItemSummary(id: 900, libraryId: 7, kind: .audiobook, title: "A")
        #expect(Screen.page(of: bookItem) == .book(900))
        #expect(Screen.page(of: part(901, "1", ms: 1)) == .book(900))
        #expect(ItemModel.elsewhere(ItemDetail(summary: bookItem)) == .book(900))
        #expect(ItemActions.actions(for: bookItem) == [.open])
        #expect(ItemActions.destination(.open, part(901, "1", ms: 1)) == .book(900))
        let libraries = [Library(id: 1, name: "Movies", kind: .movies), Library(id: 7, name: "Books", kind: .audiobooks)]
        #expect(LibraryPicker.entries(libraries: libraries, liveTv: nil).map(\.section) == [.library(1)])
        #expect(LibraryParams.sorts(for: .audiobooks) == [.title, .author, .year, .added])
        #expect(LibraryParams(sort: .author).query.sort == "author")
        #expect(LibraryParams.defaultOrder(.author) == .ascending && LibrarySort.author.title == "Author")
        #expect(LibraryParams.tabs(for: .audiobooks) == [.recommended, .library])
        #expect(LibraryEntry.symbol(.audiobooks) == "book")
        #expect(RowShape.of(Hub(key: "continue_listening", title: "Continue Listening")) == .square)
        #expect(RowShape.of(Hub(key: "continue_watching", title: "Continue Watching")) == .landscape)
        #expect(RowShape.of(Hub(key: "recently_added:7", title: "Recently Added"), libraryKind: .audiobooks) == .square)
    }

    @Test func continueListeningIsTheBooksHeardLastFirstEachOnce() {
        func bookItem(_ id: Int) -> ItemSummary {
            ItemSummary(id: id, libraryId: 7, kind: .audiobook, title: "Book \(id)")
        }
        // Each library's row in the server's order, one library after the other.
        let hubs = [Hub(key: "continue_listening:7", title: "Continue Listening",
                        items: [bookItem(1), bookItem(2), bookItem(3)]),
                    Hub(key: "recently_added:7", title: "Recently Added", items: [bookItem(4)]),
                    Hub(key: "continue_listening:8", title: "Continue Listening", items: [bookItem(5), bookItem(3)])]
        #expect(ListenModel.continueListening(hubs).map(\.id) == [1, 2, 3, 5])
        // Home's row orders every library's books by the part heard last: it wins.
        let home = Hub(key: "continue_listening", title: "Continue Listening",
                       items: [bookItem(5), bookItem(1), bookItem(3), bookItem(2)])
        #expect(ListenModel.continueListening([home] + hubs).map(\.id) == [5, 1, 3, 2])
        #expect(ListenModel.Side.allCases.map(\.title) == ["Music", "Audiobooks"])
    }

    @Test func continueListeningSaysWhatEachBookHasLeft() {
        var bookItem = ItemSummary(id: 900, libraryId: 7, kind: .audiobook, title: "Ancillary Justice")
        bookItem.leafCount = 4
        bookItem.viewedLeafCount = 1
        // Before its parts are read: the share of its parts finished.
        let early = BookCard(bookItem, parts: nil)
        #expect(early.fraction == 0.25 && early.caption.isEmpty)
        let hour = 3_600_000
        let parts = [part(901, "1", ms: hour, heard: true), part(902, "2", ms: hour, at: hour / 2),
                     part(903, "3", ms: hour), part(904, "4", ms: hour)]
        let card = BookCard(bookItem, parts: parts)
        #expect(card.fraction == 0.375)
        #expect(card.caption == "2h 30m left")
        #expect(card.spoken == "Ancillary Justice, 37% heard, 2h 30m left")
    }

    @Test func listeningTimeAndStreakComeFromThisDevicesLog() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
        calendar.firstWeekday = 1
        // Saturday 5 December 2026, at noon.
        let now = try #require(calendar.date(from: DateComponents(year: 2026, month: 12, day: 5, hour: 12)))
        func day(_ back: Int) -> Date { calendar.date(byAdding: .day, value: -back, to: now)! }
        var log = ListeningLog()
        #expect(log.streak(now, calendar: calendar) == 0)
        let empty = ListeningStats(log, now: now, calendar: calendar)
        #expect(empty.today.isEmpty && empty.streak == "0 days")
        #expect(empty.timeSpoken == "Listening Time, Today, No listening yet today")
        // Yesterday and the two days before: a streak of 3 that today hasn't broken yet.
        for back in 1...3 { log.add(ms: 600_000, at: day(back), calendar: calendar) }
        log.add(ms: 600_000, at: day(5), calendar: calendar)
        #expect(log.streak(now, calendar: calendar) == 3)
        log.add(ms: 3_900_000, at: now, calendar: calendar)
        log.add(ms: 400, at: now, calendar: calendar)
        #expect(log.today(now, calendar: calendar) == 3_900)
        #expect(log.streak(now, calendar: calendar) == 4)
        let stats = ListeningStats(log, now: now, calendar: calendar)
        #expect(stats.today == "1h 5m" && stats.streak == "4 days")
        // The week from Sunday: Sunday 29 November to Saturday.
        #expect(stats.week.map(\.letter) == ["S", "M", "T", "W", "T", "F", "S"])
        #expect(stats.week.map(\.listened) == [false, true, false, true, true, true, true])
        #expect(stats.week.last?.today == true && stats.week[1].spoken == "Monday, listened")
        // Days long gone are let go.
        log.add(ms: 1_000, at: calendar.date(byAdding: .day, value: 500, to: now)!, calendar: calendar)
        #expect(log.seconds.count == 1)
    }

    @Test func aBooksPartsAreOneRowInDownloads() {
        func entry(_ id: Int, kind: ItemKind, book: Int? = nil, index: Int? = nil, state: DownloadState = .done,
                   size: Int64 = 100, down: Int64 = 0, added: TimeInterval) -> DownloadEntry {
            DownloadEntry(itemId: id, fileId: id, kind: kind, title: "T\(id)", showId: book,
                          showTitle: book.map { "Book \($0)" }, episodeIndex: index, sizeBytes: size,
                          downloadedBytes: down, state: state, addedAt: Date(timeIntervalSince1970: added))
        }
        let entries = [entry(5, kind: .movie, added: 30),
                       entry(902, kind: .part, book: 900, index: 2, state: .downloading, down: 50, added: 20),
                       entry(901, kind: .part, book: 900, index: 1, added: 20),
                       entry(6, kind: .episode, added: 10)]
        let rows = DownloadRow.rows(entries)
        #expect(rows.map(\.id) == [5, 900, 6])
        let book = rows[1]
        #expect(book.entry.kind == .audiobook && book.title == "Book 900" && book.subtitle == "2 parts")
        #expect(book.parts.map(\.itemId) == [901, 902])
        #expect(book.entry.state == .downloading && book.entry.sizeBytes == 200 && book.entry.downloadedBytes == 150)
        #expect(!book.canPlay)
        let failed = DownloadRow.bookEntry(900, [entries[2], entry(902, kind: .part, book: 900, state: .failed,
                                                                   added: 20)])
        #expect(failed.state == .failed)
    }
}
