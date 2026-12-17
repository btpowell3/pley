#if os(macOS)
import AppKit
import AVKit
import PleyCaps
import PleyPlayer
import PleySubtitles
import SwiftUI

/// The Mac's player: AVKit's `AVPlayerView` with floating controls and a
/// full-screen button, showing the controller's AVPlayer.
///
/// - Its action menu (the controls' "…") has Quality, each choice with its
///   second line, Audio, Subtitles (Find Subtitles… last), Subtitle sync,
///   Speed, Chapters and Details.
/// - Picture in Picture is the controls' own button; restoring it brings
///   the player's window to the front. The window stays open meanwhile,
///   and closing it ends the playback and Picture in Picture.
///   The menu is set once; its items are made from the controller's state
///   each time it opens (`ActionMenuSource`), so the state changing while
///   it plays doesn't touch it.
/// - The subtitles are drawn over the picture, in its content overlay
///   (`SubtitleView`), placed in the video's bounds.
/// - Automatic plays no stream size bigger than the view, in pixels.
/// - The web player's keys work while its window is key (`PlayerKeys`).
/// - The pointer moving over it, or leaving it, is told (`onPointer`), so
///   Skip, after its first 8 seconds, shows with the floating controls.
/// - When its window moves to another screen, or the screens change, the
///   device's caps are read again for that screen (its size and HDR), for
///   the next session.
/// - The Mac going to sleep pauses, and the pause is reported.
public struct PlayerSurface: NSViewRepresentable {
    let controller: PlaybackController
    let state: PlayerState
    let caps: DeviceCaps?
    /// Find Subtitles…: the window opens the search.
    let onFindSubtitles: (@MainActor () -> Void)?
    /// The pointer moved over the player (`true`) or left it: the floating
    /// controls show and hide with it, and Skip after its first 8 seconds too.
    let onPointer: (@MainActor (Bool) -> Void)?

    public init(controller: PlaybackController, state: PlayerState, caps: DeviceCaps?,
                onFindSubtitles: (@MainActor () -> Void)? = nil, onPointer: (@MainActor (Bool) -> Void)? = nil) {
        self.controller = controller
        self.state = state
        self.caps = caps
        self.onFindSubtitles = onFindSubtitles
        self.onPointer = onPointer
    }

    public func makeNSView(context: Context) -> PleyPlayerView {
        let view = PleyPlayerView()
        view.controlsStyle = .floating
        view.showsFullScreenToggleButton = true
        view.allowsPictureInPicturePlayback = true
        view.pictureInPictureDelegate = view
        // The speed is the Speed menu's (`PlaybackController.setSpeed`): one control.
        view.speeds = []
        // The app's Now Playing owns the media keys and the menu bar's Now Playing.
        view.updatesNowPlayingInfoCenter = false
        view.addSubtitles()
        view.addActionMenu()
        view.followPointer()
        return view
    }

    public func updateNSView(_ view: PleyPlayerView, context: Context) {
        view.controller = controller
        view.onPointer = onPointer
        view.caps = caps
        view.actionMenuSource.findSubtitles = onFindSubtitles
        if view.player !== controller.player { view.player = controller.player }
        view.subtitles?.shown = state.cues
    }

    public static func dismantleNSView(_ view: PleyPlayerView, coordinator: ()) {
        view.stop()
        view.stopFollowingVideo()
        view.player = nil
    }
}

