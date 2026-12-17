import Foundation

/// How long a profile listened to audiobooks on this device, day by day:
/// Listen's Listening Time (today's) and Listening
/// Streak. The server keeps no such time, so each device counts its own.
public struct ListeningLog: Codable, Equatable, Sendable {
    /// Seconds listened by day, "2026-12-06" in the device's calendar.
    public var seconds: [String: Int]

    /// How many days are kept: enough for any streak worth showing.
    public static let keptDays = 400

    public init(seconds: [String: Int] = [:]) {
        self.seconds = seconds
    }

    /// `ms` more listened at `date`, and days older than `keptDays` let go.
    public mutating func add(ms: Int, at date: Date, calendar: Calendar = .current) {
        guard ms > 0 else { return }
        let key = Self.day(date, calendar)
        // Milliseconds are rounded per report: a tick of 10 s adds 10.
        seconds[key, default: 0] += Int((Double(ms) / 1000).rounded())
        if let oldest = calendar.date(byAdding: .day, value: -Self.keptDays, to: date) {
            let limit = Self.day(oldest, calendar)
            seconds = seconds.filter { $0.key >= limit }
        }
    }

    /// Seconds listened on the day of `now`.
    public func today(_ now: Date, calendar: Calendar = .current) -> Int {
        seconds[Self.day(now, calendar)] ?? 0
    }

    /// Whether anything was heard on the day of `date`.
    public func listened(on date: Date, calendar: Calendar = .current) -> Bool {
        (seconds[Self.day(date, calendar)] ?? 0) > 0
    }

    /// Days in a row with listening, up to today; a streak that ended
    /// yesterday still counts until today is over.
    public func streak(_ now: Date, calendar: Calendar = .current) -> Int {
        var day = calendar.startOfDay(for: now)
        if !listened(on: day, calendar: calendar) {
            guard let yesterday = calendar.date(byAdding: .day, value: -1, to: day) else { return 0 }
            day = yesterday
        }
        var count = 0
        while listened(on: day, calendar: calendar), count <= Self.keptDays {
            count += 1
            guard let before = calendar.date(byAdding: .day, value: -1, to: day) else { break }
            day = before
        }
        return count
    }

    /// The days of `now`'s week, from the calendar's first weekday.
    public static func week(_ now: Date, calendar: Calendar = .current) -> [Date] {
        guard let start = calendar.dateInterval(of: .weekOfYear, for: now)?.start else { return [] }
        return (0..<7).compactMap { calendar.date(byAdding: .day, value: $0, to: start) }
    }

    static func day(_ date: Date, _ calendar: Calendar) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }
}
