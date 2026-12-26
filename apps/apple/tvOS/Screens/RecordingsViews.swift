import PleyModel
import PleyPlayer
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Live TV's Recordings view on Apple TV: Recently recorded, Shows and
/// Films, each a row of wide tiles as Home draws its rows. Select (or
/// Play/Pause) on a recording plays it where it was stopped, never opening
/// its item's page; Select on a show opens its page of episodes.
struct TVRecordingsView: View {
    let app: AppModel
    @ObservedObject var model: RecordingsModel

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
            .padding(.bottom, 40)
        }
        .scrollClipDisabled()
        .accessibilityIdentifier("live.recordings")
    }

    private func play(_ tile: Tile) {
        guard let request = model.request(itemId: tile.id) else { return }
        Task { await app.play(request) }
    }
}

/// A show of Live TV's recordings on Apple TV: its title and episode
/// count, then its episodes newest first as cards, as a season lists its
/// episodes. Select or Play/Pause plays one. It closes with its last recording.
struct TVRecordingShowView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: RecordingsModel
    let group: String

    init(app: AppModel, group: String) {
        self.app = app
        self.group = group
        _model = StateObject(wrappedValue: RecordingsModel(live: app.live))
    }

    var body: some View {
        content
            .task { model.start() }
            .onChange(of: app.change) { _, change in model.heard(change) }
            .onChange(of: model.isGone(group)) { _, gone in if gone { app.shell.close(.recordingShow(group)) } }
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
                    VStack(alignment: .leading, spacing: 20) {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(show.title)
                                .font(.title2.bold())
                                .accessibilityAddTraits(.isHeader)
                            Text(RecordingWords.episodes(show.count))
                                .font(.callout)
                                .foregroundStyle(.secondary)
                        }
                        .padding(.horizontal, Metrics.gutter)
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: TVRecordingCard.width,
                                                               maximum: TVRecordingCard.width),
                                                     spacing: Metrics.tileSpacing, alignment: .top)],
                                  alignment: .leading, spacing: Metrics.rowSpacing) {
                            ForEach(show.episodes) { recording in
                                TVRecordingCard(app: app, recording: recording) {
                                    guard let request = model.request(recording) else { return }
                                    Task { await app.play(request) }
                                }
                            }
                        }
                        .padding(.horizontal, Metrics.gutter)
                        .padding(.vertical, 32)
                        .focusSection()
                    }
                    .padding(.vertical, 40)
                }
                .scrollClipDisabled()
                .accessibilityIdentifier("live.recordings.show")
            } else {
                Color.clear
            }
        }
    }
}

/// A recording in its show's page, as an episode's card: its picture with
/// progress or a check, and under it what it is and its channel and day.
private struct TVRecordingCard: View {
    static let width: CGFloat = 420
    let app: AppModel
    let recording: LiveRecording
    let play: () -> Void

    var body: some View {
        let tile = Tile(recording: recording)
        let line = RecordingRules.line(recording)
        let aired = RecordingRules.aired(recording)
        VStack(alignment: .leading, spacing: 16) {
            Button(action: play) {
                ServerImage(app: app, paths: tile.pictures, width: Self.width, symbol: "tv")
                    .frame(width: Self.width, height: Self.width * 9 / 16)
                    .overlay(alignment: .bottom) {
                        if tile.progress > 0 { ProgressBar(fraction: tile.progress) }
                    }
                    .overlay(alignment: .topTrailing) {
                        if tile.watched {
                            Image(systemName: "checkmark.circle.fill")
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(.white, .black.opacity(0.75))
                                .font(.title3)
                                .padding(10)
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: Metrics.corner))
            }
            .buttonStyle(.outlineCard)
            .accessibilityLabel(tile.spokenLabel)
            .accessibilityValue(tile.spokenValue)
            .accessibilityHint(Text("Plays it"))
            .onPlayPauseCommand(perform: play)
            .accessibilityIdentifier("live.recording.\(recording.id)")
            VStack(alignment: .leading, spacing: 4) {
                Text(line.isEmpty ? recording.title : line).font(.callout).lineLimit(1)
                if line != aired {
                    Text(aired).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .accessibilityHidden(true)
        }
        .frame(width: Self.width, alignment: .leading)
    }
}
