import PleyData
import PleyPlayer
import PleyPlayerViews
import PleyScreens
import SwiftUI

#if os(iOS)
/// The player on iPhone and iPad, full screen over the app: the system's
/// player (its own Close ends the playback) with Pley's Options button
/// (Quality, each with its second line, Audio, Subtitles with Find
/// Subtitles…, Subtitle sync, Speed, Chapters and Details)
/// under its top row. Options shows with the system's controls (a tap shows it
/// for 3 seconds) and stays while paused; an open menu stays open when
/// the button hides. Skip Intro, Skip Credits and the
/// Up Next card show bottom trailing (`PlayerOverlay`), Skip after its
/// first 8 seconds only with the controls, as Options. A notice shows at
/// the top for 4 seconds. Find Subtitles… opens its search in a sheet.
struct PlayerScreen: View {
    let app: AppModel
    @ObservedObject var controller: PlaybackController
    @State private var search: SubtitleSearchModel?
    @State private var controlsUntil = Date.distantPast
    @State private var hideTask: Task<Void, Never>?
    @State private var notice: String?
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            GeometryReader { geometry in
                PlayerSurface(player: controller.player, state: controller.state, onTap: showControls,
                              onQuality: { controller.selectQuality($0) })
                    .onAppear { sized(geometry.size) }
                    .onChange(of: geometry.size) { sized($0) }
            }
            .ignoresSafeArea()
            PlayerOverlay(controller: controller, controlsShown: controlsShown)
            overlay
        }
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .sheet(item: $search) { model in
            SubtitleSearchView(model: model).sheetThemed()
        }
        .onAppear {
            showControls()
            // Said as it opened ("Playing from …", a cast): it shows too.
            showNotice(controller.state.notice)
        }
        .onChange(of: controller.state.notice) { text in
            showNotice(text)
        }
    }

    /// The controller's notice, at the top for 4 seconds.
    private func showNotice(_ text: String?) {
        guard let text else { return }
        notice = text
        controller.dismissNotice()
        Task {
            try? await Task.sleep(for: .seconds(4))
            if notice == text { notice = nil }
        }
    }

    /// The player's size in pixels: Automatic plays no stream size bigger.
    private func sized(_ size: CGSize) {
        controller.setViewPixelSize(width: Int(size.width * displayScale), height: Int(size.height * displayScale))
    }

    private var controlsShown: Bool {
        switch controller.state.phase {
        case .playing, .buffering: return controlsUntil > Date()
        default: return true
        }
    }

    @ViewBuilder private var overlay: some View {
        VStack {
            if let notice {
                Text(notice)
                    .font(.callout)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(.ultraThinMaterial, in: Capsule())
                    .padding(.top, 8)
            }
            Spacer()
        }
        // Always in the view: hidden rather than removed when the controls
        // hide, since removing a Menu closes it while it is open.
        VStack {
            // Below the system's top row (Close, AirPlay, volume).
            HStack {
                Spacer()
                options
            }
            .padding(.horizontal)
            .padding(.top, 52)
            Spacer()
        }
        .opacity(controlsShown ? 1 : 0)
        .allowsHitTesting(controlsShown)
        .animation(.easeInOut(duration: 0.2), value: controlsShown)
        .accessibilityHidden(!controlsShown)
        switch controller.state.phase {
        case .preparing where controller.player?.currentItem == nil:
            ProgressView().controlSize(.large).tint(.white)
        case .failed(let message, let canRetry):
            VStack(spacing: 16) {
                Text(message).multilineTextAlignment(.center)
                HStack(spacing: 12) {
                    if canRetry {
                        Button("Try again") { controller.retry() }.buttonStyle(.themedProminent)
                    }
                    Button("Close") { Task { await app.closePlayer(controller) } }.buttonStyle(.bordered)
                }
            }
            .padding(24)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
            .padding(32)
        default:
            EmptyView()
        }
    }

    /// UIKit's menu, so a checked Quality keeps its second line, and the
    /// sync's offset moves while its menu is open.
    private var options: some View {
        PlayerOptionsButton(state: controller.state, actions: actions, onTap: showControls)
            .frame(width: 44, height: 44)
    }

    private var actions: PlayerMenus.Actions {
        var actions = PlayerMenus.Actions(controller)
        actions.findSubtitles = { [app, controller] in search = SubtitleSearchModel(app: app, controller: controller) }
        return actions
    }

    private func showControls() {
        controlsUntil = Date().addingTimeInterval(3)
        hideTask?.cancel()
        hideTask = Task {
            try? await Task.sleep(for: .seconds(3.1))
            guard !Task.isCancelled else { return }
            // Read again: the body works out whether they still show.
            controlsUntil = controlsUntil
        }
    }
}
#endif

