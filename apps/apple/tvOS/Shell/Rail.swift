import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// The rail down the left of Apple TV's pages, as the other TV apps have
/// it (Android TV's, Samsung's, Roku's): the profile's picture at the top
/// (Switch profile), the shell's entries, and Settings at the foot, which
/// stay put while the entries between them scroll. Closed, it shows the
/// entries' symbols alone; once focus comes to it, it opens over the page
/// with their names, focus on the page's entry. The page's entry is in
/// the accent on a faint fill, with a bar at its edge; the one with the
/// focus is filled with the accent. Select opens an entry's page.
struct Rail: View {
    @ObservedObject var app: AppModel
    @ObservedObject var shell: ShellModel
    var focus: FocusState<ShellSection?>.Binding
    let title: (ShellSection) -> String
    let symbol: (ShellSection) -> String
    /// Puts the focus in the page: Select on an entry.
    let leave: () -> Void
    /// Menu on the rail, when Left opened it: back to the page. `nil`
    /// leaves Menu to tvOS, which leaves the app.
    let onMenu: (() -> Void)?
    @Environment(\.palette) private var palette
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The rail's own focus scope: the page's entry is where the focus
    /// lands in it, and nowhere else on the screen.
    @Namespace private var railScope

    /// The closed rail's width from the screen's edge, and the open one's.
    static let closedWidth: CGFloat = 140
    static let openWidth: CGFloat = 400
    /// Where the page starts, past the screen's safe area (80 points on
    /// Apple TV): right at the closed rail's edge, so no band of the
    /// page's color shows between them, and the page's margin
    /// (`Metrics.gutter`) starts about 180 points from the screen's edge,
    /// near the other TV apps'.
    static let pageStart: CGFloat = closedWidth - 80

    private var open: Bool { focus.wrappedValue != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            avatar
            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(shell.sections.filter { $0 != .settings }, id: \.self) { section in
                        entry(section)
                    }
                }
                .padding(.vertical, 12)
            }
            .scrollClipDisabled()
            Spacer(minLength: 0)
            if shell.sections.contains(.settings) { entry(.settings) }
        }
        .padding(.vertical, 48)
        .padding(.horizontal, 24)
        .frame(width: open ? Self.openWidth : Self.closedWidth, alignment: .leading)
        .frame(maxHeight: .infinity)
        .background(alignment: .leading) { backing }
        .focusSection()
        .focusScope(railScope)
        .onExitCommand(perform: onMenu)
        .animation(Motion.animation(.easeOut(duration: 0.15), reduced: reduceMotion), value: open)
        .ignoresSafeArea()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("shell.rail")
    }

    /// The closed rail's own strip; open, the page darkens beside it.
    private var backing: some View {
        HStack(spacing: 0) {
            palette[.bg].opacity(0.94)
                .frame(width: open ? Self.openWidth : Self.closedWidth)
            if open {
                LinearGradient(colors: [palette[.bg].opacity(0.9), palette[.bg].opacity(0)],
                               startPoint: .leading, endPoint: .trailing)
                    .frame(width: 240)
                    .transition(.opacity)
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }

    /// The profile's picture: Switch profile.
    private var avatar: some View {
        Button {
            app.showProfiles()
        } label: {
            AvatarView(app: app, name: app.user?.name ?? "", path: app.user?.avatarUrl,
                       color: app.user?.avatarColor, size: 52)
                .overlay(alignment: .leading) { name(app.user?.name ?? "", bold: true) }
        }
        .buttonStyle(RailEntryStyle(selected: false, open: open))
        .focused(focus, equals: .me)
        .accessibilityLabel(localized("Switch profile"))
        .accessibilityValue(app.user?.name ?? "")
        .accessibilityIdentifier("shell.rail.profile")
    }

    private func entry(_ section: ShellSection) -> some View {
        // A library past the rail's own is under Libraries.
        let selected = section == shell.railEntry
        return Button {
            shell.select(section)
            // The page takes the focus, as a tab chosen does.
            leave()
        } label: {
            Image(systemName: symbol(section))
                .font(.system(size: 30, weight: .medium))
                .frame(width: 52)
                .overlay(alignment: .leading) { name(title(section), bold: selected) }
        }
        .buttonStyle(RailEntryStyle(selected: selected, open: open))
        .focused(focus, equals: section)
        .prefersDefaultFocus(selected, in: railScope)
        .accessibilityLabel(title(section))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("shell.tab.button.\(section.key)")
    }
}

extension Rail {
    /// An entry's name, open, beside its symbol: drawn past the entry's own
    /// frame, which stays as narrow as the closed rail, so what the page
    /// has at its left is still to the right of every entry for the focus.
    @ViewBuilder func name(_ text: String, bold: Bool) -> some View {
        if open {
            Text(text)
                .font(.callout.weight(bold ? .semibold : .regular))
                .lineLimit(1)
                // A long name (a library's, German's "Aktuelle Wiedergabe")
                // shrinks a little, then ends in an ellipsis, inside the fill.
                .minimumScaleFactor(0.75)
                .truncationMode(.tail)
                .frame(width: Self.nameWidth, alignment: .leading)
                .offset(x: 52 + Self.nameGap)
        }
    }

    /// Between the symbol's frame and its name, the entry's own edge included.
    static let nameGap: CGFloat = 40
    /// The room for a name: from where it starts to the open fill's end
    /// (`openWidth - 48`, the symbol's frame centered in the closed
    /// fill's 92 points), less a margin of 20 points.
    static let nameWidth: CGFloat = (openWidth - 48) - ((closedWidth - 48 - 52) / 2 + 52 + nameGap) - 20
}

/// A rail entry's look: its symbol alone, centered, while the rail is
/// closed, its name beside it when open; the page's entry in the accent on
/// a faint fill with a bar at its edge, the focused one filled with it.
private struct RailEntryStyle: ButtonStyle {
    let selected: Bool
    let open: Bool

    func makeBody(configuration: Configuration) -> some View {
        Look(configuration: configuration, selected: selected, open: open)
    }

    private struct Look: View {
        let configuration: Configuration
        let selected: Bool
        let open: Bool
        @Environment(\.isFocused) private var focused
        @Environment(\.palette) private var palette
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .foregroundStyle(focused ? palette[.accentFg] : selected ? palette[.accent] : palette[.muted])
                // The focus's frame is the closed rail's, open or not; the fill
                // reaches under the name while open.
                .frame(width: Rail.closedWidth - 48, height: 64)
                .background(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(focused ? palette[.accent] : selected ? palette[.accent].opacity(0.14) : .clear)
                        .frame(width: open ? Rail.openWidth - 48 : Rail.closedWidth - 48)
                }
                .overlay(alignment: .leading) {
                    if selected && !focused {
                        Capsule().fill(palette[.accent]).frame(width: 5, height: 34).offset(x: -14)
                    }
                }
                .scaleEffect(configuration.isPressed && !reduceMotion ? 0.96 : 1)
                .animation(Motion.animation(.easeOut(duration: 0.15), reduced: reduceMotion), value: focused)
        }
    }
}
