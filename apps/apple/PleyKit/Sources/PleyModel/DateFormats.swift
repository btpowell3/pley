import Foundation
import os

/// How dates are written, apart from the language (Settings → Date format):
/// Automatic, as the language shown writes them (English in the region's
/// order), or one way whatever the language. Every app offers these, in
/// this order (packages/tv/test/fixtures/date-format.json).
public enum DateFormat: String, CaseIterable, Hashable, Sendable, Identifiable {
    case automatic = "auto"
    /// "5 Dec 2026"
    case dmy
    /// "Dec 5, 2026"
    case mdy
    /// "05.12.2026"
    case dmyDots = "dmy-dots"
    /// "05/12/2026"
    case dmySlashes = "dmy-slashes"
    /// "12/05/2026"
    case mdySlashes = "mdy-slashes"
    /// "2026-12-05"
    case ymd

    public var id: String { rawValue }

    /// The format a server names (`date_format` in `GET /api/server`);
    /// Automatic for none and for one this Pley doesn't know.
    public static func of(_ code: String?) -> DateFormat {
        code.flatMap(DateFormat.init(rawValue:)) ?? .automatic
    }

    /// The format written with: this one, the device's, unless it is
    /// Automatic, which takes the server's default.
    public func over(_ server: DateFormat) -> DateFormat {
        self == .automatic ? server : self
    }
}

/// A 24- or 12-hour clock, apart from the device's (Settings → Time
/// format): Automatic follows the device's own where the device is in the
/// language shown, else the language's (`DateFormats.automatic24`).
public enum TimeFormat: String, CaseIterable, Hashable, Sendable, Identifiable {
    case automatic = "auto"
    /// "21:05"
    case hours24 = "24"
    /// "9:05 PM"
    case hours12 = "12"

    public var id: String { rawValue }

    /// The format a server names (`time_format` in `GET /api/server`);
    /// Automatic for none and for one this Pley doesn't know.
    public static func of(_ code: String?) -> TimeFormat {
        code.flatMap(TimeFormat.init(rawValue:)) ?? .automatic
    }

    /// The format written with: this one, the device's, unless it is
    /// Automatic, which takes the server's default.
    public func over(_ server: TimeFormat) -> TimeFormat {
        self == .automatic ? server : self
    }
}

/// How much of a date is written: `full` with the year ("5 Dec 2026"),
/// `long` with the month's whole name ("5 December 2026"), `short` without
/// the year ("5 Dec"), `weekday` with the day of the week and no year
/// ("Sat 5 Dec").
public enum DateForm: Sendable {
    case full, long, short, weekday
}

/// A Date format and a Time format: the ones picked on this device, or the
/// server's default, an administrator's choice for every device.
public struct DateTimeFormats: Hashable, Sendable {
    public var date: DateFormat
    public var time: TimeFormat

    public init(date: DateFormat = .automatic, time: TimeFormat = .automatic) {
        self.date = date
        self.time = time
    }

    /// The formats written with: each of these, the device's, unless it is
    /// Automatic, which takes the server's default.
    public func over(_ server: DateTimeFormats) -> DateTimeFormats {
        DateTimeFormats(date: date.over(server.date), time: time.over(server.time))
    }
}

/// Dates and times as Settings' Date format and Time format write them,
/// the same way as every app (docs/TV_PLATFORMS.md, "Dates and times"). One
/// for the whole process, read from any thread, as `ShownLanguage` is.
///
/// Automatic takes the server's default where an administrator set one.
/// Else it writes a date as the language shown does, except English,
/// whose order is the region's: month first in the United States and the
/// few regions that write it so, day first everywhere else. Its words
/// (month and weekday names) are always the language shown's.
public enum DateFormats {
    /// The formats picked on this device, and the open server's default.
    private struct Formats: Equatable {
        var picked = DateTimeFormats()
        var server = DateTimeFormats()
    }

    private static let state = OSAllocatedUnfairLock(initialState: Formats())

    /// The formats picked.
    public static var shown: DateTimeFormats { state.withLock { $0.picked } }

    /// The open server's default, which Automatic takes.
    public static var serverDefault: DateTimeFormats { state.withLock { $0.server } }