#if os(macOS)
import AppKit

/// The Mac's player window, one per playback: opened with the play
/// request, it plays it through the app (which closes any playback before,
/// and so that one's window), and closing it ends the session.
struct PlayerWindow: View {
    static let id = "player"

    @ObservedObject var app: AppModel
    let request: PlayRequest?
    @State private var controller: PlaybackController?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Group {
            if let controller {
                PlayerWindowContent(app: app, controller: controller)
                    .focusedSceneObject(controller)
            } else {
                Color.black
            }
        }
        .frame(minWidth: 480, minHeight: 270)
        .task {
            guard let request, let started = await app.play(request) else {
                dismiss()
                return
            }
            controller = started
        }
        .onReceive(app.$player) { current in
            // Another playback started, or this one ended elsewhere (a sign-out): the window goes.
            if let controller, current !== controller { dismiss() }
        }
        .onDisappear {
            if let controller { Task { await app.closePlayer(controller) } }
        }
    }
}

private struct PlayerWindowContent: View {
    let app: AppModel
    @ObservedObject var controller: PlaybackController
    @State private var notice: String?
    @State private var search: SubtitleSearchModel?
    /// The pointer is over the player, and when it last moved there: the
    /// floating controls show with it.
    @State private var pointerInside = false
    @State private var pointerMovedAt = Date.distantPast
    @State private var hideTask: Task<Void, Never>?

    var body: some View {
        ZStack {
            Color.black
            PlayerSurface(controller: controller, state: controller.state, caps: app.caps,
                          onFindSubtitles: findSubtitles, onPointer: pointer)
            PlayerOverlay(controller: controller, controlsShown: controlsShown)
            VStack {
                if let notice {
                    Text(notice)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .padding(.top, 12)
                }
                Spacer()
            }
            if case .failed(let message, let canRetry) = controller.state.phase {
                VStack(spacing: 16) {
                    Text(message).multilineTextAlignment(.center)
                    if canRetry {
                        Button("Try again") { controller.retry() }.buttonStyle(.themedProminent)
                    }
                }
                .padding(24)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
                .padding(32)
            }
        }
        .navigationTitle(windowTitle)
        .sheet(item: $search) { model in
            SubtitleSearchView(model: model).sheetThemed()
        }
        .focusedSceneValue(\.findSubtitles, controller.state.canFindSubtitles ? FindSubtitlesAction(run: findSubtitles) : nil)
        // Said as it opened ("Playing from …", a cast): it shows too.
        .onAppear { showNotice(controller.state.notice) }
        .onChange(of: controller.state.notice) { _, text in
            showNotice(text)
        }
    }

    /// The controller's notice, at the top for 4 seconds.
    private func showNotice(_ text: String?) {
        guard let text else { return }
        notice = text
        controller.dismissNotice()
        Task {
            try? await Task.sleep(for: .seconds(4))
            if notice == text { notice = nil }
        }
    }

    /// Whether AVKit's floating controls show: while the pointer is over
    /// the player, for 3 seconds after it last moved while it plays, and
    /// as long as it stays there while paused.
    private var controlsShown: Bool {
        guard pointerInside else { return false }
        switch controller.state.phase {
        case .playing, .buffering: return Date().timeIntervalSince(pointerMovedAt) < 3
        default: return true
        }
    }

    /// The pointer moved over the player (`true`) or left it.
    private func pointer(_ inside: Bool) {
        let wasInside = pointerInside
        pointerInside = inside
        // It moves many times a second: once a quarter second is enough.
        guard inside, !wasInside || Date().timeIntervalSince(pointerMovedAt) > 0.25 else { return }
        pointerMovedAt = Date()
        hideTask?.cancel()
        hideTask = Task {
            try? await Task.sleep(for: .seconds(3.1))
            guard !Task.isCancelled else { return }
            // Read again: the body works out whether they still show.
            pointerMovedAt = pointerMovedAt
        }
    }

    private func findSubtitles() {
        search = SubtitleSearchModel(app: app, controller: controller)
    }

