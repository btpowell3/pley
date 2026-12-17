import Foundation
@testable import PleyModel
import Testing

/// Settings' Date format and Time format, as every app writes them: every
/// case of packages/tv/test/fixtures/date-format.json.
@Suite("Dates and times")
struct DateFormatTests {
    private struct Tagged: Decodable, CustomTestStringConvertible {
        var tag: String?
        var out: String?
        var testDescription: String { "tag \(tag ?? "nil")" }
    }

    private struct Ordered: Decodable, CustomTestStringConvertible {
        var region: String?
        var out: String
        var testDescription: String { "region \(region ?? "nil")" }
    }

    private struct Written: Decodable, CustomTestStringConvertible {
        var language: String?
        var region: String?
        var date: String
        var format: String?
        var full: String?
        var long: String?
        var short: String?
        var weekday: String?

        var testDescription: String {
            "\(language ?? "en") \(format ?? "auto") \(region.map { "in \($0) " } ?? "")\(date)"
        }

        /// The forms the case lists.
        var forms: [(DateForm, String)] {
            [(DateForm.full, full), (.long, long), (.short, short), (.weekday, weekday)]
                .compactMap { form, out in out.map { (form, $0) } }
        }
    }

    private struct Time: Decodable, CustomTestStringConvertible {
        var language: String?
        var format: String
        var device24: Bool
        var time: String
        var out: String
        var testDescription: String {
            "\(language ?? "en") \(format) on a \(device24 ? 24 : 12)-hour device at \(time)"
        }
    }

    private struct Worded: Decodable, CustomTestStringConvertible {
        var language: String
        var time: String
        var out: String
        var testDescription: String { "\(language) at \(time)" }
    }

    private struct ServerDefault: Decodable, CustomTestStringConvertible {
        var kind: String
        var device: String
        var server: String?
        var out: String
        var testDescription: String { "\(kind): \(device) on a server with \(server ?? "none")" }
    }

    private struct Fixture: Decodable {
        var dateFormats: [String]
        var timeFormats: [String]
        var serverDefault: [ServerDefault]
        var regionOf: [Tagged]
        var englishOrder: [Ordered]
        var dates: [Written]
        var automaticEnglish: [Written]
        var times: [Time]
        var automaticJapanese: [Written]
        var twelveHourWords: [Worded]
    }

    private static let fixture: Fixture = {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/tv/test/fixtures/date-format.json")
        // swiftlint:disable:next force_try
        return try! JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }()

    private static let utc = TimeZone(identifier: "UTC")!

    /// "2026-12-05" at noon UTC; "21:05" on that day.
    private static func moment(_ day: String, _ time: String = "12:00") -> Date {
        let parser = DateFormatter()
        parser.locale = Locale(identifier: "en_US_POSIX")
        parser.timeZone = utc
        parser.dateFormat = "yyyy-MM-dd HH:mm"
        return parser.date(from: "\(day) \(time)")!
    }

    @Test func theChoicesComeInEveryAppsOrder() {
        #expect(DateFormat.allCases.map(\.rawValue) == Self.fixture.dateFormats)
        #expect(TimeFormat.allCases.map(\.rawValue) == Self.fixture.timeFormats)
    }

    @Test(arguments: fixture.serverDefault)
    private func automaticTakesTheServersDefault(_ c: ServerDefault) throws {
        if c.kind == "date" {
            let device = try #require(DateFormat(rawValue: c.device))
            #expect(device.over(.of(c.server)).rawValue == c.out)
            let server = ServerInfo(name: "x", version: "1", dateFormat: c.server).formats
            let both = DateTimeFormats(date: device).over(server)
            #expect(both == DateTimeFormats(date: DateFormat(rawValue: c.out) ?? .ymd))
        } else {
            let device = try #require(TimeFormat(rawValue: c.device))
            #expect(device.over(.of(c.server)).rawValue == c.out)
            let server = ServerInfo(name: "x", version: "1", timeFormat: c.server).formats
            let both = DateTimeFormats(time: device).over(server)
            #expect(both == DateTimeFormats(time: TimeFormat(rawValue: c.out) ?? .hours12))
        }
    }

    @Test(arguments: fixture.regionOf)
    private func theRegionOfALanguageTag(_ c: Tagged) {
        #expect(DateFormats.regionOf(c.tag) == c.out)
    }

