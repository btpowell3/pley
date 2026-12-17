#if os(iOS) || os(tvOS)
import PleyPlayer
import PleySubtitles
import UIKit

/// The player's menus as UIKit makes them: on iPhone and iPad behind the
/// Options button, on Apple TV in the transport bar. The choice in use has
/// a checkmark for its picture, not the `.on` state: a checked row would
/// lose its second line ("The file as it is"). VoiceOver hears it as
/// "Original, The file as it is, selected".
@MainActor
public enum PlayerMenus {
    /// What a menu's rows do.
    public struct Actions {
        public var quality: @MainActor (String) -> Void = { _ in }
        public var audio: @MainActor (Int) -> Void = { _ in }
        /// `nil`: Off.
        public var subtitle: @MainActor (Int?) -> Void = { _ in }
        /// The sync, a step of 0.1 s earlier (−1) or later (+1).
        public var moveSubtitles: @MainActor (Int) -> Void = { _ in }
        public var resetSubtitleSync: @MainActor () -> Void = {}
        public var chapter: @MainActor (Int) -> Void = { _ in }
        public var speed: @MainActor (Double) -> Void = { _ in }
        /// A Subtitle style menu's choice: Size, Background, Font or Position.
        public var subtitleStyle: @MainActor (SubtitleStyleMenu.Kind, String) -> Void = { _, _ in }
        /// Find Subtitles…: the screen opens the search; `nil` leaves it out.
        public var findSubtitles: (@MainActor () -> Void)?
        public var previous: @MainActor () -> Void = {}
        public var next: @MainActor () -> Void = {}
        public var shuffle: @MainActor () -> Void = {}
        /// A pick from the list of episodes or the queue.
        public var episode: @MainActor (EpisodeEntry) -> Void = { _ in }

        public init() {}

        /// The rows acting on `controller`.
        @MainActor
        public init(_ controller: PlaybackController?) {
            quality = { [weak controller] in controller?.selectQuality($0) }
            audio = { [weak controller] in controller?.selectAudio($0) }
            subtitle = { [weak controller] in controller?.selectSubtitle($0) }
            moveSubtitles = { [weak controller] in controller?.moveSubtitles(steps: $0) }
            resetSubtitleSync = { [weak controller] in controller?.setSubtitleOffset(0) }
            chapter = { [weak controller] in controller?.jumpToChapter($0) }
            speed = { [weak controller] in controller?.setSpeed($0) }
            subtitleStyle = { [weak controller] in controller?.setSubtitleStyle($0, $1) }
            previous = { [weak controller] in controller?.playPrevious() }
            next = { [weak controller] in controller?.playNext() }
            shuffle = { [weak controller] in controller?.toggleShuffle() }
            episode = { [weak controller] in controller?.play($0) }
        }
    }

    /// One choice: its label, its second line, a checkmark when it is in use.
    public static func row(_ choice: MenuChoice, keepsMenu: Bool = false,
                           _ handler: @escaping @MainActor () -> Void) -> UIAction {
        let action = UIAction(title: choice.label, image: choice.selected ? UIImage(systemName: "checkmark") : nil,
                              attributes: keepsMenu ? .keepsMenuPresented : []) { _ in handler() }
        action.subtitle = choice.detail
        if choice.selected {
            action.accessibilityLabel = [choice.label, choice.detail, localized("selected")].compactMap { $0 }
                .joined(separator: ", ")
        }
        return action
    }

    /// Quality: each choice with its second line, the one playing checked.
    public static func quality(_ choices: [MenuChoice], _ actions: Actions) -> UIMenu {
        UIMenu(title: localized("Quality"), image: UIImage(systemName: "slider.horizontal.3"),
               children: choices.map { choice in row(choice) { actions.quality(choice.id) } })
    }

    /// Audio, the track playing checked.
    public static func audio(_ choices: [MenuChoice], _ actions: Actions) -> UIMenu {
        UIMenu(title: localized("Audio"), image: UIImage(systemName: "speaker.wave.2"), children: choices.map { choice in
            row(choice) { if let index = Int(choice.id) { actions.audio(index) } }
        })
    }

    /// Subtitles: Off and each track, the one shown checked, then the sync
    /// (0.1 s earlier or later, kept open while it is moved, and back to 0)
    /// when they can be moved, the style while text subtitles show, and
    /// last Find Subtitles… while it streams.
    public static func subtitles(_ state: PlayerState, _ actions: Actions) -> UIMenu {
        let tracks = state.subtitles.map { choice in
            row(choice) { actions.subtitle(choice.id == MenuChoice.off ? nil : Int(choice.id)) }
        }
        var children: [UIMenuElement] = tracks.isEmpty ? [] : [UIMenu(title: "", options: .displayInline,
                                                                      children: tracks)]
        if state.canSyncSubtitles {
            children.append(subtitleSync(state, actions))
        }
        if let style = subtitleStyle(state, actions) { children.append(style) }
        if let find = findSubtitles(state, actions) { children.append(find) }
        return UIMenu(title: localized("Subtitles"), image: UIImage(systemName: "captions.bubble"), children: children)
    }

