import Foundation
import PleyModel
import Testing

/// Audiobooks as docs/API.md gives them to an app that shows them.
@Suite struct AudiobookDecodingTests {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try PleyJSON.decoder.decode(T.self, from: Data(json.utf8))
    }

    @Test func aBookHasItsAuthorsNarratorsAndSeries() throws {
        let book = try decode(ItemDetail.self, """
            {"id": 900, "library_id": 7, "kind": "audiobook", "title": "Ancillary Justice", "sort_title": "ancillary",
             "added_at": 1, "year": 2013, "duration_ms": 72000000, "leaf_count": 3, "viewed_leaf_count": 1,
             "authors": ["Ann Leckie"], "user_state": {"position_ms": 0, "watched": false, "play_count": 0},
             "genres": [], "files": [], "markers": [], "extras": [], "cast": [], "crew": [],
             "book": {"authors": ["Ann Leckie"], "narrators": ["Adjoa Andoh"], "series": "Imperial Radch",
                      "series_index": 1.5, "asin": "B00FO5V7OQ"}}
            """)
        #expect(book.kind == .audiobook)
        #expect(ItemKind.known.contains(.audiobook) && ItemKind.known.contains(.part))
        #expect(book.summary.authors == ["Ann Leckie"])
        #expect(book.book == Book(authors: ["Ann Leckie"], narrators: ["Adjoa Andoh"], series: "Imperial Radch",
                                  seriesIndex: 1.5))
        #expect(Words.cardSubtitle(book.summary) == "Ann Leckie")
        // It goes back as it came, for the offline snapshots.
        let again = try PleyJSON.decoder.decode(ItemDetail.self, from: PleyJSON.encoder.encode(book))
        #expect(again.book == book.book)
        #expect(again.summary.authors == ["Ann Leckie"])
    }

    @Test func aBookWithoutTagsStillDecodes() throws {
        let book = try decode(Book.self, #"{"series": null}"#)
        #expect(book == Book())
        let library = try decode(Library.self, #"{"id": 7, "name": "Books", "kind": "audiobooks", "item_count": 3}"#)
        #expect(library.kind == .audiobooks)
        #expect(Words.libraryCount(library) == "3 audiobooks")
    }

    @Test func namesAreListedAsTheLanguageSaysThem() {
        #expect(Words.names([]) == "")
        #expect(Words.names(["A"]) == "A")
        #expect(Words.names(["A", " ", "B"]) == "A and B")
        #expect(Words.names(["A", "B", "C"]) == "A, B, and C")
    }

    @Test func aPartIsNamedForItsBook() {
        var part = ItemSummary(id: 901, libraryId: 7, kind: .part, title: "Part 01")
        part.parentId = 900
        part.parentTitle = "Ancillary Justice"
        #expect(Words.cardSubtitle(part) == "Ancillary Justice")
        #expect(Words.fullTitle(part) == "Ancillary Justice — Part 01")
    }
}
