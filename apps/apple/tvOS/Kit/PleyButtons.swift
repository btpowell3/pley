import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// The buttons of a title's page and Home's hero, as the other TV apps
/// draw them (Android TV, Samsung, Roku): Play or Resume filled with the
/// theme's accent, the rest square and outlined, a symbol alone, filled
/// with the accent while they have the focus. The focused Play has the
/// tiles' ring (`OutlineCardStyle`) around it.
struct PleyButtonStyle: ButtonStyle {
    enum Kind {
        /// Play or Resume: wide, filled.
        case primary
        /// A symbol alone, in a square.
        case icon
        /// Words, outlined, as wide as they are (Request more seasons).
        case outlined
    }

    let kind: Kind
    static let height: CGFloat = 80
    static let corner: CGFloat = 12

    func makeBody(configuration: Configuration) -> some View {
        Look(configuration: configuration, kind: kind)
    }

    private struct Look: View {
        let configuration: Configuration
        let kind: Kind
        @Environment(\.isFocused) private var focused
        @Environment(\.isEnabled) private var enabled
        @Environment(\.palette) private var palette
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: PleyButtonStyle.corner, style: .continuous)
            let filled = kind == .primary || focused
            configuration.label
                .font(.callout.weight(.semibold))
                .foregroundStyle(filled ? palette[.accentFg] : palette[.fg])
                .padding(.horizontal, kind == .icon ? 0 : 36)
                .frame(minWidth: kind == .icon ? PleyButtonStyle.height : kind == .primary ? 260 : nil,
                       minHeight: PleyButtonStyle.height)
                .background(shape.fill(filled ? palette[.accent] : Color.clear))
                .overlay { if !filled { shape.strokeBorder(palette[.borderStrong], lineWidth: 2) } }
                // The ring the tiles have, where the fill alone wouldn't say which has the focus.
                .overlay {
                    if kind == .primary {
                        RoundedRectangle(cornerRadius: PleyButtonStyle.corner + 11, style: .continuous)
                            .inset(by: OutlineCardStyle.ring / 2)
                            .stroke(palette[.accent], lineWidth: OutlineCardStyle.ring)
                            .padding(-(OutlineCardStyle.gap + OutlineCardStyle.ring))
                            .opacity(focused ? 1 : 0)
                    }
                }
                .opacity(enabled ? 1 : 0.45)
                .scaleEffect(configuration.isPressed ? 0.96 : 1)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: focused)
        }
    }
}

extension ButtonStyle where Self == PleyButtonStyle {
    /// Play or Resume, filled with the accent.
    static var pleyPrimary: PleyButtonStyle { PleyButtonStyle(kind: .primary) }
    /// A symbol alone in an outlined square.
    static var pleyIcon: PleyButtonStyle { PleyButtonStyle(kind: .icon) }
    /// Words in an outline.
    static var pleyOutlined: PleyButtonStyle { PleyButtonStyle(kind: .outlined) }
}

/// A title's facts in a line, as the other TV apps write them: "2024 ·
/// [PG] · 1h 28m · ★ 7.6 · [1080p] [5.1]", the content rating and the
/// quality boxed in the theme's border. VoiceOver reads `spoken`.
struct FactsLine: View {
    let parts: [MetaPart]
    @Environment(\.palette) private var palette

    var body: some View {
        HStack(spacing: 16) {
            ForEach(Array(parts.enumerated()), id: \.offset) { index, part in
                if index > 0 { Text(verbatim: "·").foregroundStyle(palette[.subtle]) }
                switch part {
                case .text(let text):
                    Text(text)
                case .contentRating(let rating):
                    box(rating)
                case .rating(let rating):
                    Label(rating, systemImage: "star.fill")
                case .badges(let badges):
                    HStack(spacing: 10) {
                        ForEach(badges, id: \.self) { box($0) }
                    }
                }
            }
        }
        .font(.callout)
        .foregroundStyle(palette[.muted])
        .lineLimit(1)
    }

    private func box(_ text: String) -> some View {
        Text(text)
            .font(.caption.weight(.semibold))
            .monospacedDigit()
            .padding(.horizontal, 10)
            .padding(.vertical, 3)
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous)
                .strokeBorder(palette[.borderStrong], lineWidth: 2))
    }
}

/// A chip, as the other TV apps draw a page's tabs and its Sort and Filter
/// (Android TV, Samsung, Roku): flat on the theme's surface, the one
/// showing (`selected`) a step lighter in bold, the one with the focus
/// filled with the accent.
struct PleyChipStyle: ButtonStyle {
    var selected = false
    /// A tab rather than a control: clear until shown or focused.
    var tab = false

    func makeBody(configuration: Configuration) -> some View {
        Look(configuration: configuration, selected: selected, tab: tab)
    }

    private struct Look: View {
        let configuration: Configuration
        let selected: Bool
        let tab: Bool
        @Environment(\.isFocused) private var focused
        @Environment(\.palette) private var palette
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            let fill: Color = focused ? palette[.accent]
                : selected ? palette[.surface3] : tab ? .clear : palette[.surface2]
            configuration.label
                .font(.callout.weight(selected || focused ? .semibold : .regular))
                .foregroundStyle(focused ? palette[.accentFg] : selected || !tab ? palette[.fg] : palette[.muted])
                .padding(.horizontal, 28)
                .frame(minHeight: 68)
                .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(fill))
                .scaleEffect(configuration.isPressed ? 0.96 : 1)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: focused)
        }
    }
}

extension ButtonStyle where Self == PleyChipStyle {
    /// A Sort or Filter control.
    static var pleyChip: PleyChipStyle { PleyChipStyle() }
    /// One of a few choices side by side (Artists or Albums), `selected` while it is the one shown.
    static func pleyChip(selected: Bool) -> PleyChipStyle { PleyChipStyle(selected: selected) }
    /// A page's tab, `selected` while it shows.
    static func pleyTab(selected: Bool) -> PleyChipStyle { PleyChipStyle(selected: selected, tab: true) }
}
