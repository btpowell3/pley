import Foundation
@testable import PleyModel
import Testing

/// The language shown, as the Samsung apps and the Android app decide it:
/// every case of packages/tv/test/fixtures/language.json.
@Suite("Which language shows")
struct LanguageTests {
    private struct Case: Decodable, CustomTestStringConvertible {
        var account: String?
        var choice: String?
        var server: String?
        var device: [String]
        var out: String

        var testDescription: String {
            "account \(account ?? "nil"), choice \(choice ?? "nil"), server \(server ?? "nil"), device \(device)"
        }
    }

    private struct Fixture: Decodable {
        var pickLanguage: [Case]
        var pickLanguageWithChoice: [Case]
    }

    private static let fixture: Fixture = {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/tv/test/fixtures/language.json")
        // swiftlint:disable:next force_try
        return try! JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
    }()

    @Test(arguments: fixture.pickLanguage)
    private func picksAsTheOtherApps(_ c: Case) {
        #expect(Language.pick(account: c.account, server: c.server, device: c.device).serverCode == c.out)
    }

    @Test(arguments: fixture.pickLanguageWithChoice)
    private func aLanguagePickedOnTheDeviceComesBeforeItsOwn(_ c: Case) {
        let picked = Language.of(c.choice)
        #expect(Language.pick(account: c.account, server: c.server, device: c.device, picked: picked).serverCode == c.out)
    }

    @Test func theFixtureIsRead() {
        #expect(Self.fixture.pickLanguage.count == 32 && Self.fixture.pickLanguageWithChoice.count == 18)
    }

    @Test func tagsPleyHas() {
        #expect(Language.of("fr") == .french)
        #expect(Language.of(" FR_ca") == .french)
        #expect(Language.of("es-419") == .spanish)
        #expect(Language.of("en-GB") == .english)
        #expect(Language.of("zh-Hans") == .simplifiedChinese)
        #expect(Language.of("zh-CN") == .simplifiedChinese)
        #expect(Language.of("zh") == .simplifiedChinese)
        #expect(Language.of("zh-Hant") == .traditionalChinese)
        #expect(Language.of("zh-TW") == .traditionalChinese)
        #expect(Language.of("zh_HK") == .traditionalChinese)
        #expect(Language.of("zh-MO") == .traditionalChinese)
        #expect(Language.of("pl") == .polish)
        #expect(Language.of("pl-PL") == .polish)
        #expect(Language.of("pl_PL") == .polish)
        #expect(Language.of("de") == .german)
        #expect(Language.of("de-AT") == .german)
        #expect(Language.of("de_CH") == .german)
        #expect(Language.of("tr") == .turkish)
        #expect(Language.of("tr-TR") == .turkish)
        #expect(Language.of("TR_tr") == .turkish)
        #expect(Language.of("ja") == .japanese)
        #expect(Language.of("ja-JP") == .japanese)
        #expect(Language.of("JA_jp") == .japanese)
        #expect(Language.of("ko") == .korean)
        #expect(Language.of("ko-KR") == .korean)
        #expect(Language.of("KO_kr") == .korean)
        #expect(Language.of("it") == nil)
        #expect(Language.of("") == nil)
        #expect(Language.of(nil) == nil)
        #expect(Language.ofDevice(["it-IT", "zh-Hans-CN", "es-MX", "fr-FR"]) == .simplifiedChinese)
        #expect(Language.ofDevice(["it-IT", "pl-PL", "fr-FR"]) == .polish)
        #expect(Language.ofDevice(["it-IT", "de-DE", "fr-FR"]) == .german)
        #expect(Language.ofDevice(["it-IT", "tr-TR", "fr-FR"]) == .turkish)
        #expect(Language.ofDevice(["it-IT", "ja-JP", "fr-FR"]) == .japanese)
        #expect(Language.ofDevice(["it-IT", "ko-KR", "fr-FR"]) == .korean)
    }

    @Test func theChineseNamesAndMarks() {
        #expect(Language.simplifiedChinese.autonym == "简体中文")
        #expect(Language.traditionalChinese.autonym == "繁體中文")
        #expect(Language.simplifiedChinese.short == "简")
        #expect(Language.traditionalChinese.short == "繁")
    }

