import PleyModel
import PleyPlayerViews
import SwiftUI

/// Focus as the other TV apps show it (Android TV, Samsung, Roku): a ring
/// in the theme's accent around the tile with the focus, a little away
/// from it, in place of tvOS's lift and shine. It comes in over 150 ms,
/// eased out, and goes over 120 ms, eased in (at once under Reduce Motion).
/// A button that can't be pressed is dimmed, as tvOS's own styles dim it.
struct OutlineCardStyle: ButtonStyle {
    /// The tile's corner; the ring follows it.
    var corner: CGFloat = Metrics.corner
    /// A round tile (a person's photo): the ring is round too.
    var round = false
    /// A row of words, not a picture: it sits on the theme's surface, so it
    /// reads as something to press before the focus reaches it.
    var platter = false

    func makeBody(configuration: Configuration) -> some View {
        Look(configuration: configuration, corner: corner, round: round, platter: platter)
    }

    /// How far the ring sits outside the tile, and how wide it is.
    static let gap: CGFloat = 6
    static let ring: CGFloat = 5

    private struct Look: View {
        let configuration: Configuration
        let corner: CGFloat
        let round: Bool
        let platter: Bool
        @Environment(\.isFocused) private var focused
        @Environment(\.isEnabled) private var enabled
        @Environment(\.palette) private var palette
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            let outset = OutlineCardStyle.gap + OutlineCardStyle.ring
            configuration.label
                .background(platter ? palette[.surface2] : .clear)
                .clipShape(shape(corner))
                .overlay {
                    // Stroked inside its edge, so the ring is all outside the tile.
                    shape(corner + outset)
                        .inset(by: OutlineCardStyle.ring / 2)
                        .stroke(palette[.accent], lineWidth: OutlineCardStyle.ring)
                        .padding(-outset)
                        .opacity(focused ? 1 : 0)
                }
                .opacity(enabled ? 1 : 0.45)
                .scaleEffect(configuration.isPressed ? 0.97 : 1)
                .animation(reduceMotion ? nil : focused ? .easeOut(duration: 0.15) : .easeIn(duration: 0.12),
                           value: focused)
        }

        private func shape(_ radius: CGFloat) -> RoundedRectangle {
            // A circle is a square rounded all the way.
            RoundedRectangle(cornerRadius: round ? 10_000 : radius, style: .continuous)
        }
    }
}

extension ButtonStyle where Self == OutlineCardStyle {
    /// A tile, ringed in the accent while it has the focus.
    static var outlineCard: OutlineCardStyle { OutlineCardStyle() }
    /// A round tile (a person's photo), ringed in the accent while it has the focus.
    static var outlineCircle: OutlineCardStyle { OutlineCardStyle(round: true) }
    /// A row of words (a request, a server) on the theme's surface, ringed in
    /// the accent while it has the focus.
    static var outlineRow: OutlineCardStyle { OutlineCardStyle(platter: true) }
}