    private var windowTitle: String {
        let state = controller.state
        return [state.title, state.subtitle].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " — ")
    }
}

/// The menu bar's Playback menu: Play (⌘↩) plays the tile with the focus
/// or the title page showing, in a player window; the rest acts on the
/// player window that is key. Its Music section (Play/Pause Music, Next
/// Track ⌘→, Previous Track ⌘←) acts on music while no player window is key.
struct PlaybackCommands: Commands {
    /// Observed so the menu's words follow the language shown: Commands have
    /// no environment, so they take their words from `localized`.
    @ObservedObject private var app: AppModel
    @ObservedObject private var music: MusicPlayback
    @FocusedObject private var player: PlaybackController?
    @FocusedObject private var live: LivePlayerModel?
    @FocusedValue(\.playTarget) private var target
    @FocusedValue(\.findSubtitles) private var findSubtitles
    @Environment(\.openWindow) private var openWindow

    init(app: AppModel) {
        _app = ObservedObject(wrappedValue: app)
        music = app.music
    }

    var body: some Commands {
        CommandMenu(localized("Playback")) {
            Button(target?.menuTitle ?? localized("Play Title")) {
                guard let target else { return }
                Task {
                    if let request = await target.request() { openWindow(id: PlayerWindow.id, value: request) }
                }
            }
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(target == nil)
            Divider()
            Button(isPlaying ? localized("Pause") : localized("Play")) {
                guard let player else { return }
                if isPlaying { player.pause() } else { player.play() }
            }
            .disabled(player == nil)
            // Live TV's window: channel up and down.
            Button(localized("Channel Up")) { live?.zap(by: 1) }
                .keyboardShortcut(.upArrow, modifiers: .command)
                .disabled(live == nil)
            Button(localized("Channel Down")) { live?.zap(by: -1) }
                .keyboardShortcut(.downArrow, modifiers: .command)
                .disabled(live == nil)
            Button(localized("Back 10 Seconds")) { player?.seek(byMs: -PlayerKeys.seekMs) }
                .disabled(player == nil)
            Button(localized("Forward 10 Seconds")) { player?.seek(byMs: PlayerKeys.seekMs) }
                .disabled(player == nil)
            Divider()
            Button(player?.state.skipLabel ?? localized("Skip Intro")) { player?.skip() }
                .disabled(player?.state.skipLabel == nil)
            Button(localized("Play Next")) { player?.playNext() }
                .disabled(player?.state.upNext == nil && player?.state.hasNext != true)
            Button(localized("Play Previous")) { player?.playPrevious() }
                .disabled(player?.state.hasPrevious != true)
            Toggle(localized("Shuffle"), isOn: Binding(get: { player?.state.shuffling ?? false },
                                                       set: { _ in player?.toggleShuffle() }))
                .disabled(player?.state.canShuffle != true)
            // The season's episodes, or the queue's entries around what plays.
            Menu(player?.state.episodes?.title ?? localized("Episodes")) {
                ForEach(player?.state.episodes?.entries ?? []) { entry in
                    Toggle(isOn: Binding(get: { entry.current }, set: { _ in player?.play(entry) })) {
                        Text(entry.detail.isEmpty ? entry.title : "\(entry.title) — \(entry.detail)")
                    }
                    .disabled(entry.played)
                }
            }
            .disabled(player?.state.episodes == nil)
            Divider()
            Menu(localized("Quality")) {
                ForEach(player?.state.qualities ?? []) { choice in
                    Toggle(choice.label, isOn: Binding(get: { choice.selected },
                                                       set: { _ in player?.selectQuality(choice.id) }))
                }
            }
            .disabled(player == nil)
            Menu(localized("Audio")) {
                ForEach(player?.state.audio ?? []) { choice in
                    Toggle(choice.label, isOn: Binding(get: { choice.selected }, set: { _ in
                        if let index = Int(choice.id) { player?.selectAudio(index) }
                    }))
                }
            }
            .disabled((player?.state.audio.count ?? 0) < 2)
            Menu(localized("Subtitles")) {
                ForEach(player?.state.subtitles ?? []) { choice in
                    Toggle(choice.label, isOn: Binding(get: { choice.selected }, set: { _ in
                        player?.selectSubtitle(choice.id == MenuChoice.off ? nil : Int(choice.id))
                    }))
                }
            }
            .disabled(player?.state.subtitles.isEmpty ?? true)
            Button(localized("Find Subtitles…")) { findSubtitles?.run() }
                .disabled(findSubtitles == nil)
            Menu(localized("Subtitle Sync (\(player?.state.subtitleOffsetLabel ?? "0.0 s"))")) {
                Button(localized("Earlier (−0.1 s)")) { player?.moveSubtitles(steps: -1) }
                Button(localized("Later (+0.1 s)")) { player?.moveSubtitles(steps: 1) }
                Button(localized("Reset")) { player?.setSubtitleOffset(0) }
                    .disabled(player?.state.subtitleOffsetMs == 0)
            }
            .disabled(!(player?.state.canSyncSubtitles ?? false))
            Menu(localized("Subtitle Style")) {
                ForEach(player?.state.subtitleStyleMenus ?? []) { menu in
                    Menu(menu.summary.map { "\(menu.title) (\($0))" } ?? menu.title) {
                        ForEach(menu.choices) { choice in
                            Toggle(choice.label, isOn: Binding(get: { choice.selected }, set: { _ in
                                player?.setSubtitleStyle(menu.kind, choice.id)
                            }))
                        }
                    }
                }
            }
            .disabled(player?.state.subtitleStyleMenus.isEmpty ?? true)
            Menu(localized("Speed (\(player?.state.speedLabel ?? "1×"))")) {
                ForEach(player?.state.speeds ?? []) { choice in
                    Toggle(choice.label, isOn: Binding(get: { choice.selected }, set: { _ in
                        if let speed = PlaybackSpeeds.speed(id: choice.id) { player?.setSpeed(speed) }
                    }))
                }
            }
            .disabled(player == nil)
            Menu(localized("Chapters")) {
                ForEach(player?.state.chapters ?? []) { chapter in
                    Toggle(chapter.label, isOn: Binding(get: { chapter.current },
                                                        set: { _ in player?.jumpToChapter(chapter.index) }))
                }
            }
            .disabled(player?.state.chapters.isEmpty ?? true)
            Divider()
            Section(localized("Music")) {
                Button(music.state.playing ? localized("Pause Music") : localized("Play Music")) { music.toggle() }
                    .disabled(!musicKeys)
                Button(localized("Next Track")) { music.next() }
                    .keyboardShortcut(.rightArrow, modifiers: .command)
                    .disabled(!musicKeys || !music.state.hasNext)
                Button(localized("Previous Track")) { music.previous() }
                    .keyboardShortcut(.leftArrow, modifiers: .command)
                    .disabled(!musicKeys)
                Button(localized("Now Playing")) { openWindow(id: NowPlayingWindow.id) }
                    .disabled(!music.state.active)
            }
        }
    }

