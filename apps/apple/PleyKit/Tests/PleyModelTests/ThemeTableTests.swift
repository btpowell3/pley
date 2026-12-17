import Foundation
import PleyModel
import Testing

/// Holds the app's themes to packages/themes/themes.json, which every app
/// draws them from (docs/THEMES.md, "In every app"), so the contrast the
/// web's tests check holds here too.
@Suite struct ThemeTableTests {
    private struct Spec: Decodable {
        struct Theme: Decodable {
            var id: String
            var kind: String
            var twin: String?
            var colors: [String: String]
            var follows: [String]
        }

        struct Accent: Decodable {
            var id: String
            var dark: [String: String]
            var light: [String: String]
        }

        var themes: [Theme]
        var accents: [Accent]
    }

    private static let spec: Spec = {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/themes/themes.json")
        // swiftlint:disable:next force_try
        return try! JSONDecoder().decode(Spec.self, from: Data(contentsOf: url))
    }()

    @Test func theThemesAndAccentsAreTheFilesInItsOrder() {
        #expect(PleyTheme.allCases.map(\.rawValue) == Self.spec.themes.map(\.id))
        #expect(PleyAccent.allCases.map(\.rawValue) == Self.spec.accents.map(\.id))
        for theme in Self.spec.themes {
            let ours = PleyTheme.of(theme.id)
            #expect(ours.light == (theme.kind == "light"), "\(theme.id)")
            #expect(ours.twin.rawValue == (theme.twin ?? theme.id), "\(theme.id)")
            #expect(Set(ThemeToken.allCases.map(\.rawValue)) == Set(theme.colors.keys), "\(theme.id)")
        }
    }

    /// Every token of every theme, under every accent, is the file's: the
    /// accent's where the theme follows the token, the theme's own otherwise.
    @Test func everyColorIsTheFiles() {
        for theme in Self.spec.themes {
            for accent in [nil] + Self.spec.accents {
                let palette = Palette(theme: PleyTheme.of(theme.id), accent: PleyAccent.of(accent?.id))
                for (token, own) in theme.colors {
                    let set = theme.kind == "light" ? accent?.light : accent?.dark
                    let wanted = theme.follows.contains(token) ? set?[token] ?? own : own
                    let ours = palette.css(ThemeToken(rawValue: token)!)
                    #expect(ours == wanted, "\(theme.id) \(accent?.id ?? "own") \(token)")
                    #expect(RGBA(css: ours) != nil, "\(theme.id) \(token): \(ours)")
                }
            }
        }
    }

    @Test func colorsReadAsTheFileWritesThem() {
        #expect(RGBA(css: "#38bdf8") == RGBA(red: 0x38 / 255.0, green: 0xBD / 255.0, blue: 0xF8 / 255.0))
        #expect(RGBA(css: "rgb(16 26 44 / 0.42)") == RGBA(red: 16 / 255.0, green: 26 / 255.0, blue: 44 / 255.0,
                                                          alpha: 0.42))
        #expect(RGBA(css: "red") == nil && RGBA(css: "#38bdf") == nil && RGBA(css: "rgb(300 0 0 / 1)") == nil)
    }

    @Test func anUnknownPickIsMidnightInItsOwnAccent() {
        #expect(PleyTheme.of(nil) == .midnight && PleyTheme.of("dusk") == .midnight)
        #expect(PleyAccent.of(nil) == nil && PleyAccent.of("teal") == nil)
        #expect(Palette.default == Palette(theme: .midnight, accent: nil))
        // A light theme's players are its dark twin's, in the same accent.
        #expect(Palette(theme: .starlight, accent: .mint).player == Palette(theme: .moonlight, accent: .mint))
        #expect(Palette(theme: .twilight).player == Palette(theme: .twilight))
    }
}