    /// Find Subtitles…, while the file streams from the server and the screen can open the search.
    public static func findSubtitles(_ state: PlayerState, _ actions: Actions) -> UIAction? {
        guard state.canFindSubtitles, let find = actions.findSubtitles else { return nil }
        return UIAction(title: localized("Find Subtitles…"), image: UIImage(systemName: "magnifyingglass")) { _ in find() }
    }

    /// Speed, 0.5× to 2×, the one playing checked, with it as the menu's second line.
    public static func speed(_ state: PlayerState, _ actions: Actions) -> UIMenu {
        UIMenu(title: localized("Speed"), subtitle: state.speedLabel, image: UIImage(systemName: "gauge.with.dots.needle.67percent"),
               children: state.speeds.map { choice in
                   row(choice) { if let speed = PlaybackSpeeds.speed(id: choice.id) { actions.speed(speed) } }
               })
    }

    /// The subtitle sync, with the offset as its second line.
    public static func subtitleSync(_ state: PlayerState, _ actions: Actions) -> UIMenu {
        UIMenu(title: localized("Subtitle sync"), subtitle: state.subtitleOffsetLabel, image: UIImage(systemName: "timer"),
               children: [
                   UIAction(title: localized("Earlier"), subtitle: SubtitleSync.label(-SubtitleSync.stepMs), attributes: .keepsMenuPresented) { _ in
                       actions.moveSubtitles(-1)
                   },
                   UIAction(title: localized("Later"), subtitle: SubtitleSync.label(SubtitleSync.stepMs), attributes: .keepsMenuPresented) { _ in
                       actions.moveSubtitles(1)
                   },
                   UIAction(title: localized("Reset"), attributes: state.subtitleOffsetMs == 0 ? .disabled : []) { _ in
                       actions.resetSubtitleSync()
                   },
               ])
    }

    /// Subtitle style: Size, Background, Font and Position, as in Settings,
    /// each with its choice as its second line; `nil` unless text subtitles
    /// show, since pictures keep their own look.
    public static func subtitleStyle(_ state: PlayerState, _ actions: Actions) -> UIMenu? {
        let menus = state.subtitleStyleMenus
        guard !menus.isEmpty else { return nil }
        return UIMenu(title: localized("Subtitle style"), image: UIImage(systemName: "textformat.size"),
                      children: menus.map { menu in
                          UIMenu(title: menu.title, subtitle: menu.summary, children: menu.choices.map { choice in
                              row(choice) { actions.subtitleStyle(menu.kind, choice.id) }
                          })
                      })
    }

    /// The chapters, the one playing checked.
    public static func chapters(_ chapters: [ChapterChoice], _ actions: Actions) -> UIMenu {
        UIMenu(title: localized("Chapters"), image: UIImage(systemName: "list.bullet"), children: chapters.map { chapter in
            row(MenuChoice(id: String(chapter.index), label: chapter.label, selected: chapter.current)) {
                actions.chapter(chapter.index)
            }
        })
    }

    /// What the Episodes menu shows, so it is made again only when that changes.
    public struct EpisodesKey: Equatable {
        var hasPrevious = false
        var hasNext = false
        var canShuffle = false
        var shuffling = false
        var list: EpisodeList?

        public init() {}

        public init(_ state: PlayerState) {
            hasPrevious = state.hasPrevious
            hasNext = state.hasNext
            canShuffle = state.canShuffle
            shuffling = state.shuffling
            list = state.episodes
        }
    }

    /// Previous, Next and Shuffle, then the season's episodes or the queue's
    /// entries, the one playing checked and those a queue played dimmed
    /// (the web's Episodes button); `nil` when there is nothing of them.
    public static func episodes(_ state: PlayerState, _ actions: Actions) -> UIMenu? {
        var moves: [UIMenuElement] = []
        if state.hasPrevious {
            moves.append(UIAction(title: localized("Previous"), image: UIImage(systemName: "backward.end")) { _ in
                actions.previous()
            })
        }
        if state.hasNext {
            moves.append(UIAction(title: localized("Next"), image: UIImage(systemName: "forward.end")) { _ in
                actions.next()
            })
        }
        if state.canShuffle {
            let shuffle = UIAction(title: localized("Shuffle"), image: UIImage(systemName: "shuffle")) { _ in
                actions.shuffle()
            }
            shuffle.state = state.shuffling ? .on : .off
            moves.append(shuffle)
        }
        let list = state.episodes
        let entries: [UIMenuElement] = (list?.entries ?? []).map { entry in
            let action = UIAction(title: entry.title, image: entry.current ? UIImage(systemName: "checkmark") : nil,
                                  attributes: entry.played ? .disabled : []) { _ in actions.episode(entry) }
            action.subtitle = entry.detail.isEmpty ? nil : entry.detail
            if entry.current {
                action.accessibilityLabel = [entry.title, entry.detail, localized("selected")]
                    .filter { !$0.isEmpty }.joined(separator: ", ")
            }
            return action
        }
        guard !moves.isEmpty || !entries.isEmpty else { return nil }
        var children: [UIMenuElement] = []
        if !moves.isEmpty { children.append(UIMenu(title: "", options: .displayInline, children: moves)) }
        if !entries.isEmpty {
            children.append(UIMenu(title: list?.position ?? "", options: .displayInline, children: entries))
        }
        return UIMenu(title: list?.title ?? localized("Episodes"), image: UIImage(systemName: "list.bullet.rectangle"),
                      children: children)
    }