    /// Music's items act while music has a queue and no player window is key.
    private var musicKeys: Bool { music.state.active && player == nil && live == nil }

    private var isPlaying: Bool {
        switch player?.state.phase {
        case .playing?, .buffering?: true
        default: false
        }
    }
}

/// Quitting waits for the player's last reports (2 seconds at most), so
/// the session ends on the server and the place is kept. Its key monitor
/// takes ⌘+ (⇧⌘=) for Larger Tiles, whose menu item shows ⌘=.
final class MacAppDelegate: NSObject, NSApplicationDelegate {
    weak var app: AppModel?
    private var monitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            let (characters, flags) = (event.charactersIgnoringModifiers, event.modifierFlags)
            let handled = MainActor.assumeIsolated { self?.largerTiles(characters, flags) ?? false }
            return handled ? nil : event
        }
    }

    /// ⌘+: one size larger, as the View menu's Larger Tiles (⌘=) does.
    @MainActor
    private func largerTiles(_ characters: String?, _ flags: NSEvent.ModifierFlags) -> Bool {
        guard characters == "+", let app, app.root == .signedIn,
              GridDensity.keyStep(characters, command: flags.contains(.command), option: flags.contains(.option),
                                  control: flags.contains(.control)) == 1
        else { return false }
        if let next = app.settings.gridDensity.stepped(by: 1) { app.settings.gridDensity = next }
        return true
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let app, app.player != nil || app.music.active else { return .terminateNow }
        Task { @MainActor in
            await app.closePlayer()
            // Music's session ends too: `stopped` keeps the place.
            if app.music.active {
                app.music.stop()
                await app.reporter.flush(timeoutMs: PlaybackController.flushMs, clock: SystemPlayerClock())
            }
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}
#endif
