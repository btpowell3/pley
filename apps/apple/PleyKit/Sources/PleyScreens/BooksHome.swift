import Foundation
import PleyData
import PleyModel

/// A book in Listen's Continue Listening: its cover, a ring of how far the profile is, and the time left under it.
public struct BookCard: Identifiable, Hashable, Sendable {
    public let tile: Tile
    /// How much is heard, 0 to 1.
    public let fraction: Double
    /// "3h 12m left"; empty until its parts are read.
    public let caption: String
    /// "Ancillary Justice, 37% heard, 3h 12m left": what VoiceOver reads.
    public let spoken: String

    public var id: Int { tile.id }

    /// `book`, with its `parts` when they were read; without them, the
    /// share of its parts finished.
    public init(_ book: ItemSummary, parts: [ItemSummary]?) {
        tile = Tile(book, shape: .square)
        if let parts, !parts.isEmpty {
            let total = book.durationMs ?? parts.reduce(0) { $0 + ($1.durationMs ?? 0) }
            let heard = parts.reduce(0) { $0 + ($1.userState.watched ? ($1.durationMs ?? 0) : $1.userState.positionMs) }
            fraction = total > 0 ? min(max(Double(heard) / Double(total), 0), 1) : 0
            caption = Words.timeLeft(positionMs: heard, durationMs: total)
        } else {
            let count = book.leafCount ?? 0
            fraction = count > 0 ? min(Double(book.viewedLeafCount ?? 0) / Double(count), 1) : 0
            caption = ""
        }
        spoken = [book.title, BookWords.heard(fraction), caption].filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

/// Listen's Listening Time and Listening Streak, from the profile's
/// listening on this device (`ListeningLog`).
public struct ListeningStats: Equatable, Sendable {
    /// One day of this week's row of dots.
    public struct Day: Equatable, Sendable, Identifiable {
        /// "M": the day's very short name.
        public let letter: String
        public let listened: Bool
        public let today: Bool
        /// "Monday, listened".
        public let spoken: String
        public let id: Int
    }

    /// "1h 5m", "12 min"; empty when nothing was heard today.
    public let today: String
    public let todaySeconds: Int
    /// "7 days".
    public let streak: String
    public let streakDays: Int
    public let week: [Day]

    public static var timeTitle: String { localized("Listening Time") }
    public static var todayLabel: String { localized("Today") }
    public static var nothingYet: String { localized("No listening yet today") }
    public static var streakTitle: String { localized("Listening Streak") }

    public init(_ log: ListeningLog, now: Date, calendar base: Calendar = .current) {
        var calendar = base
        calendar.locale = ShownLanguage.locale
        let seconds = log.today(now, calendar: calendar)
        todaySeconds = seconds
        today = seconds > 0 ? Words.runtime(ms: seconds * 1000) : ""
        streakDays = log.streak(now, calendar: calendar)
        streak = localized("\(streakDays) days")
        let letters = calendar.veryShortStandaloneWeekdaySymbols
        let names = calendar.standaloneWeekdaySymbols
        week = ListeningLog.week(now, calendar: calendar).enumerated().map { n, day in
            let weekday = calendar.component(.weekday, from: day) - 1
            let listened = log.listened(on: day, calendar: calendar)
            let name = names.indices.contains(weekday) ? names[weekday] : ""
            return Day(letter: letters.indices.contains(weekday) ? letters[weekday] : "", listened: listened,
                       today: calendar.isDate(day, inSameDayAs: now),
                       spoken: listened ? localized("\(name), listened") : localized("\(name), not listened"), id: n)
        }
    }

    /// "Listening Time, today, 1 hour 5 minutes": the card as VoiceOver reads it.
    public var timeSpoken: String {
        [Self.timeTitle, Self.todayLabel, todaySeconds > 0 ? Words.spokenDuration(ms: todaySeconds * 1000) : Self.nothingYet]
            .joined(separator: ", ")
    }
}