    #if os(iOS)
    /// The iPhone's and iPad's Options menu: the episodes (Previous, Next,
    /// Shuffle and the list), Quality, Audio and Subtitles (Find Subtitles…
    /// last) as sections, then the subtitle sync and style, Speed, the
    /// chapters and the details.
    public static func options(_ state: PlayerState, _ actions: Actions) -> UIMenu {
        var children: [UIMenuElement] = episodes(state, actions).map { [$0] } ?? []
        children.append(section(quality(state.qualities, actions)))
        if state.audio.count > 1 { children.append(section(audio(state.audio, actions))) }
        let find = findSubtitles(state, actions)
        if !state.subtitles.isEmpty || find != nil {
            let tracks: [UIMenuElement] = state.subtitles.map { choice in
                row(choice) { actions.subtitle(choice.id == MenuChoice.off ? nil : Int(choice.id)) }
            } + [find].compactMap { $0 }
            children.append(UIMenu(title: localized("Subtitles"), options: .displayInline, children: tracks))
            if state.canSyncSubtitles { children.append(subtitleSync(state, actions)) }
            if let style = subtitleStyle(state, actions) { children.append(style) }
        }
        children.append(speed(state, actions))
        if !state.chapters.isEmpty { children.append(chapters(state.chapters, actions)) }
        let details = PlayerDetails.lines(state).map { line in
            UIAction(title: line.title, subtitle: line.text, attributes: .disabled) { _ in }
        }
        children.append(UIMenu(title: localized("Details"), options: .displayInline, children: details))
        return UIMenu(title: "", children: children)
    }

    /// `menu` as a titled section of a larger one.
    private static func section(_ menu: UIMenu) -> UIMenu {
        UIMenu(title: menu.title, options: .displayInline, children: menu.children)
    }
    #endif
}

#if os(iOS)
import SwiftUI

/// The Options button over the iPhone's and iPad's player: UIKit's menu
/// (`PlayerMenus.options`), made again whenever what it shows changes, also
/// while it is open, so the sync's offset moves as it is changed.
public struct PlayerOptionsButton: UIViewRepresentable {
    let state: PlayerState
    let actions: PlayerMenus.Actions
    let onTap: () -> Void

    public init(state: PlayerState, actions: PlayerMenus.Actions, onTap: @escaping () -> Void = {}) {
        self.state = state
        self.actions = actions
        self.onTap = onTap
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeUIView(context: Context) -> UIButton {
        var look = UIButton.Configuration.plain()
        look.image = UIImage(systemName: "ellipsis",
                             withConfiguration: UIImage.SymbolConfiguration(textStyle: .body, scale: .large))
        look.baseForegroundColor = .white
        look.background.visualEffect = UIBlurEffect(style: .systemUltraThinMaterial)
        look.cornerStyle = .capsule
        let button = UIButton(configuration: look)
        button.showsMenuAsPrimaryAction = true
        button.accessibilityLabel = localized("Options")
        button.accessibilityIdentifier = "player.options"
        button.addAction(UIAction { [weak coordinator = context.coordinator] _ in coordinator?.onTap() },
                         for: .menuActionTriggered)
        return button
    }

    public func updateUIView(_ button: UIButton, context: Context) {
        let coordinator = context.coordinator
        coordinator.onTap = onTap
        let key = MenuKey(state)
        guard coordinator.shown != key else { return }
        coordinator.shown = key
        let menu = PlayerMenus.options(state, actions)
        button.menu = menu
        // Open: the menu showing follows too.
        button.contextMenuInteraction?.updateVisibleMenu { _ in menu }
    }

    public final class Coordinator {
        var onTap: () -> Void = {}
        var shown: MenuKey?
    }

    /// What the menu shows, so it is made again only when that changes (not
    /// at each position update).
    struct MenuKey: Equatable {
        var qualities: [MenuChoice]
        var audio: [MenuChoice]
        var subtitles: [MenuChoice]
        var offsetMs: Int
        var canSync: Bool
        var chapters: [ChapterChoice]
        var details: [PlayerDetails.Line]
        var speed: Double
        var canFind: Bool
        var style: [SubtitleStyleMenu]
        var episodes: PlayerMenus.EpisodesKey

        init(_ state: PlayerState) {
            episodes = PlayerMenus.EpisodesKey(state)
            qualities = state.qualities
            audio = state.audio
            subtitles = state.subtitles
            offsetMs = state.subtitleOffsetMs
            canSync = state.canSyncSubtitles
            chapters = state.chapters
            details = PlayerDetails.lines(state)
            speed = state.speed
            canFind = state.canFindSubtitles
            style = state.subtitleStyleMenus
        }
    }
}
#endif
#endif
