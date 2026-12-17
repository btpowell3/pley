import Foundation

/// Pley's nine themes (docs/THEMES.md, "The themes"), in the picker's
/// order: the ids and order of packages/themes/themes.json.
public enum PleyTheme: String, CaseIterable, Codable, Hashable, Sendable {
    case midnight, midday, twilight, starlight, moonlight, nightshade, greenlight, sunshine, blacklight

    /// Pley's own, for a profile that picked none on this device.
    public static let `default` = PleyTheme.midnight

    /// The theme of `id`; Midnight for none, or one this app doesn't know.
    public static func of(_ id: String?) -> PleyTheme {
        id.flatMap(PleyTheme.init(rawValue:)) ?? .default
    }

    /// A light theme, which takes an accent's light colors.
    public var light: Bool {
        switch self {
        case .midday, .starlight, .greenlight, .sunshine: true
        default: false
        }
    }

    /// The dark theme a light theme's players draw in, its twin; a dark theme is its own.
    public var twin: PleyTheme {
        switch self {
        case .midday, .sunshine: .midnight
        case .starlight: .moonlight
        case .greenlight: .nightshade
        default: self
        }
    }

    /// Its name, the web's (`account.theme.names`).
    public var name: String {
        switch self {
        case .midnight: localized("Midnight")
        case .midday: localized("Midday")
        case .twilight: localized("Twilight")
        case .starlight: localized("Starlight")
        case .moonlight: localized("Moonlight")
        case .nightshade: localized("Nightshade")
        case .greenlight: localized("Greenlight")
        case .sunshine: localized("Sunshine")
        case .blacklight: localized("Blacklight")
        }
    }

    /// Its caption, the web's (`account.theme.about`).
    public var about: String {
        switch self {
        case .midnight: localized("Lights off, popcorn on")
        case .midday: localized("Midnight, but it's brunch")
        case .twilight: localized("Sunset, no sunburn")
        case .starlight: localized("Champagne, no hangover")
        case .moonlight: localized("Tuxedo mode")
        case .nightshade: localized("Lurking in the ferns")
        case .greenlight: localized("Touch grass, indoors")
        case .sunshine: localized("Juice box approved")
        case .blacklight: localized("Zero colors given")
        }
    }
}

/// The accents picked over a theme's own (docs/THEMES.md, "Accents"), in
/// the picker's order after Default (`nil`, the theme's own).
public enum PleyAccent: String, CaseIterable, Codable, Hashable, Sendable {
    case sky, violet, miami, gold, mint, amber

    /// The accent of `id`; `nil` (the theme's own) for none, or one this app doesn't know.
    public static func of(_ id: String?) -> PleyAccent? {
        id.flatMap(PleyAccent.init(rawValue:))
    }

    /// `accent`'s name (`account.theme.accent.names`); `nil`, the theme's own, is Default.
    public static func name(_ accent: PleyAccent?) -> String {
        switch accent {
        case nil: localized("Default")
        case .sky: localized("Sky")
        case .violet: localized("Violet")
        case .miami: localized("Miami")
        case .gold: localized("Gold")
        case .mint: localized("Mint")
        case .amber: localized("Amber")
        }
    }
}

/// The colors a theme names (docs/THEMES.md), by their names in themes.json.
public enum ThemeToken: String, CaseIterable, Hashable, Sendable {
    case accent, accentHover = "accent-hover", accentFg = "accent-fg"
    case brandLight = "brand-light", brand, brandDeep = "brand-deep", brandFar = "brand-far", brandTile = "brand-tile"
    case bg, surface, surface2 = "surface-2", surface3 = "surface-3", border, borderStrong = "border-strong"
    case fg, muted, subtle, success, danger, dangerFg = "danger-fg", info, warning, shade
}

/// A color, its parts from 0 to 1.
public struct RGBA: Hashable, Sendable {
    public let red: Double
    public let green: Double
    public let blue: Double
    public let alpha: Double

    public init(red: Double, green: Double, blue: Double, alpha: Double = 1) {
        self.red = red
        self.green = green
        self.blue = blue
        self.alpha = alpha
    }

    /// A color as themes.json writes it: `#rrggbb`, or `rgb(r g b / alpha)`
    /// (a light theme's translucent `shade`); `nil` for anything else.
    public init?(css: String) {
        let text = css.trimmingCharacters(in: .whitespaces)
        if text.hasPrefix("#"), text.count == 7, let value = UInt32(text.dropFirst(), radix: 16) {
            self.init(red: Double((value >> 16) & 0xFF) / 255, green: Double((value >> 8) & 0xFF) / 255,
                      blue: Double(value & 0xFF) / 255)
            return
        }
        guard text.hasPrefix("rgb("), text.hasSuffix(")") else { return nil }
        let inside = text.dropFirst(4).dropLast().replacingOccurrences(of: "/", with: " ")
        let parts = inside.split(separator: " ").compactMap { Double($0) }
        guard parts.count == 4, parts[..<3].allSatisfy({ (0...255).contains($0) }), (0...1).contains(parts[3]) else {
            return nil
        }
        self.init(red: parts[0] / 255, green: parts[1] / 255, blue: parts[2] / 255, alpha: parts[3])
    }
}

/// Where the tables live: ThemeTable.swift, a copy of themes.json.
enum ThemeTable {}

/// What the app draws: a theme, and the accent picked over it (`nil`, the
/// theme's own). A token's color is the accent's, from its set for the
/// theme's kind, where the theme follows that token, and the theme's own
/// otherwise (the web's `colorOf`).
public struct Palette: Hashable, Sendable {
    public let theme: PleyTheme
    public let accent: PleyAccent?

    public init(theme: PleyTheme, accent: PleyAccent? = nil) {
        self.theme = theme
        self.accent = accent
    }

    /// Midnight in its own accent: outside a profile, and for one that picked nothing here.
    public static let `default` = Palette(theme: .default)

    public var light: Bool { theme.light }

    /// What a player draws in: a light theme's dark twin, with the accent's dark colors.
    public var player: Palette { Palette(theme: theme.twin, accent: accent) }

    /// `token`'s color in this palette.
    public func color(_ token: ThemeToken) -> RGBA {
        Self.colors[self]?[token] ?? RGBA(red: 0, green: 0, blue: 0)
    }

    /// `token`'s color as themes.json writes it.
    public func css(_ token: ThemeToken) -> String {
        if let accent, ThemeTable.follows[theme]?.contains(token) == true,
           let set = ThemeTable.accents[accent], let value = (theme.light ? set.light : set.dark)[token] {
            return value
        }
        return ThemeTable.colors[theme]?[token] ?? "#000000"
    }

    /// Every palette's colors, read once.
    private static let colors: [Palette: [ThemeToken: RGBA]] = {
        var out: [Palette: [ThemeToken: RGBA]] = [:]
        for theme in PleyTheme.allCases {
            for accent in [nil] + PleyAccent.allCases.map(Optional.some) {
                let palette = Palette(theme: theme, accent: accent)
                var colors: [ThemeToken: RGBA] = [:]
                for token in ThemeToken.allCases {
                    colors[token] = RGBA(css: palette.css(token))
                }
                out[palette] = colors
            }
        }
        return out
    }()
}