    /// German, Polish and Turkish come after Spanish and before Chinese in every list of languages,
    /// named in themselves, and the server knows them as "de", "pl" and "tr".
    @Test func germanPolishAndTurkishAreNamedInThemselvesAndComeBeforeChinese() {
        #expect(Language.polish.autonym == "Polski")
        #expect(Language.polish.short == "PL")
        #expect(Language.polish.serverCode == "pl")
        #expect(Language.german.autonym == "Deutsch")
        #expect(Language.german.short == "DE")
        #expect(Language.german.serverCode == "de")
        #expect(Language.turkish.autonym == "Türkçe")
        #expect(Language.turkish.short == "TR")
        #expect(Language.turkish.serverCode == "tr")
        #expect(Language.allCases == [.english, .french, .spanish, .german, .polish, .turkish, .simplifiedChinese,
                                      .traditionalChinese, .japanese, .korean])
    }

    /// Japanese comes right after Chinese, named in itself, marked by its letters, and the server
    /// knows it as "ja".
    @Test func japaneseIsNamedInItselfAndComesAfterChinese() {
        #expect(Language.japanese.autonym == "日本語")
        #expect(Language.japanese.short == "JA")
        #expect(Language.japanese.serverCode == "ja")
        #expect(Language.japanese.code == "ja")
        let chinese = Language.allCases.firstIndex(of: .traditionalChinese)
        #expect(Language.allCases.firstIndex(of: .japanese) == chinese.map { $0 + 1 })
    }

    /// A sentence ends with a full stop in its own script: "。" after Chinese or Japanese.
    @Test func aSentenceEndsWithItsOwnFullStop() {
        #expect(Language.fullStop("サーバーに接続できません") == "サーバーに接続できません。")
        #expect(Language.fullStop("无法连接服务器") == "无法连接服务器。")
        #expect(Language.fullStop("接続できません。") == "接続できません。")
        #expect(Language.fullStop("本当ですか？") == "本当ですか？")
        #expect(Language.fullStop("Pleyサーバー: Pley") == "Pleyサーバー: Pley.")
        #expect(Language.fullStop("It stopped") == "It stopped.")
        // Korean, written with spaces, ends with a dot.
        #expect(Language.fullStop("응답이 없습니다") == "응답이 없습니다.")
        #expect(Language.fullStop("Waiting…") == "Waiting…")
        #expect(Language.fullStop("") == "")
        // The ranges every app tests: CJK punctuation such as 」 counts, the compatibility
        // ideographs (U+F900–FAFF), which no other app counts, don't.
        #expect(Language.fullStop("Pleyが「HTTP 500」") == "Pleyが「HTTP 500」。")
        #expect(Language.fullStop("\u{F900}") == "\u{F900}.")
    }

    /// Korean comes last, after Japanese, named in itself, its globe's mark in letters as the
    /// other languages' are, and the server knows it as "ko".
    @Test func koreanIsNamedInItselfAndComesLast() {
        #expect(Language.korean.autonym == "한국어")
        #expect(Language.korean.short == "KO")
        #expect(Language.korean.serverCode == "ko")
        #expect(Language.allCases.last == .korean)
        #expect(Language.label(.korean, automatic: .french) == "한국어")
    }

    /// The device's own locale where it is in the language shown, so its region's ways stay.
    @Test func theLocaleKeepsTheDevicesRegion() {
        #expect(Language.locale(of: .english, device: ["fr-FR", "en-GB"]).identifier == "en-GB")
        #expect(Language.locale(of: .french, device: ["fr-CA"]).identifier == "fr-CA")
        #expect(Language.locale(of: .spanish, device: ["it-IT"]).identifier == "es")
        #expect(Language.locale(of: .polish, device: ["pl-PL"]).identifier == "pl-PL")
        #expect(Language.locale(of: .german, device: ["de-AT"]).identifier == "de-AT")
        #expect(Language.locale(of: .turkish, device: ["tr-TR"]).identifier == "tr-TR")
        #expect(Language.locale(of: .turkish, device: ["it-IT"]).identifier == "tr")
        #expect(Language.locale(of: .japanese, device: ["ja-JP"]).identifier == "ja-JP")
        #expect(Language.locale(of: .japanese, device: ["it-IT"]).identifier == "ja")
        #expect(Language.locale(of: .korean, device: ["ko-KR"]).identifier == "ko-KR")
        #expect(Language.locale(of: .korean, device: ["it-IT"]).identifier == "ko")
        // Times follow the Time format instead (DateFormatTests).
    }

    /// The module's catalog, read in each language whatever the system's is.
    @Test func wordsComeInTheLanguageAsked() {
        func automatic(_ language: Language) -> String {
            ShownLanguage.string("Automatic (\(Language.french.autonym))", bundle: .module, language: language,
                                 locale: Locale(identifier: language.code))
        }
        #expect(automatic(.english) == "Automatic (Français)")
        #expect(automatic(.french) == "Automatique (Français)")
        #expect(automatic(.spanish) == "Automático (Français)")
        #expect(automatic(.polish) == "Automatycznie (Français)")
        #expect(automatic(.german) == "Automatisch (Français)")
        #expect(automatic(.turkish) == "Otomatik (Français)")
        #expect(automatic(.japanese) == "自動（Français）")
        #expect(automatic(.korean) == "자동(Français)")
        #expect(Language.label(.spanish, automatic: .french) == "Español")
    }

    /// Polish counts take one of four forms: one for 1, few for 2–4 and 22–24, many for 0, 5–21 and 25–31.
    @Test(arguments: zip([1, 2, 4, 5, 12, 22, 25, 0],
                         ["1 film", "2 filmy", "4 filmy", "5 filmów", "12 filmów", "22 filmy", "25 filmów", "0 filmów"]))
    func polishCountsTakeTheirForm(_ count: Int, _ words: String) {
        #expect(ShownLanguage.string("\(count) movies", bundle: .module, language: .polish,
                                     locale: Locale(identifier: "pl")) == words)
    }

    /// German counts as English does: one for 1, other for every other count, 0 among them.
    @Test(arguments: zip([1, 2, 0, 1000], ["1 Film", "2 Filme", "0 Filme", "1.000 Filme"]))
    func germanCountsTakeTheirForm(_ count: Int, _ words: String) {
        #expect(ShownLanguage.string("\(count) movies", bundle: .module, language: .german,
                                     locale: Locale(identifier: "de")) == words)
    }

    /// Turkish counts as English does, one for 1 and other for every other count, but its noun stays
    /// singular after a number, so both forms read the same; its thousands take a dot.
    @Test(arguments: zip([1, 2, 0, 1000], ["1 film", "2 film", "0 film", "1.000 film"]))
    func turkishCountsTakeTheirForm(_ count: Int, _ words: String) {
        #expect(ShownLanguage.string("\(count) movies", bundle: .module, language: .turkish,
                                     locale: Locale(identifier: "tr")) == words)
    }

    /// Japanese has one form, other, for every count: the counter follows the number, whose
    /// thousands take a comma.
    @Test(arguments: zip([1, 2, 0, 1000], ["1本の映画", "2本の映画", "0本の映画", "1,000本の映画"]))
    func japaneseCountsTakeTheirOneForm(_ count: Int, _ words: String) {
        #expect(ShownLanguage.string("\(count) movies", bundle: .module, language: .japanese,
                                     locale: Locale(identifier: "ja")) == words)
    }

    /// Korean has one form, as Chinese does: the counter follows the number, whatever it is; its
    /// thousands take a comma.
    @Test(arguments: zip([1, 2, 0, 1000], ["영화 1편", "영화 2편", "영화 0편", "영화 1,000편"]))
    func koreanCountsTakeOneForm(_ count: Int, _ words: String) {
        #expect(ShownLanguage.string("\(count) movies", bundle: .module, language: .korean,
                                     locale: Locale(identifier: "ko")) == words)
    }
}
