import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// One tile: its picture in its shape as a card that lifts when focused
/// (without one, its title's gradient with Pley's mark and its library's
/// glyph, the caption naming it), and below it a caption of one or two
/// lines. Over the picture, the progress while in progress, a check once
/// watched, or a show's unwatched episodes, and its file's quality badges
/// where the listing asks for them ("4K", "DV"). One element for VoiceOver
/// ("Arrival, 2016", "watched"). A long press on Select opens its title's
/// actions, and Play/Pause plays it; a mark made there shows at once. A
/// tile of Live TV's recordings has none of a title's actions: it plays,
/// or opens its show (`TileChoice`).
struct ArtworkTile: View {
    let app: AppModel
    @ObservedObject private var actions: ItemActionsModel
    private let given: Tile
    let width: CGFloat
    /// From a Continue Watching row: its actions offer to leave it.
    let continueWatching: Bool
    let remove: (() async -> Void)?
    /// The focus came to it (Home's info block).
    let focused: (() -> Void)?
    /// Its row's focus, by tile: the row puts the focus back on the tile it last had.
    let rowFocus: FocusState<Int?>.Binding?
    let choice: TileChoice
    let open: () -> Void
    @FocusState private var hasFocus: Bool

    init(app: AppModel, tile: Tile, width: CGFloat, continueWatching: Bool = false,
         remove: (() async -> Void)? = nil, focused: (() -> Void)? = nil,
         rowFocus: FocusState<Int?>.Binding? = nil, choice: TileChoice = .title, open: @escaping () -> Void) {
        self.app = app
        _actions = ObservedObject(wrappedValue: app.actions)
        given = tile
        self.width = width
        self.continueWatching = continueWatching
        self.remove = remove
        self.focused = focused
        self.rowFocus = rowFocus
        self.choice = choice
        self.open = open
    }

    /// The tile with the marks made here.
    private var tile: Tile { choice == .title ? actions.shown(given) : given }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Button(action: open) {
                picture
            }
            .buttonStyle(.outlineCard)
            .focused($hasFocus)
            .modifier(RowFocus(focus: rowFocus, id: tile.id))
            .onChange(of: hasFocus) { _, now in if now { focused?() } }
            .accessibilityLabel(tile.spokenLabel)
            .accessibilityValue(tile.spokenValue)
            .modifier(TitleActions(app: app, item: tile.item, choice: choice, continueWatching: continueWatching,
                                   remove: remove, open: open))
            .accessibilityIdentifier("tile.item.\(tile.id)")
            caption
                .accessibilityHidden(true)
        }
        .frame(width: width, alignment: .leading)
    }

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
    }

    /// White on a dark fill: the accent color is white on Apple TV.
    @ViewBuilder private var badge: some View {
        if tile.unwatched > 0 {
            Text(verbatim: "\(tile.unwatched)")
                .font(.caption.bold().monospacedDigit())
                .foregroundStyle(.white)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(.black.opacity(0.75), in: Capsule())
                .padding(10)
        } else if tile.watched {
            Image(systemName: "checkmark.circle.fill")
                .symbolRenderingMode(.palette)
                .foregroundStyle(.white, .black.opacity(0.75))
                .font(.title3)
                .padding(10)
        }
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(tile.title)
                .font(.callout)
                .lineLimit(1)
            if !tile.subtitle.isEmpty {
                Text(tile.subtitle)
                    .font(.caption)
                    .mutedText()
                    .lineLimit(1)
            }
        }
    }
}

/// What choosing a tile does: a title's opens its page and has its
/// actions; a recording's plays it, and a recorded show's opens its page,
/// neither with a title's actions (the server's item actions aren't a
/// recording's).
enum TileChoice {
    case title, plays, opens
}

/// A title's actions on its tile, when it is a title's; a recording's
/// tile plays with Play/Pause too, as a title's does.
private struct TitleActions: ViewModifier {
    let app: AppModel
    let item: ItemSummary
    let choice: TileChoice
    let continueWatching: Bool
    let remove: (() async -> Void)?
    let open: () -> Void

    func body(content: Content) -> some View {
        switch choice {
        case .title:
            content.itemActions(app, item, continueWatching: continueWatching, remove: remove)
        case .plays:
            content
                .accessibilityHint(Text("Plays it"))
                .onPlayPauseCommand(perform: open)
        case .opens:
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
            HStack(spacing: 8) {
                ForEach(badges, id: \.self) { badge in
                    Text(verbatim: badge)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 3)
                        .background(.black.opacity(0.8), in: RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(.leading, 10)
            .padding(.bottom, 16)
            // The tile's label reads them.
            .accessibilityHidden(true)
        }
    }
}

/// Ties a tile's focus to its row's, when it is in one.
private struct RowFocus: ViewModifier {
    let focus: FocusState<Int?>.Binding?
    let id: Int

    func body(content: Content) -> some View {
        if let focus {
            content.focused(focus, equals: id)
        } else {
            content
        }
    }
}

/// A tile not loaded yet: its shape, empty.
struct PlaceholderTile: View {
    let shape: RowShape
    let width: CGFloat

    var body: some View {
        RoundedRectangle(cornerRadius: Metrics.corner)
            .fill(.quaternary)
            .frame(width: width, height: Metrics.pictureHeight(shape, width: width))
            .accessibilityHidden(true)
    }
}

/// How much has been played, along a picture's bottom edge.
struct ProgressBar: View {
    let fraction: Double
    /// The theme, whose accent the played part is in.
    @Environment(\.palette) private var palette

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .leading) {
                Rectangle().fill(.black.opacity(0.45))
                Rectangle().fill(palette[.accent])
                    .frame(width: geometry.size.width * min(1, max(0, fraction)))
            }
        }
        .frame(height: 8)
        .accessibilityHidden(true)
    }
}