    @Test(arguments: fixture.englishOrder)
    private func englishFollowsTheRegion(_ c: Ordered) {
        #expect(DateFormats.englishOrder(c.region).rawValue == c.out)
    }

    @Test(arguments: fixture.dates)
    private func eachFormatWritesTheSameDates(_ c: Written) throws {
        let format = try #require(DateFormat(rawValue: c.format ?? ""))
        let locale = Locale(identifier: c.language ?? "en")
        for (form, out) in c.forms {
            #expect(DateFormats.write(Self.moment(c.date), form, format: format, locale: locale, region: "DE",
                                      zone: Self.utc) == out, "\(form)")
        }
    }

    @Test(arguments: fixture.automaticEnglish)
    private func automaticWritesEnglishInTheRegionsOrder(_ c: Written) {
        for (form, out) in c.forms {
            #expect(DateFormats.write(Self.moment(c.date), form, format: .automatic, locale: Locale(identifier: "en"),
                                      region: c.region, zone: Self.utc) == out, "\(form)")
        }
    }

    @Test(arguments: fixture.times)
    private func theTimeFormatWritesTheSameTimes(_ c: Time) throws {
        let format = try #require(TimeFormat(rawValue: c.format))
        let hours24 = DateFormats.uses24Hours(device24: c.device24, format: format)
        #expect(DateFormats.time(Self.moment("2026-12-05", c.time), hours24: hours24,
                                 locale: Locale(identifier: c.language ?? "en"), zone: Self.utc) == c.out)
    }

    @Test(arguments: fixture.automaticJapanese)
    private func automaticWritesJapaneseWithTheYearFirst(_ c: Written) {
        for (form, out) in c.forms {
            #expect(DateFormats.write(Self.moment(c.date), form, format: .automatic, locale: Locale(identifier: "ja"),
                                      region: "JP", zone: Self.utc) == out, "\(form)")
        }
    }

    /// Chinese and Japanese write the half of the day first, in their own words; Japanese counts its hours from 0.
    @Test(arguments: fixture.twelveHourWords)
    private func aTwelveHourTimeInChineseOrJapaneseHasItsOwnWordsFirst(_ c: Worded) {
        let locale = Locale(identifier: c.language)
        #expect(DateFormats.time(Self.moment("2026-12-05", c.time), hours24: false, locale: locale, zone: Self.utc)
            == c.out)
    }

    @Test func theFixtureIsRead() {
        #expect(Self.fixture.dates.count == 42 && Self.fixture.automaticEnglish.count == 4
            && Self.fixture.times.count == 12 && Self.fixture.serverDefault.count == 9
            && Self.fixture.automaticJapanese.count == 2 && Self.fixture.twelveHourWords.count == 8)
    }

    /// Other languages name the month as a date does, without Spanish's "de".
    @Test func otherLanguagesNameTheMonthAsADateDoes() {
        let day = Self.moment("2026-12-05")
        func dmy(_ language: String, _ form: DateForm) -> String {
            DateFormats.write(day, form, format: .dmy, locale: Locale(identifier: language), region: nil,
                              zone: Self.utc)
        }
        #expect(dmy("pl", .long) == "5 grudnia 2026")
        #expect(dmy("es", .long) == "5 diciembre 2026")
        #expect(dmy("fr", .long) == "5 décembre 2026")
        #expect(dmy("zh-Hans", .full) == "5 12月 2026")
        #expect(dmy("ja", .full) == "5 12月 2026", "Japanese names a month by its number, as Chinese does")
        #expect(dmy("ja", .short) == "5 12月")
        #expect(dmy("ko", .full) == "5 12월 2026", "Korean's month is its number, which stays")
        #expect(dmy("ko", .long) == "5 12월 2026")
        #expect(dmy("fr", .short) == "5 déc.")
        #expect(DateFormats.write(day, .weekday, format: .mdy, locale: Locale(identifier: "fr"), region: nil,
                                  zone: Self.utc) == "sam., déc. 5")
    }

    /// Automatic leaves the other languages as they are, whatever the region.
    @Test func automaticLeavesOtherLanguagesAsTheyAre() {
        let day = Self.moment("2026-12-05")
        let french = Locale(identifier: "fr")
        #expect(DateFormats.write(day, .long, format: .automatic, locale: french, region: "US", zone: Self.utc)
            == "5 décembre 2026")
    }

    /// Japanese's Automatic puts the year first and names the month by its number.
    @Test func automaticWritesJapaneseTheJapaneseWay() {
        let day = Self.moment("2026-12-05")
        func japanese(_ form: DateForm) -> String {
            DateFormats.write(day, form, format: .automatic, locale: Locale(identifier: "ja"), region: "JP",
                              zone: Self.utc)
        }
        #expect(japanese(.full) == "2026年12月5日")
        #expect(japanese(.long) == "2026年12月5日")
        #expect(japanese(.short) == "12月5日")
        #expect(japanese(.weekday) == "12月5日(土)")
    }

    /// German's Automatic names the month and ends the day with a period; its picks are the shared ones.
    @Test func automaticWritesGermanTheGermanWay() {
        let day = Self.moment("2026-12-05")
        func german(_ form: DateForm, _ format: DateFormat = .automatic) -> String {
            DateFormats.write(day, form, format: format, locale: Locale(identifier: "de"), region: "DE",
                              zone: Self.utc)
        }
        #expect(german(.full) == "5. Dez. 2026")
        #expect(german(.long) == "5. Dezember 2026")
        #expect(german(.short) == "5. Dez.")
        #expect(german(.weekday) == "Sa., 5. Dez.")
        #expect(german(.full, .dmy) == "5 Dez. 2026")
        #expect(german(.full, .mdy) == "Dez. 5, 2026")
        #expect(DateFormats.time(Self.moment("2026-12-05", "21:05"), hours24: true, locale: Locale(identifier: "de"),
                                 zone: Self.utc) == "21:05")
    }

    /// Korean's Automatic puts the year first and names the month by its number, the weekday after
    /// the day; its picks are the shared ones.
    @Test func automaticWritesKoreanTheKoreanWay() {
        let day = Self.moment("2026-12-05")
        func korean(_ form: DateForm, _ format: DateFormat = .automatic) -> String {
            DateFormats.write(day, form, format: format, locale: Locale(identifier: "ko"), region: "KR",
                              zone: Self.utc)
        }
        #expect(korean(.full) == "2026년 12월 5일")
        #expect(korean(.long) == "2026년 12월 5일")
        #expect(korean(.short) == "12월 5일")
        #expect(korean(.weekday) == "12월 5일 (토)")
        #expect(korean(.full, .ymd) == "2026-12-05")
        #expect(korean(.weekday, .dmy) == "토 5 12월")
    }

    /// Another language's 12-hour clock keeps its own words; the 24-hour one is the same everywhere.
    @Test func otherLanguagesTellTheTimeInTheirWords() {
        let evening = Self.moment("2026-12-05", "21:05")
        let chinese = DateFormats.time(evening, hours24: false, locale: Locale(identifier: "zh-Hans"), zone: Self.utc)
        #expect(chinese.contains("9:05") && chinese.contains("下午"))
        let japanese = DateFormats.time(evening, hours24: false, locale: Locale(identifier: "ja"), zone: Self.utc)
        #expect(japanese.contains("9:05") && japanese.contains("午後"))
        let korean = DateFormats.time(evening, hours24: false, locale: Locale(identifier: "ko"), zone: Self.utc)
        #expect(korean.contains("9:05") && korean.contains("오후"))
        #expect(DateFormats.time(evening, hours24: true, locale: Locale(identifier: "ko"), zone: Self.utc) == "21:05")
        #expect(DateFormats.time(evening, hours24: true, locale: Locale(identifier: "es"), zone: Self.utc) == "21:05")
    }

    /// Automatic's clock: the device's own where it is in the language
    /// shown, its 24-Hour Time switch included; else the language's own.
    @Test(arguments: [
        ("en-US", false, "fr", true),
        ("fr-FR", false, "fr", false),
        ("fr-FR", true, "fr", true),
        ("de-DE", true, "en", false),
        ("en-GB", false, "en-GB", false),
    ])
    func automaticTellsTheTimeAsTheLanguageShownDoes(_ device: String, _ device24: Bool, _ shown: String,
                                                      _ out: Bool) {
        DateFormats.$device.withValue(.init(region: nil, hours24: device24, language: device)) {
            #expect(DateFormats.automatic24(Locale(identifier: shown)) == out)
        }
    }

    /// The tests' device stands in for this one.
    @Test func theDeviceCanBePinned() {
        DateFormats.$device.withValue(.init(region: "GB", hours24: true)) {
            #expect(DateFormats.deviceRegion == "GB")
            #expect(DateFormats.device24)
        }
    }
}
