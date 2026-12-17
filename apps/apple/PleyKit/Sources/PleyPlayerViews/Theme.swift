import PleyModel
import SwiftUI

/// Themes in SwiftUI (docs/THEMES.md): the palette in the environment, and
/// what puts a screen in it, for both apps.
public extension Color {
    init(_ rgba: RGBA) {
        self.init(.sRGB, red: rgba.red, green: rgba.green, blue: rgba.blue, opacity: rgba.alpha)
    }
}

public extension Palette {
    /// `token`'s color, for SwiftUI.
    subscript(_ token: ThemeToken) -> Color { Color(color(token)) }
}

private struct PaletteKey: EnvironmentKey {
    static let defaultValue = Palette.default
}

public extension EnvironmentValues {
    /// The palette the screen draws in (`AppModel.palette`, or a player's).
    var palette: Palette {
        get { self[PaletteKey.self] }
        set { self[PaletteKey.self] = newValue }
    }
}

public extension View {
    /// The screen in `palette`: its accent for buttons, links, focus and
    /// what is picked (`Color.accentColor` too), light or dark as the theme
    /// is, and its background behind everything. Apple TV takes no tint:
    /// its own buttons, chips and tiles draw the accent themselves, and a
    /// tint would fill a resting system button with it too.
    func themed(_ palette: Palette) -> some View {
        environment(\.palette, palette)
            .accented(palette)
            .preferredColorScheme(palette.light ? .light : .dark)
            .background(ThemePage(palette: palette).ignoresSafeArea())
    }

    /// A sheet's content in the theme's accent. A sheet takes the screen's
    /// environment, the palette with it, but not its accent color:
    /// `Color.accentColor` in it was the system's blue.
    func sheetThemed() -> some View {
        modifier(SheetAccent())
    }

    /// A list or a form in the theme: the theme's background behind it,
    /// in place of the system's grouped gray. Its rows take the theme's
    /// surface with `themedRows()`.
    func themedList() -> some View {
        modifier(ThemedList())
    }

    /// Rows of a list or form on the theme's surface: put on the list's
    /// content (a `Group` of its sections), it reaches every row.
    func themedRows() -> some View {
        modifier(ThemedRows())
    }

    /// A page's own background, the theme's, where a stack would otherwise
    /// show the system's (a page pushed on a `NavigationStack`).
    func themedPage() -> some View {
        modifier(ThemedPage())
    }

    /// Words a step back from the rest, in the theme's `muted`, where the
    /// system's `.secondary` would draw them: on a light theme's background
    /// the system's gray is about 3.3:1, the theme's holds WCAG's 4.5:1.
    func mutedText() -> some View {
        modifier(ThemedText(token: .muted))
    }

    /// An error's words in the theme's `danger`, in place of the system's
    /// red, which is about 3.2:1 on a light theme's background.
    func dangerText() -> some View {
        modifier(ThemedText(token: .danger))
    }
}

private struct ThemedText: ViewModifier {
    @Environment(\.palette) private var palette
    let token: ThemeToken

    func body(content: Content) -> some View {
        content.foregroundStyle(palette[token])
    }
}

private struct SheetAccent: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        content.accented(palette)
    }
}

private extension View {
    @ViewBuilder func accented(_ palette: Palette) -> some View {
        #if os(tvOS)
        self
        #else
        tint(palette[.accent]).accentColor(palette[.accent])
        #endif
    }
}

public extension Palette {
    /// A fill for words the system always draws white, as a swipe action's:
    /// the accent in a light theme, whose own words on it are white too, and
    /// the system's gray in a dark one, whose light accent takes dark words.
    var whiteWordsFill: Color { light ? self[.accent] : .gray }
}

/// A prominent button in the theme: the system's, filled with the accent,
/// its words and symbol in the theme's `accent-fg`, as the other apps draw
/// them, where the system's white can't be read on a light accent. A
/// destructive or disabled one keeps the system's own colors.
public struct ThemedProminentButtonStyle: PrimitiveButtonStyle {
    @Environment(\.palette) private var palette
    @Environment(\.isEnabled) private var enabled

    public init() {}

    @ViewBuilder public func makeBody(configuration: Configuration) -> some View {
        let button = Button(configuration).buttonStyle(.borderedProminent)
        if configuration.role == .destructive || !enabled {
            button
        } else {
            button.foregroundStyle(palette[.accentFg])
        }
    }
}

public extension PrimitiveButtonStyle where Self == ThemedProminentButtonStyle {
    /// `.borderedProminent`, its words in the theme's color for them.
    static var themedProminent: ThemedProminentButtonStyle { ThemedProminentButtonStyle() }
}

private struct ThemedList: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        #if os(tvOS)
        // Apple TV's lists have no grouped background of their own.
        content.background(ThemePage(palette: palette).ignoresSafeArea())
        #else
        content
            .scrollContentBackground(.hidden)
            .background(ThemePage(palette: palette).ignoresSafeArea())
        #endif
    }
}

private struct ThemedRows: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        #if os(tvOS)
        // Apple TV's rows are focusable buttons that draw their own platter.
        content
        #else
        content.listRowBackground(palette[.surface])
        #endif
    }
}