    /// The formats written with: the ones picked, the server's default for Automatic.
    public static var written: DateTimeFormats { state.withLock { $0.picked.over($0.server) } }

    /// Writes dates and times with `formats` from now on, Automatic with
    /// the `server`'s default; whether that changed anything.
    @discardableResult
    public static func show(_ formats: DateTimeFormats, server: DateTimeFormats = DateTimeFormats()) -> Bool {
        let formats = Formats(picked: formats, server: server)
        return state.withLock { state in
            guard state != formats else { return false }
            state = formats
            return true
        }
    }

    /// What stands for the device in the tests: its region, whether its
    /// clock has 24 hours, and its first language (`nil`: none Pley has).
    package struct Device: Sendable {
        package var region: String?
        package var hours24: Bool
        package var language: String?

        package init(region: String?, hours24: Bool, language: String? = nil) {
            self.region = region
            self.hours24 = hours24
            self.language = language
        }
    }

    /// The tests' device, in place of this one's (`$device.withValue`).
    @TaskLocal package static var device: Device?

    /// The regions that write the month before the day in English (CLDR's
    /// en-US, en-CA, en-PH and the US's territories).
    private static let monthFirst: Set<String> = ["US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH",
                                                  "PW"]

    /// The device's region: its region setting, else the region of its first language.
    public static var deviceRegion: String? {
        if let device { return device.region }
        return Locale.autoupdatingCurrent.region?.identifier ?? regionOf(Locale.preferredLanguages.first)
    }

    /// Whether the device tells the time in 24 hours. The system's own
    /// locale carries the 24-Hour Time switch, which a locale made from the
    /// language's tag loses, so its hour pattern says.
    public static var device24: Bool {
        if let device { return device.hours24 }
        return hours24(.autoupdatingCurrent)
    }

    /// Automatic's clock in `locale`: the device's own (its 24-Hour Time
    /// switch) where the device is in the language shown; else the
    /// language's own, so French on an English device with 12 hours keeps
    /// "18:00", and English on a German one writes "6:00 PM".
    public static func automatic24(_ locale: Locale = ShownLanguage.locale) -> Bool {
        let deviceLanguage = device.map(\.language) ?? Locale.preferredLanguages.first
        if let shown = Language.of(locale.identifier), Language.of(deviceLanguage) == shown { return device24 }
        return hours24(locale)
    }