/// `AVPlayerView` with the window's keys, its screen, the Mac's sleep and
/// Picture in Picture.
public final class PleyPlayerView: AVPlayerView, AVPlayerViewPictureInPictureDelegate {
    weak var controller: PlaybackController? {
        didSet { actionMenuSource.controller = controller }
    }
    weak var caps: DeviceCaps?
    /// Told when the pointer moves over the view (`true`) or leaves it.
    var onPointer: (@MainActor (Bool) -> Void)?
    private var pointerArea: NSTrackingArea?
    private(set) var subtitles: SubtitleView?
    /// Makes the action menu's items when it opens.
    let actionMenuSource = ActionMenuSource()
    private var boundsWatch: NSKeyValueObservation?
    private var monitor: Any?
    private var tokens: [any NSObjectProtocol] = []

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard let window else { return }
        let center = NotificationCenter.default
        tokens = [
            center.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main) {
                [weak self] _ in
                Task { @MainActor in self?.screenChanged() }
            },
            center.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil,
                               queue: .main) { [weak self] _ in
                Task { @MainActor in self?.screenChanged() }
            },
            NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.willSleepNotification, object: nil,
                                                              queue: .main) { [weak self] _ in
                Task { @MainActor in self?.controller?.pause() }
            },
        ]
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            let (characters, flags, number) = (event.charactersIgnoringModifiers, event.modifierFlags,
                                               event.windowNumber)
            let handled = MainActor.assumeIsolated {
                guard let self, let window = self.window, number == window.windowNumber, window.isKeyWindow else {
                    return false
                }
                return self.pressed(characters, flags)
            }
            return handled ? nil : event
        }
        screenChanged()
    }

    /// The subtitles over the video, kept in its bounds as the view and the video change size.
    func addSubtitles() {
        guard subtitles == nil, let overlay = contentOverlayView else { return }
        let view = SubtitleView(frame: overlay.bounds)
        overlay.addSubview(view)
        subtitles = view
        boundsWatch = observe(\.videoBounds, options: [.new]) { [weak self] _, _ in
            Task { @MainActor in self?.placeSubtitles() }
        }
    }

    /// Watches the pointer over the whole view, as the floating controls
    /// do, set once: the area follows the view's size (`inVisibleRect`).
    func followPointer() {
        guard pointerArea == nil else { return }
        let area = NSTrackingArea(rect: .zero,
                                  options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        pointerArea = area
    }

    public override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        onPointer?(true)
    }

    public override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        // AVKit's own areas tell this view too: only the whole view's counts.
        if event.trackingArea === pointerArea { onPointer?(true) }
    }

    public override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        if event.trackingArea === pointerArea { onPointer?(false) }
    }

    /// The action menu, set once: its delegate fills it as it opens.
    func addActionMenu() {
        let menu = NSMenu(title: localized("Player"))
        menu.delegate = actionMenuSource
        actionPopUpButtonMenu = menu
    }

    /// Ends the watch on `videoBounds` while the view still has its player
    /// layer: AVKit watches the layer for it, and the layer goes before the
    /// view's own properties as the view is freed, which AppKit stops the
    /// app for.
    func stopFollowingVideo() {
        boundsWatch?.invalidate()
        boundsWatch = nil
    }

    private func placeSubtitles() {
        guard let subtitles else { return }
        subtitles.video = subtitles.convert(videoBounds, from: self)
    }

    public override func layout() {
        super.layout()
        placeSubtitles()
        // The player's size in pixels: Automatic plays no stream size bigger.
        let pixels = convertToBacking(bounds).size
        controller?.setViewPixelSize(width: Int(pixels.width), height: Int(pixels.height))
    }

    /// Lets go of the observers and the key monitor.
    func stop() {
        tokens.forEach { NotificationCenter.default.removeObserver($0) }
        tokens.forEach { NSWorkspace.shared.notificationCenter.removeObserver($0) }
        tokens = []
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }

    private func screenChanged() {
        guard let screen = window?.screen else { return }
        caps?.screenChanged(ScreenFacts(screen))
    }

    // MARK: Picture in Picture

    /// Restoring brings the window to the front, where the video goes back.
    public nonisolated func playerView(
        _ playerView: AVPlayerView,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completion: @escaping (Bool) -> Void) {
        MainActor.assumeIsolated {
            if let window {
                if window.isMiniaturized { window.deminiaturize(nil) }
                window.makeKeyAndOrderFront(nil)
                NSApp.activate()
            }
        }
        completion(true)
    }

    /// Acts on a key of `PlayerKeys`; false for any other.
    private func pressed(_ characters: String?, _ flags: NSEvent.ModifierFlags) -> Bool {
        let command = !flags.intersection([.command, .control, .option]).isEmpty
        guard let characters,
              let action = PlayerKeys.action(characters, command: command), let controller
        else { return false }
        switch action {
        case .playPause:
            switch controller.state.phase {
            case .playing, .buffering: controller.pause()
            default: controller.play()
            }
        case .seek(let delta):
            controller.seek(byMs: delta)
        case .volume(let step):
            guard let player else { return false }
            player.isMuted = false
            player.volume = min(max(player.volume + step, 0), 1)
        case .mute:
            player?.isMuted.toggle()
        case .fullScreen:
            window?.toggleFullScreen(nil)
        case .leaveFullScreen:
            guard let window, window.styleMask.contains(.fullScreen) else { return false }
            window.toggleFullScreen(nil)
        case .skip:
            guard controller.state.skipLabel != nil else { return false }
            controller.skip()
        case .nextSubtitle:
            guard !controller.state.subtitles.isEmpty else { return false }
            controller.cycleSubtitles()
        }
        return true
    }
}

