import PleyModel
import PleyPlayer
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Live TV's Recordings view: Recently recorded, Shows and Films, each a
/// row of wide tiles as Home draws its rows. A recording plays where it
/// was stopped (the player's window on the Mac), never opening its item's
/// page; a show opens its page of episodes.
struct RecordingsView: View {
    let app: AppModel
    @ObservedObject var model: RecordingsModel
    private let launcher = Launcher()

    var body: some View {
        content
            .task { model.start() }
    }

    @ViewBuilder private var content: some View {
        switch model.status {
        case .loading:
            StateView(kind: .loading)
        case .failed(let why):
            StateView(kind: .failed(title: RecordingWords.didntLoad, why: why) { model.reload() })
        case .ready:
            if model.rows.isEmpty {
                StateView(kind: .empty(symbol: "recordingtape", text: RecordingWords.empty, action: nil))
            } else {
                rows
            }
        }
    }

    private var rows: some View {
        let rows = model.rows
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: Metrics.rowSpacing) {
                if !rows.recent.isEmpty {
                    TileRow(app: app, key: "recent", title: RecordingWords.recent, shape: .landscape,
                            tiles: rows.recent.map(Tile.init(recording:)), prefix: "live.recordings", choice: .plays,
                            open: play)
                }
                if !rows.shows.isEmpty {
                    TileRow(app: app, key: "shows", title: RecordingWords.shows, shape: .landscape,
                            tiles: rows.shows.map(Tile.init(show:)), prefix: "live.recordings", choice: .opens) { tile in
                        guard let show = rows.shows.first(where: { $0.latest.itemId == tile.id }) else { return }
                        app.shell.open(.recordingShow(show.group))
                    }
                }
                if !rows.films.isEmpty {
                    TileRow(app: app, key: "films", title: RecordingWords.films, shape: .landscape,
                            tiles: rows.films.map(Tile.init(recording:)), prefix: "live.recordings", choice: .plays,
                            open: play)
                }
            }
            .padding(.vertical)
        }
        .refreshable { model.reload() }
        .accessibilityIdentifier("live.recordings")
    }

    private func play(_ tile: Tile) {
        launcher.play(app, model.request(itemId: tile.id))
    }
}

/// A show of Live TV's recordings: its episodes, newest first, each a row
/// with its picture, progress or check, and what it is. Choosing one plays it.
/// It closes with its last recording.
struct RecordingShowView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: RecordingsModel
    let group: String
    private let layout = WideLayout()
    private let launcher = Launcher()

    init(app: AppModel, group: String) {
        self.app = app
        self.group = group
        _model = StateObject(wrappedValue: RecordingsModel(live: app.live))
    }

    var body: some View {
        content
            .navigationTitle(model.show(group)?.title ?? RecordingWords.tab)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .task { model.start() }
            .reloads(app) { model.reload() }
            .onValueChange(of: app.change) { model.heard($0) }
            .onValueChange(of: model.isGone(group)) { gone in if gone { app.shell.close(.recordingShow(group)) } }
    }

    @ViewBuilder private var content: some View {
        switch model.status {
        case .loading:
            StateView(kind: .loading)
        case .failed(let why):
            StateView(kind: .failed(title: RecordingWords.didntLoad, why: why) { model.reload() })
        case .ready:
            if let show = model.show(group) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        ForEach(show.episodes) { recording in
                            RecordingRow(app: app, recording: recording, wide: layout.wide) {
                                launcher.play(app, model.request(recording))
                            }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter(regular: layout.wide))
                    .padding(.vertical)
                }
                .refreshable { model.reload() }
                .accessibilityIdentifier("live.recordings.show")
            } else {
                Color.clear
            }
        }
    }
}

/// A recording in its show's list, as a season lists its episodes: its
/// picture with progress or a check, what it is, and its channel and day.
/// Choosing it plays it.
private struct RecordingRow: View {
    let app: AppModel
    let recording: LiveRecording
    let wide: Bool
    let play: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The theme, whose `accent-fg` its words on the accent are drawn in.
    @Environment(\.palette) private var palette

    var body: some View {
        let tile = Tile(recording: recording)
        let line = RecordingRules.line(recording)
        let aired = RecordingRules.aired(recording)
        let stillWidth: CGFloat = wide ? 220 : 150
        let stack = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        Button(action: play) {
            stack {
                ServerImage(app: app, paths: tile.pictures, width: stillWidth, symbol: "tv")
                    .frame(width: stillWidth, height: stillWidth * 9 / 16)
                    .overlay(alignment: .bottom) {
                        if tile.progress > 0 { ProgressBar(fraction: tile.progress) }
                    }
                    .overlay(alignment: .topTrailing) {
                        if tile.watched {
                            Image(systemName: "checkmark.circle.fill")
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(palette[.accentFg], Color.accentColor)
                                .padding(6)
                        }
                    }
                    .overlay {
                        Image(systemName: "play.circle.fill")
                            .font(.title)
                            .symbolRenderingMode(.palette)
                            .foregroundStyle(.white, .black.opacity(0.4))
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Metrics.corner))
                VStack(alignment: .leading, spacing: 3) {
                    Text(line.isEmpty ? recording.title : line).font(.headline)
                    if line != aired {
                        Text(aired).font(.subheadline).mutedText()
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        #if os(iOS)
        .hoverEffect(.lift)
        #endif
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(tile.spokenLabel)
        .accessibilityValue(tile.spokenValue)
        .accessibilityHint("Plays it")
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("live.recording.\(recording.id)")
    }
}
