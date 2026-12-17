import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

extension SettingsSections {
    /// Appearance (docs/THEMES.md, "In every app"): the nine themes, each a
    /// small preview with its name and caption, in the picker's order; then
    /// the accents, Default (the theme's own) first, each a swatch in its
    /// color over the theme picked. A pick shows at once, everywhere, and
    /// is kept for this profile on this device. Outside a profile, which
    /// the Mac's Settings window can be, Pley is Midnight: the picks wait
    /// for one.
    struct Appearance: View {
        @ObservedObject var app: AppModel

        var body: some View {
            let palette = app.palette
            let inProfile = app.root == .signedIn
            Section {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(alignment: .top, spacing: 12) {
                        ForEach(PleyTheme.allCases, id: \.self) { theme in
                            ThemeCard(theme: theme, accent: palette.accent, picked: theme == palette.theme) {
                                app.pick(Palette(theme: theme, accent: palette.accent))
                            }
                        }
                    }
                    .padding(.vertical, 6)
                }
                .edgeToEdgeRow()
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Theme")
                .accessibilityIdentifier("settings.theme")
                VStack(alignment: .leading, spacing: 10) {
                    Text("Accent")
                        .font(.subheadline.weight(.semibold))
                        .rowInset()
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(alignment: .top, spacing: 14) {
                            ForEach([nil] + PleyAccent.allCases.map(Optional.some), id: \.self) { accent in
                                AccentSwatch(palette: Palette(theme: palette.theme, accent: accent),
                                             name: PleyAccent.name(accent), picked: accent == palette.accent) {
                                    app.pick(Palette(theme: palette.theme, accent: accent))
                                }
                                .accessibilityIdentifier("settings.accent.\(accent?.rawValue ?? "own")")
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .scrollInset()
                    Text("Affects buttons, links and other focal items.")
                        .font(.footnote)
                        .mutedText()
                        .rowInset()
                }
                .padding(.vertical, 4)
                .wholeRow()
            } header: {
                Text("Appearance")
            } footer: {
                if inProfile {
                    Text("How Pley looks for you on this device. Each profile keeps its own.")
                } else {
                    Text("Open a profile to pick how Pley looks for it.")
                }
            }
            .disabled(!inProfile)
        }
    }
}

/// A theme in the picker: a small picture of a page in its colors (its
/// background, a card on its surface, words in its text colors and a
/// button in its accent, or the accent picked), its name and caption.
private struct ThemeCard: View {
    let theme: PleyTheme
    let accent: PleyAccent?
    let picked: Bool
    let pick: () -> Void
    @ScaledMetric(relativeTo: .subheadline) private var width: CGFloat = 128
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let palette = Palette(theme: theme, accent: accent)
        Button(action: pick) {
            VStack(alignment: .leading, spacing: 6) {
                preview(palette)
                    .overlay {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(picked ? Color.accentColor : palette[.border], lineWidth: picked ? 3 : 1)
                    }
                    .overlay(alignment: .topTrailing) {
                        if picked {
                            Image(systemName: "checkmark.circle.fill")
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(palette[.accentFg], palette[.accent])
                                .font(.body)
                                .padding(5)
                        }
                    }
                Text(theme.name)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Text(theme.about)
                    .font(.caption)
                    .mutedText()
                    .lineLimit(typeSize.isAccessibilitySize ? 4 : 2, reservesSpace: true)
                    .multilineTextAlignment(.leading)
            }
            // Wider with the text size, so a large size's name and words aren't cut short.
            .frame(width: width, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(theme.name)
        .accessibilityValue(theme.about)
        .accessibilityAddTraits(picked ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("settings.theme.\(theme.rawValue)")
    }

    private func preview(_ palette: Palette) -> some View {
        ZStack(alignment: .topLeading) {
            palette[.bg]
            VStack(alignment: .leading, spacing: 5) {
                Capsule().fill(palette[.fg]).frame(width: 52, height: 6)
                Capsule().fill(palette[.muted]).frame(width: 36, height: 5)
                Spacer(minLength: 0)
                HStack(spacing: 5) {
                    Capsule().fill(palette[.accent]).frame(width: 34, height: 12)
                    Capsule().fill(palette[.surface3]).frame(width: 22, height: 12)
                }
            }
            .padding(9)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(palette[.surface], in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .padding(8)
        }
        .frame(width: width, height: width * 0.625)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

/// An accent in the picker: a swatch in its color over the theme picked, and its name.
private struct AccentSwatch: View {
    let palette: Palette
    let name: String
    let picked: Bool
    let pick: () -> Void

    var body: some View {
        Button(action: pick) {
            VStack(spacing: 6) {
                Circle()
                    .fill(palette[.accent])
                    .frame(width: 34, height: 34)
                    .overlay {
                        if picked {
                            Image(systemName: "checkmark")
                                .font(.footnote.weight(.bold))
                                .foregroundStyle(palette[.accentFg])
                        }
                    }
                    .padding(3)
                    .overlay { Circle().strokeBorder(picked ? palette[.accent] : .clear, lineWidth: 2) }
                Text(name)
                    .font(.caption)
                    .foregroundStyle(picked ? .primary : .secondary)
                    .lineLimit(1)
            }
            .frame(minWidth: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name)
        .accessibilityAddTraits(picked ? [.isButton, .isSelected] : .isButton)
    }
}

/// A row whose cards scroll to the section's edges, not the row's inset,
/// where they were cut off; its words keep the inset. From iOS 17 on
/// iPhone and iPad: iOS 16 can't put the inset in the scroll's margins, so
/// there the row keeps the system's.
private struct FormInset: ViewModifier {
    enum Part { case wholeRow, scroll, words }
    let part: Part
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass

    /// A Form row's inset: 16 points in a compact width, 20 in a regular one.
    private var inset: CGFloat { sizeClass == .regular ? 20 : 16 }
    #endif

    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 17, *) {
            switch part {
            case .wholeRow:
                content
                    .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                    // The separator below starts where the words do, as the other rows'.
                    .alignmentGuide(.listRowSeparatorLeading) { [inset] _ in inset }
            case .scroll:
                content.contentMargins(.horizontal, inset, for: .scrollContent)
            case .words:
                content.padding(.horizontal, inset)
            }
        } else {
            content
        }
        #else
        content
        #endif
    }
}

private extension View {
    func edgeToEdgeRow() -> some View {
        scrollInset().wholeRow()
    }

    func wholeRow() -> some View { modifier(FormInset(part: .wholeRow)) }
    func scrollInset() -> some View { modifier(FormInset(part: .scroll)) }
    func rowInset() -> some View { modifier(FormInset(part: .words)) }
}
