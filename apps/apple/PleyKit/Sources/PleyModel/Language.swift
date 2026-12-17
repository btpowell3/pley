import Foundation
import os

/// The languages Pley is in (docs/API.md, "Language"), English first, the
/// fallback. The raw value is the tag the app asks for: the two-letter code
/// for English, French, Spanish, German, Polish, Turkish, Japanese and Korean, the script
/// code for Chinese, which the server answers as `zh-CN` and `zh-TW`.
public enum Language: String, CaseIterable, Codable, Hashable, Sendable, Identifiable {
    case english = "en"
    case french = "fr"
    case spanish = "es"
    case german = "de"
    case polish = "pl"
    case turkish = "tr"
    case simplifiedChinese = "zh-Hans"
    case traditionalChinese = "zh-Hant"
    case japanese = "ja"
    case korean = "ko"

    public var id: String { rawValue }

    /// "en", "fr", "es", "de", "pl", "tr", "zh-Hans", "zh-Hant", "ja", "ko".
    public var code: String { rawValue }

    /// The code the server takes and answers: "en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja",
    /// "ko".
    public var serverCode: String {
        switch self {
        case .simplifiedChinese: "zh-CN"
        case .traditionalChinese: "zh-TW"
        default: rawValue
        }
    }

    /// The language's name in itself, the same in every language: "Français".
    public var autonym: String {
        switch self {
        case .english: "English"
        case .french: "Français"
        case .spanish: "Español"
        case .german: "Deutsch"
        case .polish: "Polski"
        case .turkish: "Türkçe"
        case .simplifiedChinese: "简体中文"
        case .traditionalChinese: "繁體中文"
        case .japanese: "日本語"
        case .korean: "한국어"
        }
    }

    /// The short mark the globe shows: "EN", "FR", "ES", "DE", "PL", "TR", "简", "繁", "JA", "KO".
    public var short: String {
        switch self {
        case .english: "EN"
        case .french: "FR"
        case .spanish: "ES"
        case .german: "DE"
        case .polish: "PL"
        case .turkish: "TR"
        case .simplifiedChinese: "简"
        case .traditionalChinese: "繁"
        case .japanese: "JA"
        case .korean: "KO"
        }
    }

    /// How a choice of the Language row and the globe reads: a language by
    /// its own name ("Français"), Automatic (`nil`) by the language it
    /// stands for here, in itself: "Automatic (Français)".
    public static func label(_ choice: Language?, automatic: Language) -> String {
        choice?.autonym ?? localized("Automatic (\(automatic.autonym))")
    }

    /// The language Pley has for `tag` ("fr", "fr-CA", "es_ES", " FR_ca",
    /// "pl-PL", "de_AT", "tr-TR", "zh-Hans", "zh-CN", "zh-Hant", "zh-TW", "zh-HK", "ja-JP", "ko-KR"), `nil` for
    /// any other. The script or a region that writes traditional characters
    /// tells the two Chineses apart (docs/API.md, "Language").
    public static func of(_ tag: String?) -> Language? {
        guard let parts = tag?.trimmingCharacters(in: .whitespaces).lowercased()
            .split(whereSeparator: { $0 == "-" || $0 == "_" }).map(String.init),
            let base = parts.first
        else { return nil }
        // Chinese is two languages: Traditional by its script or a region that writes it.
        if base == "zh" {
            return parts.contains(where: { ["hant", "tw", "hk", "mo"].contains($0) }) ? .traditionalChinese : .simplifiedChinese
        }
        return Language(rawValue: base)
    }

    /// The first of the device's languages (`device`, the one it prefers first) that Pley has.
    public static func ofDevice(_ device: [String]) -> Language? {
        device.lazy.compactMap(of).first
    }

    /// The language to show: the account's own, else this device's (the
    /// one `picked` on it before signing in, else the first of the
    /// system's that Pley has), else the server language, else English. A
    /// code Pley doesn't have counts as none. The Android app's
    /// `Language.pick`, tested against the same fixture.
    public static func pick(account: String?, server: String?, device: [String], picked: Language? = nil) -> Language {
        of(account) ?? picked ?? ofDevice(device) ?? of(server) ?? .english
    }

    /// The locale `language` is shown in: the device's own where the
    /// device is in that language, so its region's ways stay (fr-CA's
    /// dates and numbers), else the language alone. Times follow the Time
    /// format instead (`DateFormats`).
    public static func locale(of language: Language, device: [String]) -> Locale {
        if let tag = device.first(where: { of($0) == language }) { return Locale(identifier: tag) }
        return Locale(identifier: language.code)
    }