private struct ThemedPage: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        content.background(ThemePage(palette: palette).ignoresSafeArea())
    }
}

/// A page's background in `palette`: the theme's `bg`, and its glow over
/// it where it has one (docs/THEMES.md; the web's `--glow`, Android's
/// `Backdrop`): Twilight's sunset along the foot, Moonlight's moon and
/// Nightshade's light at the top right, Sunshine's bubbles. The players'
/// dark twins have none of their own but Twilight's, which is dark.
public struct ThemePage: View {
    let palette: Palette

    public init(palette: Palette) {
        self.palette = palette
    }

    public var body: some View {
        GeometryReader { geometry in
            let size = geometry.size
            ZStack(alignment: .topLeading) {
                palette[.bg]
                // CSS lists the top layer first: drawn from the last.
                ForEach(Array(Glow.layers(palette.theme).enumerated().reversed()), id: \.offset) { _, layer in
                    layer.view(in: size)
                }
            }
            .frame(width: size.width, height: size.height)
            .clipped()
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// One of a theme's glows, in CSS's terms.
private enum Glow {
    /// `radial-gradient(rx ry at x y, color, transparent reach)`: an ellipse
    /// `rx` by `ry` (shares of the width and height) centered at `x`, `y`;
    /// `rx` 0 is a circle reaching the farthest corner, as CSS's default.
    case radial(rx: CGFloat, ry: CGFloat, x: CGFloat, y: CGFloat, color: Color, reach: CGFloat)
    /// `linear-gradient(to bottom, …)`, from the top (0) to the bottom (1).
    case downward([Gradient.Stop])

    @ViewBuilder func view(in size: CGSize) -> some View {
        switch self {
        case let .radial(rx, ry, x, y, color, reach):
            let center = CGPoint(x: x * size.width, y: y * size.height)
            let radii: CGSize = rx == 0 ? {
                let far = [CGPoint(x: 0, y: 0), CGPoint(x: size.width, y: 0), CGPoint(x: 0, y: size.height),
                           CGPoint(x: size.width, y: size.height)]
                    .map { hypot($0.x - center.x, $0.y - center.y) }.max() ?? 0
                return CGSize(width: far, height: far)
            }() : CGSize(width: rx * size.width, height: ry * size.height)
            // The ellipse's box; the gradient's edge (0.5) is its radius, the color clear at `reach` of it.
            EllipticalGradient(colors: [color, color.opacity(0)], center: .center, startRadiusFraction: 0,
                               endRadiusFraction: reach / 2)
                .frame(width: radii.width * 2, height: radii.height * 2)
                .position(center)
        case let .downward(stops):
            LinearGradient(stops: stops, startPoint: .top, endPoint: .bottom)
        }
    }

    private static func rgb(_ red: Double, _ green: Double, _ blue: Double, _ alpha: Double) -> Color {
        Color(.sRGB, red: red / 255, green: green / 255, blue: blue / 255, opacity: alpha)
    }

    /// The web's `--glow` of each theme, top layer first.
    static func layers(_ theme: PleyTheme) -> [Glow] {
        switch theme {
        case .twilight:
            [
                .downward([.init(color: rgb(190, 60, 130, 0), location: 0),
                           .init(color: rgb(190, 60, 130, 0), location: 0.35),
                           .init(color: rgb(190, 60, 130, 0.08), location: 0.72),
                           .init(color: rgb(255, 122, 72, 0.12), location: 1)]),
                .radial(rx: 1.1, ry: 0.55, x: 0.5, y: 1.18, color: rgb(255, 138, 76, 0.26), reach: 0.65),
                .radial(rx: 0.6, ry: 0.5, x: 0.96, y: 1.06, color: rgb(244, 114, 182, 0.26), reach: 0.7),
                .radial(rx: 0.55, ry: 0.45, x: 0.04, y: 1.1, color: rgb(168, 85, 247, 0.24), reach: 0.7),
            ]
        case .moonlight:
            [.radial(rx: 0.55, ry: 0.4, x: 0.92, y: -0.06, color: rgb(245, 214, 140, 0.07), reach: 0.7)]
        case .nightshade:
            [.radial(rx: 0.7, ry: 0.45, x: 0.88, y: -0.08, color: rgb(95, 211, 154, 0.07), reach: 0.7)]
        case .sunshine:
            [
                .radial(rx: 0, ry: 0, x: 0.34, y: 0.1, color: rgb(255, 99, 146, 0.24), reach: 0.2),
                .radial(rx: 0, ry: 0, x: 0.96, y: 0.08, color: rgb(56, 182, 255, 0.28), reach: 0.22),
                .radial(rx: 0, ry: 0, x: 0.9, y: 0.92, color: rgb(255, 196, 0, 0.32), reach: 0.24),
                .radial(rx: 0, ry: 0, x: 0.42, y: 0.96, color: rgb(74, 214, 140, 0.26), reach: 0.22),
                .radial(rx: 0, ry: 0, x: 0.68, y: 0.48, color: rgb(150, 100, 255, 0.12), reach: 0.22),
            ]
        default:
            []
        }
    }
}