    /// Whether `locale`'s own hour pattern has no AM or PM.
    private static func hours24(_ locale: Locale) -> Bool {
        !(DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: locale) ?? "").contains("a")
    }

    /// The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW" → "DE", "GB", "TW"), if it has one.
    public static func regionOf(_ tag: String?) -> String? {
        var tag = (tag ?? "").trimmingCharacters(in: .whitespaces)
        // "fr_FR.UTF-8": the encoding isn't part of it.
        if let dot = tag.firstIndex(of: ".") { tag = String(tag[..<dot]) }
        let parts = tag.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "-" || $0 == "_" })
        for part in parts.dropFirst() {
            let letters = part.count == 2 && part.allSatisfy { $0.isASCII && $0.isLetter }
            let digits = part.count == 3 && part.allSatisfy { $0.isASCII && $0.isNumber }
            if letters || digits { return part.uppercased() }
        }
        return nil
    }

    /// English's order in a region: `mdy` in the United States and the
    /// regions that write it so (and with none), else `dmy`.
    public static func englishOrder(_ region: String?) -> DateFormat {
        guard let region, !region.isEmpty else { return .mdy }
        return monthFirst.contains(region.uppercased()) ? .mdy : .dmy
    }

    /// Whether times are written on a 24-hour clock: the format picked, else Automatic's (`automatic24`).
    public static func uses24Hours(device24: Bool, format: TimeFormat) -> Bool {
        format == .automatic ? device24 : format == .hours24
    }

    // MARK: Writing

    /// `date` as the Date format picked writes it, in the language shown,
    /// on the calendar of `zone` (UTC for a day the server sends as
    /// "2026-12-05").
    public static func date(_ date: Date, _ form: DateForm, locale: Locale = ShownLanguage.locale,
                            zone: TimeZone = .current) -> String {
        write(date, form, format: written.date, locale: locale, region: deviceRegion, zone: zone)
    }

    /// A time of day as the Time format picked writes it, in the language shown.
    public static func time(_ date: Date, locale: Locale = ShownLanguage.locale, zone: TimeZone = .current) -> String {
        time(date, hours24: uses24Hours(device24: automatic24(locale), format: written.time), locale: locale,
             zone: zone)
    }

    /// A time of day: "21:05" on a 24-hour clock, "9:05 PM" on a 12-hour
    /// one; another language's 12-hour clock in its own words ("下午9:05").
    public static func time(_ date: Date, hours24: Bool, locale: Locale = Locale(identifier: "en"),
                            zone: TimeZone = .current) -> String {
        let parts = calendar(zone).dateComponents([.hour, .minute], from: date)
        let hour = parts.hour ?? 0, minute = parts.minute ?? 0
        if hours24 { return "\(pad2(hour)):\(pad2(minute))" }
        let language = Language.of(locale.identifier)
        guard language == .english else {
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.timeZone = zone
            switch language {
            // Chinese and Japanese put the locale's AM or PM word first, as every Pley app does:
            // the "hmm" template gives Chinese a flexible period ("晚上9:05"), not "下午9:05".
            // Japanese counts its hours from 0 ("午後0:00").
            case .simplifiedChinese, .traditionalChinese: formatter.dateFormat = "ah:mm"
            case .japanese: formatter.dateFormat = "aK:mm"
            default: formatter.setLocalizedDateFormatFromTemplate("hmm")
            }
            return formatter.string(from: date)
        }
        let hour12 = hour % 12 == 0 ? 12 : hour % 12
        return "\(hour12):\(pad2(minute)) \(hour < 12 ? "AM" : "PM")"
    }

    /// `date` as `format` writes it in `locale`'s language, English
    /// Automatic in `region`'s order.
    public static func write(_ date: Date, _ form: DateForm, format: DateFormat, locale: Locale, region: String?,
                             zone: TimeZone = .current) -> String {
        let english = Language.of(locale.identifier) == .english
        let style = format == .automatic && english ? englishOrder(region) : format
        if style == .automatic { return automatic(date, form, locale: locale, zone: zone) }
        let words = english ? DateWords.english(zone: zone) : DateWords.local(locale, zone: zone)
        return written(style, date, form, words: words, zone: zone)
    }

    /// A choice of the Date format: today's date as it writes it, Automatic
    /// with what it writes here (the server's default when it has one).
    public static func label(_ format: DateFormat, today: Date = Date()) -> String {
        let example = write(today, .full, format: format.over(serverDefault.date), locale: ShownLanguage.locale,
                            region: deviceRegion)
        return format == .automatic ? localized("Automatic (\(example))") : example
    }

    /// A choice of the Time format, with the time now as it writes it:
    /// "24-hour (21:05)"; Automatic's is the server's default when it has one.
    public static func label(_ format: TimeFormat, now: Date = Date()) -> String {
        let locale = ShownLanguage.locale
        let example = time(now, hours24: uses24Hours(device24: automatic24(locale),
                                                     format: format.over(serverDefault.time)), locale: locale)
        switch format {
        case .automatic: return localized("Automatic (\(example))")
        case .hours24: return localized("24-hour (\(example))")
        case .hours12: return localized("12-hour (\(example))")
        }
    }

    /// The language's own way, the month by its name: German's "5. Dez. 2026", where its medium style is all numbers.
    /// German's weekday is written as every app writes it, "Sa., 5. Dez.", where its template has no comma.
    private static func automatic(_ date: Date, _ form: DateForm, locale: Locale, zone: TimeZone) -> String {
        let formatter = DateFormatter()
        formatter.locale = locale
        formatter.timeZone = zone
        switch form {
        case .full: formatter.setLocalizedDateFormatFromTemplate("yMMMd")
        case .long: formatter.dateStyle = .long
        case .short: formatter.setLocalizedDateFormatFromTemplate("MMMd")
        case .weekday where locale.language.languageCode == .german: formatter.dateFormat = "EEE, d. MMM"
        case .weekday: formatter.setLocalizedDateFormatFromTemplate("EEEMMMd")
        }
        return formatter.string(from: date)
    }

    /// The words a date is written with: the month's name (short or whole) and the weekday's short name.
    private struct DateWords {
        let month: (_ date: Date, _ long: Bool) -> String
        let weekday: (_ date: Date) -> String

        private static let months = ["January", "February", "March", "April", "May", "June", "July", "August",
                                     "September", "October", "November", "December"]
        private static let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]

        static func english(zone: TimeZone) -> DateWords {
            let calendar = DateFormats.calendar(zone)
            return DateWords(month: { date, long in
                let name = months[calendar.component(.month, from: date) - 1]
                return long ? name : String(name.prefix(3))
            }, weekday: { days[calendar.component(.weekday, from: $0) - 1] })
        }

        /// The other languages' names, from the locale. A month's name is
        /// the day and month written together, without the day: that keeps
        /// Polish's "grudnia", the month's name as a date says it, where
        /// the month alone is "grudzień". Chinese, Japanese and Korean name a
        /// month by its number ("12月", "12월"), which the digits' filter
        /// would lose, so theirs is written whole.
        static func local(_ locale: Locale, zone: TimeZone) -> DateWords {
            let calendar = DateFormats.calendar(zone)
            let monthMark: String? = switch Language.of(locale.identifier) {
            case .simplifiedChinese, .traditionalChinese, .japanese: "月"
            case .korean: "월"
            default: nil
            }
            func formatter(_ pattern: String) -> DateFormatter {
                let formatter = DateFormatter()
                formatter.locale = locale
                formatter.timeZone = zone
                formatter.calendar = calendar
                formatter.dateFormat = pattern
                return formatter
            }
            return DateWords(month: { date, long in
                if let monthMark { return "\(calendar.component(.month, from: date))\(monthMark)" }
                var name = Substring(formatter(long ? "d MMMM" : "d MMM").string(from: date).filter { !$0.isNumber })
                // Around the name: spaces and commas, and a period that ends the day ("5. grudnia"); a
                // short name keeps its own ("déc.").
                while let first = name.first, first.isWhitespace || first == "." || first == "," { name.removeFirst() }
                while let last = name.last, last.isWhitespace || last == "," { name.removeLast() }
                // Spanish writes "5 de diciembre": the "de" goes with the day.
                if name.hasPrefix("de ") { name.removeFirst(3) }
                return String(name)
            }, weekday: { formatter("EEE").string(from: $0) })
        }
    }

    private static func written(_ style: DateFormat, _ date: Date, _ form: DateForm, words: DateWords,
                                zone: TimeZone) -> String {
        let parts = calendar(zone).dateComponents([.year, .month, .day], from: date)
        let d = parts.day ?? 1, y = parts.year ?? 1970
        let dd = pad2(d), mm = pad2(parts.month ?? 1)
        let whole = form == .full || form == .long
        let day = form == .weekday ? "\(words.weekday(date)) " : ""
        switch style {
        case .automatic, .dmy:
            let month = words.month(date, form == .long)
            return whole ? "\(d) \(month) \(y)" : "\(day)\(d) \(month)"
        case .mdy:
            let month = words.month(date, form == .long)
            if whole { return "\(month) \(d), \(y)" }
            return form == .weekday ? "\(words.weekday(date)), \(month) \(d)" : "\(month) \(d)"
        case .dmyDots:
            return whole ? "\(dd).\(mm).\(y)" : "\(day)\(dd).\(mm)."
        case .dmySlashes:
            return whole ? "\(dd)/\(mm)/\(y)" : "\(day)\(dd)/\(mm)"
        case .mdySlashes:
            return whole ? "\(mm)/\(dd)/\(y)" : "\(day)\(mm)/\(dd)"
        case .ymd:
            return whole ? "\(y)-\(mm)-\(dd)" : "\(day)\(mm)-\(dd)"
        }
    }

    private static func calendar(_ zone: TimeZone) -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        return calendar
    }

    private static func pad2(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }
}