    /// `text` ended as a sentence: as it is when it ends with a mark that
    /// ends one (". … ! ?", or Chinese and Japanese "。！？"), else with a
    /// full stop, Chinese and Japanese "。" after their own characters and
    /// "." after any other.
    public static func fullStop(_ text: String) -> String {
        guard let last = text.unicodeScalars.last else { return text }
        if ".…!?。！？".unicodeScalars.contains(last) { return text }
        return text + (isChineseOrJapanese(last) ? "。" : ".")
    }

    /// Whether `scalar` is written in Chinese or Japanese: CJK punctuation,
    /// kana, a CJK character or a full-width form, the ranges every Pley app
    /// tests (U+3000–30FF, U+3400–9FFF, U+FF00–FFEF).
    static func isChineseOrJapanese(_ scalar: Unicode.Scalar) -> Bool {
        let value = scalar.value
        return (0x3000...0x30FF).contains(value) || (0x3400...0x9FFF).contains(value)
            || (0xFF00...0xFFEF).contains(value)
    }
}

/// The language the app is shown in, and the locale it's shown in
/// (docs/APPLE.md, "Languages"). One for the whole process, read from any
/// thread: strings made in code (`localized`), the `Accept-Language` of
/// every request, and dates and numbers (`ShownLanguage.locale`).
///
/// `AppModel` decides it and sets it (`show`); SwiftUI's own lookups
/// follow the locale the apps put in the environment at their root.
public enum ShownLanguage {
    private struct State {
        var language: Language
        var locale: Locale
        /// Each catalog's bundle in one language: `<bundle path>|<code>` → its `.lproj`.
        var bundles: [String: Bundle] = [:]
    }

    private static let state = OSAllocatedUnfairLock(initialState: State(language: .english,
                                                                         locale: Locale(identifier: "en")))

    /// The language shown.
    public static var language: Language { state.withLock { $0.language } }

    /// The locale shown: the one dates, times and numbers are written in.
    public static var locale: Locale { state.withLock { $0.locale } }

    /// The device's languages, the one it prefers first.
    public static var deviceLanguages: [String] { Locale.preferredLanguages }

    /// Shows `language` from now on, its dates and numbers written in
    /// `locale` (`Language.locale(of:device:)`); whether that changed anything.
    @discardableResult
    public static func show(_ language: Language, locale: Locale) -> Bool {
        state.withLock { state in
            guard state.language != language || state.locale != locale else { return false }
            state.language = language
            state.locale = locale
            return true
        }
    }

    /// `key` from `bundle`'s `Localizable` catalog in the language shown,
    /// its values written in the locale shown. Each module calls it
    /// through its own `localized(_:)`, which names its bundle.
    public static func string(_ key: String.LocalizationValue, bundle: Bundle, table: String? = nil) -> String {
        let (language, locale) = state.withLock { ($0.language, $0.locale) }
        return string(key, bundle: bundle, table: table, language: language, locale: locale)
    }

    /// `string`, for an English string that needs two translations: a key
    /// of its own ("audio.automatic"), its English the default value, in
    /// the resource's bundle; found in the language shown, its values
    /// written in the locale shown.
    public static func string(keyed resource: LocalizedStringResource) -> String {
        var resource = resource
        resource.locale = locale
        return String(localized: resource)
    }

    /// `key` from `bundle` in `language`, whatever is shown: for the tests.
    package static func string(_ key: String.LocalizationValue, bundle: Bundle, table: String? = nil,
                               language: Language, locale: Locale) -> String {
        String(localized: key, table: table, bundle: self.bundle(bundle, language), locale: locale)
    }

    /// `bundle`'s `.lproj` for `language`: a lookup there finds that
    /// language's words whatever the system's language is. A bundle
    /// without it (English, whose words are the keys) is itself.
    private static func bundle(_ bundle: Bundle, _ language: Language) -> Bundle {
        let key = bundle.bundlePath + "|" + language.code
        if let found = state.withLock({ $0.bundles[key] }) { return found }
        let found = bundle.path(forResource: language.code, ofType: "lproj").flatMap(Bundle.init(path:)) ?? bundle
        state.withLock { $0.bundles[key] = found }
        return found
    }
}