/// Fills the player's action menu as it opens, from the state then: the
/// menu itself is made once, and the state changing while it plays (every
/// half second) costs nothing until the menu is opened again.
@MainActor
public final class ActionMenuSource: NSObject, NSMenuDelegate {
    weak var controller: PlaybackController?
    /// Find Subtitles…: the window opens the search.
    var findSubtitles: (@MainActor () -> Void)?
    /// The state the items are made from: the controller's, or a test's.
    var state: () -> PlayerState?

    init(state: (() -> PlayerState?)? = nil) {
        self.state = { nil }
        super.init()
        self.state = state ?? { [weak self] in self?.controller?.state }
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let state = state() else { return }
        for item in PlayerMenus.actionItems(state, controller: controller, findSubtitles: findSubtitles) {
            menu.addItem(item)
        }
    }
}

/// The Mac's player menus, shared by the action menu and the menu bar's Playback menu.
public enum PlayerMenus {
    /// The episodes (Previous, Next, Shuffle and the list, first as in the
    /// iPad's Options menu), Quality (the one playing checked), Audio (when
    /// there is a choice), Subtitles and their sync (when the file has
    /// some), their style (while text subtitles show), Speed, Chapters and
    /// Details.
    @MainActor
    public static func actionMenu(_ state: PlayerState, controller: PlaybackController?,
                                  findSubtitles: (@MainActor () -> Void)? = nil) -> NSMenu {
        let menu = NSMenu()
        actionItems(state, controller: controller, findSubtitles: findSubtitles).forEach { menu.addItem($0) }
        return menu
    }

    /// The action menu's items for `state`.
    @MainActor
    static func actionItems(_ state: PlayerState, controller: PlaybackController?,
                            findSubtitles: (@MainActor () -> Void)? = nil) -> [NSMenuItem] {
        let menu = NSMenu()
        if let episodes = episodesMenu(state, controller: controller) { menu.addItem(episodes) }
        let quality = NSMenuItem(title: localized("Quality"), action: nil, keyEquivalent: "")
        quality.submenu = NSMenu(title: localized("Quality"))
        for choice in state.qualities {
            let item = ClosureMenuItem(title: choice.label) { [weak controller] in
                controller?.selectQuality(choice.id)
            }
            item.state = choice.selected ? .on : .off
            item.subtitle = choice.detail
            quality.submenu?.addItem(item)
        }
        menu.addItem(quality)
        if state.audio.count > 1 {
            menu.addItem(submenu(localized("Audio"), state.audio.map { choice in
                let item = ClosureMenuItem(title: choice.label) { [weak controller] in
                    if let index = Int(choice.id) { controller?.selectAudio(index) }
                }
                item.state = choice.selected ? .on : .off
                return item
            }))
        }
        let find = state.canFindSubtitles ? findSubtitles : nil
        if !state.subtitles.isEmpty || find != nil {
            let subtitles = subtitlesMenu(state, controller: controller)
            if let find {
                if !state.subtitles.isEmpty { subtitles.submenu?.addItem(.separator()) }
                subtitles.submenu?.addItem(ClosureMenuItem(title: localized("Find Subtitles…"), run: find))
            }
            menu.addItem(subtitles)
            if state.canSyncSubtitles { menu.addItem(syncMenu(state, controller: controller)) }
            if let style = styleMenu(state, controller: controller) { menu.addItem(style) }
        }
        menu.addItem(speedMenu(state, controller: controller))
        if !state.chapters.isEmpty {
            menu.addItem(submenu(localized("Chapters"), state.chapters.map { chapter in
                let item = ClosureMenuItem(title: chapter.label) { [weak controller] in
                    controller?.jumpToChapter(chapter.index)
                }
                item.state = chapter.current ? .on : .off
                return item
            }))
        }
        let details = NSMenuItem(title: localized("Details"), action: nil, keyEquivalent: "")
        details.submenu = NSMenu(title: localized("Details"))
        for line in PlayerDetails.lines(state) {
            let item = NSMenuItem(title: localized("\(line.title): \(line.text)"), action: nil, keyEquivalent: "")
            item.isEnabled = false
            details.submenu?.addItem(item)
        }
        menu.addItem(details)
        let items = menu.items
        menu.removeAllItems()
        return items
    }

    /// Subtitles: Off and each track, the one shown checked.
    @MainActor
    public static func subtitlesMenu(_ state: PlayerState, controller: PlaybackController?) -> NSMenuItem {
        submenu(localized("Subtitles"), state.subtitles.map { choice in
            let item = ClosureMenuItem(title: choice.label) { [weak controller] in
                controller?.selectSubtitle(choice.id == MenuChoice.off ? nil : Int(choice.id))
            }
            item.state = choice.selected ? .on : .off
            item.subtitle = choice.detail
            return item
        })
    }

