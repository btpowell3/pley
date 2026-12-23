import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// One tile: its picture in its shape (without one, its title's gradient
/// with Pley's mark and its library's glyph, the caption naming it), a
/// caption of one or two lines, and over the picture the progress while in
/// progress, a check once watched, or a show's unwatched episodes, and its
/// file's quality badges where the listing asks for them ("4K", "DV"). One
/// element for VoiceOver ("Arrival, 2016", "watched", "Opens its page").
/// The pointer lifts it on iPad; on the Mac, hovering grows it a little, or
/// outlines it under Reduce Motion, and shows a play button over a video's
/// picture. On the Mac, Return opens the tile with the focus and ⌘↩ plays
/// it. Its title's actions are its context menu and VoiceOver's actions; a
/// mark made there shows at once. A tile of Live TV's recordings has none
/// of a title's actions: it plays, or opens its show (`TileChoice`).
struct ArtworkTile: View {
    let app: AppModel
    @ObservedObject private var actions: ItemActionsModel
    private let given: Tile
    let width: CGFloat
    /// From a Continue Watching row: its actions offer to leave it.
    let continueWatching: Bool
    let remove: (() async -> Void)?
    let choice: TileChoice
    let open: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The theme, whose `accent-fg` its words on the accent are drawn in.
    @Environment(\.palette) private var palette
    @State private var hovering = false
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif

    init(app: AppModel, tile: Tile, width: CGFloat, continueWatching: Bool = false,
         remove: (() async -> Void)? = nil, choice: TileChoice = .title, open: @escaping () -> Void) {
        self.app = app
        _actions = ObservedObject(wrappedValue: app.actions)
        given = tile
        self.width = width
        self.continueWatching = continueWatching
        self.remove = remove
        self.choice = choice
        self.open = open
    }

    /// The tile with the marks made here.
    private var tile: Tile { choice == .title ? actions.shown(given) : given }

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 6) {
                picture
                caption
            }
            .frame(width: width, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        #if os(iOS)
        .hoverEffect(.lift)
        #else
        .overlay(alignment: .top) {
            if hovering, let target = playTarget {
                playBadge(target)
            }
        }
        .scaleEffect(hovering && !reduceMotion ? 1.03 : 1)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hovering)
        .onHover { hovering = $0 }
        .onKeyPress(.return) {
            open()
            return .handled
        }
        .focusedValue(\.playTarget, playTarget)
        #endif
        .accessibilityLabel(tile.spokenLabel)
        .accessibilityValue(tile.spokenValue)
        .accessibilityHint(choice == .plays ? Text("Plays it") : Text("Opens its page"))
        .modifier(TitleActions(app: app, item: tile.item, shown: choice == .title, continueWatching: continueWatching,
                               remove: remove))
        .accessibilityIdentifier("tile.item.\(tile.id)")
    }

    #if os(macOS)
    /// What ⌘↩ and the play button play: videos only (music plays from its album, artist or playlist).
    private var playTarget: PlayTarget? { choice == .title ? PlayTarget.item(tile.item, actions: actions) : nil }

    /// The play button over a video's picture while the pointer is on the tile.
    private func playBadge(_ target: PlayTarget) -> some View {
        Button {
            Task {
                if let request = await target.request() { openWindow(id: PlayerWindow.id, value: request) }
            }
        } label: {
            Image(systemName: "play.circle.fill")
                .symbolRenderingMode(.palette)
                .foregroundStyle(.white, .black.opacity(0.55))
                .font(.system(size: min(44, width / 3)))
        }
        .buttonStyle(.plain)
        .frame(width: width, height: Metrics.pictureHeight(tile.shape, width: width))
        .help(target.menuTitle)
        // VoiceOver plays it from the tile's actions.
        .accessibilityHidden(true)
    }
    #endif

    private var picture: some View {
        ServerImage(app: app, paths: tile.pictures, width: width, title: tile.title, kind: tile.item.kind)
            .frame(width: width, height: Metrics.pictureHeight(tile.shape, width: width))
            .overlay(alignment: .bottom) {
                if tile.progress > 0 {
                    ProgressBar(fraction: tile.progress)
                }
            }
            .overlay(alignment: .topTrailing) { badge }
            .overlay(alignment: .bottomLeading) { QualityBadges(badges: tile.badges) }
            .clipShape(RoundedRectangle(cornerRadius: Metrics.corner))
            .overlay {
                if hovering && reduceMotion {
                    RoundedRectangle(cornerRadius: Metrics.corner).strokeBorder(Color.accentColor, lineWidth: 2)
                }
            }
    }

    @ViewBuilder private var badge: some View {
        if tile.unwatched > 0 {
            Text(verbatim: "\(tile.unwatched)")
                .font(.caption2.bold().monospacedDigit())
                .foregroundStyle(palette[.accentFg])
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Color.accentColor, in: Capsule())
                .padding(6)
        } else if tile.watched {
            Image(systemName: "checkmark.circle.fill")
                .symbolRenderingMode(.palette)
                .foregroundStyle(palette[.accentFg], Color.accentColor)
                .font(.body)
                .padding(6)
        }
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(tile.title)
                .font(.footnote.weight(.medium))
                .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
            if !tile.subtitle.isEmpty {
                Text(tile.subtitle)
                    .font(.caption)
                    .mutedText()
                    .lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// What choosing a tile does: a title's opens its page and has its
/// actions; a recording's plays it, and a recorded show's opens its page,
/// neither with a title's actions (the server's item actions aren't a
/// recording's).
enum TileChoice {
    case title, plays, opens
}

/// A title's actions on its tile, when it is a title's.
private struct TitleActions: ViewModifier {
    let app: AppModel
    let item: ItemSummary
    let shown: Bool
    let continueWatching: Bool
    let remove: (() async -> Void)?

    func body(content: Content) -> some View {
        if shown {
            content.itemActions(app, item, continueWatching: continueWatching, remove: remove)
        } else {
            content
        }
    }
}

/// A file's quality ("4K", "DV") at the foot of its picture: white on
/// black, as over any picture, whatever the theme.
private struct QualityBadges: View {
    let badges: [String]

    var body: some View {
        if !badges.isEmpty {
            HStack(spacing: 4) {
                ForEach(badges, id: \.self) { badge in
                    Text(verbatim: badge)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(.black.opacity(0.8), in: RoundedRectangle(cornerRadius: 3))
                }
            }
            .padding(.leading, 6)
            .padding(.bottom, 8)
            // The tile's label reads them.
            .accessibilityHidden(true)
        }
    }
}

/// A tile not loaded yet: its shape, empty.
struct PlaceholderTile: View {
    let shape: RowShape
    let width: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            RoundedRectangle(cornerRadius: Metrics.corner)
                .fill(.quaternary)
                .frame(width: width, height: Metrics.pictureHeight(shape, width: width))
            RoundedRectangle(cornerRadius: 3)
                .fill(.quaternary)
                .frame(width: width * 0.7, height: 10)
        }
        .accessibilityHidden(true)
    }
}

/// How much has been played, along a picture's bottom edge.
struct ProgressBar: View {
    let fraction: Double

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .leading) {
                Rectangle().fill(.black.opacity(0.45))
                Rectangle().fill(Color.accentColor)
                    .frame(width: geometry.size.width * min(1, max(0, fraction)))
            }
        }
        .frame(height: 4)
        .accessibilityHidden(true)
    }
}
