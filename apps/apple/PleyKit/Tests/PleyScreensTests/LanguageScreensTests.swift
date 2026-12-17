import Foundation
import PleyAuth
import PleyCommon
import PleyData
import PleyModel
import PleyNetwork
@testable import PleyScreens
import PleyTesting
import Testing

/// The language the app shows (docs/APPLE.md, "Languages"): the account's,
/// else this device's, else the server's, else English, as the Android
/// app's LanguageSync decides it.
@MainActor
@Suite struct LanguageScreensTests {
    /// What the app handed `ShownLanguage`, in order.
    private final class Shown {
        var languages: [Language] = []
        var locales: [Locale] = []
    }

    private func signedIn(_ server: FixtureServer, device: [String] = ["en-US"], settings: AppSettings = freshSettings(),
                          shown: Shown = Shown()) async throws -> AppModel {
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())],
                      settings: settings, deviceLanguages: { device },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        return app
    }

    @Test func theAppStartsInTheLanguageShownLast() {
        let settings = freshSettings()
        settings.lastLanguage = .spanish
        let shown = Shown()
        let app = app(settings: settings, deviceLanguages: { ["fr-FR"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        // Before anything is known: the last one, not the device's.
        #expect(app.language == .spanish)
        #expect(shown.languages == [.spanish])
    }

    @Test func withoutAnAccountTheDevicesLanguageShowsAndTheGlobePicksAnother() async {
        let shown = Shown()
        let settings = freshSettings()
        let app = app(settings: settings, deviceLanguages: { ["it-IT", "fr-CA"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.root == .servers)
        #expect(app.language == .french)
        // The device's own locale where it is in that language: fr-CA's ways stay.
        #expect(app.locale.identifier == "fr-CA")
        #expect(app.automaticLanguage == .french)
        app.pickLanguage(.spanish)
        #expect(app.language == .spanish && app.locale.identifier == "es")
        #expect(settings.pickedLanguage == .spanish && settings.lastLanguage == .spanish)
        app.pickLanguage(nil)
        #expect(app.language == .french)
        #expect(shown.languages == [.french, .spanish, .french])
    }

    /// The device's Chinese tag, script or region, picks the right words.
    @Test func aChineseDeviceLanguagePicksTheScriptItWrites() async {
        let shown = Shown()
        let simplified = app(settings: freshSettings(), deviceLanguages: { ["zh-Hans-CN", "en-US"] },
                             applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await simplified.start()
        #expect(simplified.language == .simplifiedChinese)
        let traditional = app(settings: freshSettings(), deviceLanguages: { ["zh-Hant-TW", "en-US"] },
                              applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await traditional.start()
        #expect(traditional.language == .traditionalChinese)
        #expect(shown.languages == [.simplifiedChinese, .traditionalChinese])
    }

    /// A device in Polish shows Polish, in the device's own locale.
    @Test func aPolishDeviceLanguageShowsPolish() async {
        let shown = Shown()
        let app = app(settings: freshSettings(), deviceLanguages: { ["it-IT", "pl-PL", "en-US"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.language == .polish && app.locale.identifier == "pl-PL")
        #expect(shown.languages == [.polish])
    }

    /// A device in German shows German, in the device's own locale.
    @Test func aGermanDeviceLanguageShowsGerman() async {
        let shown = Shown()
        let app = app(settings: freshSettings(), deviceLanguages: { ["it-IT", "de-CH", "en-US"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.language == .german && app.locale.identifier == "de-CH")
        #expect(shown.languages == [.german])
    }

    /// A device in Turkish shows Turkish, in the device's own locale.
    @Test func aTurkishDeviceLanguageShowsTurkish() async {
        let shown = Shown()
        let app = app(settings: freshSettings(), deviceLanguages: { ["it-IT", "tr-TR", "en-US"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.language == .turkish && app.locale.identifier == "tr-TR")
        #expect(shown.languages == [.turkish])
    }

    /// A device in Japanese shows Japanese, in the device's own locale.
    @Test func aJapaneseDeviceLanguageShowsJapanese() async {
        let shown = Shown()
        let app = app(settings: freshSettings(), deviceLanguages: { ["it-IT", "ja-JP", "en-US"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.language == .japanese && app.locale.identifier == "ja-JP")
        #expect(shown.languages == [.japanese])
    }

    /// A device in Korean shows Korean, in the device's own locale.
    @Test func aKoreanDeviceLanguageShowsKorean() async {
        let shown = Shown()
        let app = app(settings: freshSettings(), deviceLanguages: { ["it-IT", "ko-KR", "en-US"] },
                      applyLanguage: { shown.languages.append($0); shown.locales.append($1) })
        await app.start()
        #expect(app.language == .korean && app.locale.identifier == "ko-KR")
        #expect(shown.languages == [.korean])
    }

    @Test func theAccountsLanguageComesFirst() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.setLanguage("es", profile: 2)
        let app = try await signedIn(server, device: ["fr-FR"])
        #expect(app.root == .signedIn)
        #expect(app.language == .spanish)
    }

    @Test func anAccountOnAutomaticFollowsTheDeviceThenTheServer() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.setServerLanguage("fr")
        let onSpanish = try await signedIn(server, device: ["es-MX"])
        #expect(onSpanish.language == .spanish)
        let onItalian = try await signedIn(server, device: ["it-IT"])
        #expect(onItalian.language == .french)
        #expect(onItalian.automaticLanguage == .french)
    }

    @Test func choosingALanguageShowsItAtOnceAndKeepsItOnTheServer() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        #expect(app.language == .english)
        let home = app.homeVersion
        try await app.chooseLanguage(.french)
        #expect(app.language == .french && app.user?.language == "fr")
        #expect(server.language(profile: 2) == "fr")
        // Home's rows, which the server words, are read again.
        #expect(app.homeVersion > home)
        try await app.chooseLanguage(nil)
        #expect(app.language == .english && app.user?.language == nil)
        #expect(server.language(profile: 2) == nil)
        let put = server.requests("/api/me/language")
        #expect(put.count == 2 && put.allSatisfy { $0.method == "PUT" })
    }

    /// The app's catalogs name Chinese by script; the server keeps the account's by region.
    @Test func chineseGoesToTheServerAsItsOwnCode() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.traditionalChinese)
        #expect(app.language == .traditionalChinese && app.user?.language == "zh-TW")
        #expect(server.language(profile: 2) == "zh-TW")
    }

    @Test func polishGoesToTheServerAsPl() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.polish)
        #expect(app.language == .polish && app.user?.language == "pl")
        #expect(server.language(profile: 2) == "pl")
    }

    @Test func germanGoesToTheServerAsDe() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.german)
        #expect(app.language == .german && app.user?.language == "de")
        #expect(server.language(profile: 2) == "de")
    }

    @Test func turkishGoesToTheServerAsTr() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.turkish)
        #expect(app.language == .turkish && app.user?.language == "tr")
        #expect(server.language(profile: 2) == "tr")
    }

    @Test func japaneseGoesToTheServerAsJa() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.japanese)
        #expect(app.language == .japanese && app.user?.language == "ja")
        #expect(server.language(profile: 2) == "ja")
    }

    @Test func koreanGoesToTheServerAsKo() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        try await app.chooseLanguage(.korean)
        #expect(app.language == .korean && app.user?.language == "ko")
        #expect(server.language(profile: 2) == "ko")
    }

    @Test func aRefusedChoiceIsPutBack() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        server.refuseLanguage(status: 500)
        await #expect(throws: (any Error).self) { try await app.chooseLanguage(.spanish) }
        #expect(app.language == .english && app.user?.language == nil)
    }

    @Test func onAServerFromBeforeLanguagesTheRowPicksOnThisDevice() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.setServerLanguage(nil)
        let settings = freshSettings()
        let app = try await signedIn(server, settings: settings)
        #expect(!app.keepsAccountLanguage)
        await app.setAccountLanguage(.french)
        #expect(app.language == .french && app.languageRowChoice == .french)
        #expect(settings.pickedLanguage == .french)
        #expect(server.requests("/api/me/language").isEmpty)
        await app.setAccountLanguage(nil)
        #expect(app.language == .english && app.languageRowChoice == nil)
    }

    @Test func aChoiceTheServerHasNoRouteForStaysOnThisDevice() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let app = try await signedIn(server)
        #expect(app.keepsAccountLanguage)
        server.refuseLanguage(status: 404)
        await app.setAccountLanguage(.spanish)
        #expect(app.language == .spanish && app.languageRowChoice == .spanish)
        #expect(!app.keepsAccountLanguage && app.user?.language == nil)
        // The next choice isn't sent.
        await app.setAccountLanguage(.french)
        #expect(app.language == .french)
        #expect(server.requests("/api/me/language").count == 1)
    }

    @Test func requestsAskForTheLanguageShown() async throws {
        let server = try await fixture()
        defer { server.stop() }
        _ = try await signedIn(server)
        // The process's language: English unless something showed another.
        let code = ShownLanguage.language.code
        let me = server.requests("/api/auth/me")
        #expect(!me.isEmpty && me.allSatisfy { $0.headers["accept-language"] == code })
    }

    /// Settings' Date format and Time format: the kept ones at start, then
    /// each real change kept and handed to `DateFormats` once.
    @Test func theDateAndTimeFormatsAreKeptAndShownOnce() {
        let settings = freshSettings()
        settings.dateTimeFormats = DateTimeFormats(date: .ymd)
        var applied: [DateTimeFormats] = []
        let app = app(settings: settings, applyFormats: { picked, _ in applied.append(picked) })
        #expect(app.dateTimeFormats == DateTimeFormats(date: .ymd))
        #expect(applied == [DateTimeFormats(date: .ymd)])
        let picked = DateTimeFormats(date: .ymd, time: .hours24)
        app.setDateTimeFormats(picked)
        app.setDateTimeFormats(picked)
        #expect(app.dateTimeFormats == picked && settings.dateTimeFormats == picked)
        #expect(applied == [DateTimeFormats(date: .ymd), picked])
    }

    /// The server's default formats (`GET /api/server`) go to `DateFormats`
    /// with this device's own as soon as the server says them, and are kept
    /// for it; a pick here keeps them beside it.
    @Test func theServersDefaultFormatsAreShownAndKept() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.setServerFormats(date: "dmy-dots", time: "24")
        let settings = freshSettings()
        let store = MemoryTokenStore()
        try await keepSignIn(server, in: store)
        var applied: [[DateTimeFormats]] = []
        let app = app(store, servers: [SavedServer(origin: server.origin, name: "Living Room", lastUsed: Date())],
                      settings: settings, applyFormats: { applied.append([$0, $1]) })
        await app.start()
        let theirs = DateTimeFormats(date: .dmyDots, time: .hours24)
        #expect(app.serverFormats == theirs && app.dateTimeFormats == DateTimeFormats())
        #expect(applied == [[DateTimeFormats(), DateTimeFormats()], [DateTimeFormats(), theirs]])
        #expect(settings.serverDateTimeFormats(origin: server.origin) == theirs)
        app.setDateTimeFormats(DateTimeFormats(date: .ymd))
        #expect(applied.last == [DateTimeFormats(date: .ymd), theirs])
        #expect(settings.serverDateTimeFormats(origin: server.origin) == theirs)
    }

    /// A Pley from before the default formats names none, and one this Pley doesn't know reads the same: Automatic.
    @Test func aServerWithoutDefaultFormatsLeavesAutomaticAsItWas() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let settings = freshSettings()
        // What an earlier answer left goes once the server says otherwise.
        settings.setServerDateTimeFormats(DateTimeFormats(date: .ymd), origin: server.origin)
        let before = try await signedIn(server, settings: settings)
        #expect(before.serverFormats == DateTimeFormats())
        #expect(settings.serverDateTimeFormats(origin: server.origin) == DateTimeFormats())
        server.setServerFormats(date: "dd.mm.yyyy", time: "24h")
        let unknown = try await signedIn(server)
        #expect(unknown.serverFormats == DateTimeFormats())
    }
}