    /// Subtitle sync: the offset, 0.1 s earlier or later, and back to 0.
    @MainActor
    public static func syncMenu(_ state: PlayerState, controller: PlaybackController?) -> NSMenuItem {
        let offset = state.subtitleOffsetMs
        let now = NSMenuItem(title: localized("Offset: \(state.subtitleOffsetLabel)"), action: nil, keyEquivalent: "")
        now.isEnabled = false
        let reset = ClosureMenuItem(title: localized("Reset")) { [weak controller] in controller?.setSubtitleOffset(0) }
        reset.isEnabled = offset != 0
        return submenu(localized("Subtitle Sync"), [
            now,
            ClosureMenuItem(title: localized("Earlier (\(SubtitleSync.label(-SubtitleSync.stepMs)))")) { [weak controller] in
                controller?.moveSubtitles(steps: -1)
            },
            ClosureMenuItem(title: localized("Later (\(SubtitleSync.label(SubtitleSync.stepMs)))")) { [weak controller] in
                controller?.moveSubtitles(steps: 1)
            },
            reset,
        ])
    }

    /// Subtitle Style: Size, Background, Font and Position, as in Settings,
    /// the choices in use checked; `nil` unless text subtitles show.
    @MainActor
    public static func styleMenu(_ state: PlayerState, controller: PlaybackController?) -> NSMenuItem? {
        let menus = state.subtitleStyleMenus
        guard !menus.isEmpty else { return nil }
        return submenu(localized("Subtitle Style"), menus.map { menu in
            let item = submenu(menu.title, menu.choices.map { choice in
                let item = ClosureMenuItem(title: choice.label) { [weak controller] in
                    controller?.setSubtitleStyle(menu.kind, choice.id)
                }
                item.state = choice.selected ? .on : .off
                return item
            })
            item.subtitle = menu.summary
            return item
        })
    }

    /// Speed, 0.5× to 2×, the one playing checked.
    @MainActor
    public static func speedMenu(_ state: PlayerState, controller: PlaybackController?) -> NSMenuItem {
        let item = submenu(localized("Speed"), state.speeds.map { choice in
            let item = ClosureMenuItem(title: choice.label) { [weak controller] in
                if let speed = PlaybackSpeeds.speed(id: choice.id) { controller?.setSpeed(speed) }
            }
            item.state = choice.selected ? .on : .off
            return item
        })
        item.subtitle = state.speedLabel
        return item
    }

    /// Previous, Next and Shuffle, then the season's episodes or the queue's
    /// entries under where it is ("3 of 40"), the one playing checked and
    /// those a queue played dimmed; `nil` when there is nothing of them.
    @MainActor
    static func episodesMenu(_ state: PlayerState, controller: PlaybackController?) -> NSMenuItem? {
        var moves: [NSMenuItem] = []
        if state.hasPrevious {
            moves.append(ClosureMenuItem(title: localized("Previous")) { [weak controller] in controller?.playPrevious() })
        }
        if state.hasNext {
            moves.append(ClosureMenuItem(title: localized("Next")) { [weak controller] in controller?.playNext() })
        }
        if state.canShuffle {
            let shuffle = ClosureMenuItem(title: localized("Shuffle")) { [weak controller] in controller?.toggleShuffle() }
            shuffle.state = state.shuffling ? .on : .off
            moves.append(shuffle)
        }
        let list = state.episodes
        let entries: [NSMenuItem] = (list?.entries ?? []).map { entry in
            // One a queue played has nothing to run, so the menu dims it.
            let item: NSMenuItem = entry.played
                ? NSMenuItem(title: entry.title, action: nil, keyEquivalent: "")
                : ClosureMenuItem(title: entry.title) { [weak controller] in controller?.play(entry) }
            item.isEnabled = !entry.played
            item.subtitle = entry.detail.isEmpty ? nil : entry.detail
            item.state = entry.current ? .on : .off
            return item
        }
        guard !moves.isEmpty || !entries.isEmpty else { return nil }
        var items = moves
        if !entries.isEmpty {
            if !moves.isEmpty { items.append(.separator()) }
            if let position = list?.position { items.append(.sectionHeader(title: position)) }
            items += entries
        }
        return submenu(list?.title ?? localized("Episodes"), items)
    }

    private static func submenu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.submenu = NSMenu(title: title)
        items.forEach { item.submenu?.addItem($0) }
        return item
    }
}

/// A menu item that runs a closure.
final class ClosureMenuItem: NSMenuItem {
    private let run: () -> Void

    init(title: String, run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(fire), keyEquivalent: "")
        target = self
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("not from a nib") }

    @objc private func fire() { run() }
}
#endif
