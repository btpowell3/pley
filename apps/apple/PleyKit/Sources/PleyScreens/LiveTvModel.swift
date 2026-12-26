import Combine
import Foundation
import PleyData
import PleyModel

/// Live TV's page (Android's `LiveTvViewModel`), shared by every device:
/// the categories (Favorites, Recently watched, All channels, the
/// regions and the other groups), the category's channels a page at a
/// time (`paging`), the guide of the pages loaded, the search, and the
/// view (guide or channels, or the recordings). The category, the view
/// (never Recordings) and the channel watched last are kept per server and
/// profile, and the list opens again on that channel (`landing`).
/// Recordings shows only while there are some: it comes and goes as the
/// server says they changed, back to the kept view when it goes. Without
/// channels but with recordings, Live TV is its Recordings alone: no
/// guide and no channels are read.
@MainActor
public final class LiveTvModel: ObservableObject {
    /// What the page shows in place of channels.
    public enum Status: Equatable, Sendable {
        case loading
        case ready
        /// Not open to this profile: what to say.
        case notAllowed
        /// No channels at all yet.
        case noChannels
        case failed(String)
    }

    @Published public private(set) var status: Status = .loading
    @Published public private(set) var groups = LiveGroups()
    @Published public private(set) var category: LiveCategory
    /// The view kept: the guide or the channels.
    @Published public private(set) var view: LiveViewKind
    /// The views Live TV has (`RecordingRules.tabs`); none until the summary is read.
    @Published public private(set) var tabs: [LiveTab] = []
    /// The view showing: the kept one, or Recordings.
    @Published public private(set) var tab: LiveTab
    @Published public private(set) var query = ""
    /// The guide's programs of the channels loaded, by channel.
    @Published public private(set) var programs: [Int: [LiveProgram]] = [:]
    /// The time now (unix seconds), moved every `LiveTvRules.pageTick`.
    @Published public private(set) var now: Int64
    /// Where the guide starts: the half hour before the one it is in.
    @Published public private(set) var guideStart: Int64
    /// Apple TV's guide shows two hours from here, moved half an hour at a time.
    @Published public private(set) var window: Int64
    /// The row the list opens on (the channel watched last), once known; the list scrolls to it once.
    @Published public private(set) var landing: Int?

    public let live: LiveTvRepository
    public let paging: ChannelPaging
    /// The Recordings view, read when it first shows.
    public let recordings: RecordingsModel

    private let settings: AppSettings
    private let origin: String
    private let profileId: Int
    private let clock: @Sendable () -> Int64
    private let toast: (String) -> Void
    private var guides: [String: LiveGuide] = [:]
    private var asking: Set<String> = []
    /// The guide's times in view.
    private var shownTimes: (from: Int64, to: Int64)
    private var ticking: Task<Void, Never>?
    private var lastRefresh: Int64 = 0
    private var watches: Set<AnyCancellable> = []
    private var started = false
    /// The latest reading of everything, and whether it still goes on: an
    /// older one's answer never replaces a newer one's.
    private var loads = 0
    private var loading = false
    /// The latest reading of the views alone (`refreshTabs`).
    private var tabReads = 0

    /// Apple TV's guide window.
    public static let windowSpan: Int64 = 2 * 3600

    public init(live: LiveTvRepository, settings: AppSettings, origin: String, profileId: Int,
                clock: @escaping @Sendable () -> Int64 = { Int64(Date().timeIntervalSince1970) },
                toast: @escaping (String) -> Void = { _ in }) {
        self.live = live
        self.settings = settings
        self.origin = origin
        self.profileId = profileId
        self.clock = clock
        self.toast = toast
        paging = ChannelPaging(live: live)
        recordings = RecordingsModel(live: live)
        let kept = settings.liveView(origin: origin, profileId: profileId)
        category = LiveCategory.parse(kept.category ?? LiveCategory.all.key)
        let view = kept.view.flatMap(LiveViewKind.init(rawValue:)) ?? .guide
        self.view = view
        tab = LiveTab(view)
        let now = clock()
        self.now = now
        let start = LiveTvRules.guideStart(now)
        guideStart = start
        window = start
        shownTimes = (start, start + Self.windowSpan)
        paging.$pages.sink { [weak self] pages in
            Task { @MainActor in self?.pagesChanged(pages) }
        }.store(in: &watches)
        live.$version.dropFirst().removeDuplicates().sink { [weak self] _ in
            Task { @MainActor in self?.forgetGuide() }
        }.store(in: &watches)
    }

    /// The channel watched last, as kept.
    public var keptChannel: Int? { settings.liveView(origin: origin, profileId: profileId).channel }

    /// Reads the groups and opens the category kept, on the channel watched last.
    public func start() {
        guard !started else { return }
        started = true
        reload()
        startTicking()
    }

    /// Everything read again (pull to refresh, Try again, the lineup changed).
    public func reload() {
        loads += 1
        loading = true
        let asked = loads
        Task { [weak self] in
            guard let self else { return }
            defer { if asked == self.loads { self.loading = false } }
            do {
                let summary = try await self.live.summary()
                guard asked == self.loads else { return }
                if !summary.available && summary.hasRecordings {
                    // Recordings alone: no guide and no channels to read.
                    self.tabs = RecordingRules.tabs(available: false, hasRecordings: true)
                    self.tab = .recordings
                    self.status = .ready
                    self.recordings.start()
                    return
                }
                guard summary.allowed else {
                    self.status = .notAllowed
                    return
                }
                guard summary.available || summary.channels > 0 else {
                    self.status = .noChannels
                    return
                }
                let groups = try await self.live.groups()
                guard asked == self.loads else { return }
                self.groups = groups
                // A group gone, or Favorites emptied: All channels.
                if !self.has(self.category) { self.category = .all }
                self.setTabs(hasRecordings: summary.hasRecordings)
                self.status = .ready
                await self.land()
                self.paging.show(self.category, query: self.query)
                self.live.refresh()
            } catch {
                guard asked == self.loads else { return }
                if self.status != .ready { self.status = .failed(describe(error)) }
            }
        }
    }

    /// The views of a Live TV with channels. Recordings gone while it shows: the kept view.
    private func setTabs(hasRecordings: Bool) {
        let tabs = RecordingRules.tabs(available: true, hasRecordings: hasRecordings)
        if tabs != self.tabs { self.tabs = tabs }
        if !tabs.contains(tab) { tab = LiveTab(view) }
    }

    /// The recordings changed: their view comes with the first and goes with
    /// the last, while the guide and the channels stay as they are. Live TV
    /// that has no channels, or no longer has what it showed, reads everything.
    private func refreshTabs() {
        guard started else { return }
        guard status == .ready, !loading else { return reload() }
        tabReads += 1
        let (asked, load) = (tabReads, loads)
        Task { [weak self] in
            guard let self, let summary = try? await self.live.summary(),
                  asked == self.tabReads, load == self.loads else { return }
            if self.recordingsOnly {
                if summary.available || !summary.hasRecordings { self.reload() }
            } else if summary.available {
                self.setTabs(hasRecordings: summary.hasRecordings)
            } else {
                self.reload()
            }
        }
    }

    /// Whether the categories list `category`.
    func has(_ category: LiveCategory) -> Bool {
        switch category {
        case .all, .recent, .favorites: true
        case .group(let name): groups.groups.contains { $0.name == name }
        }
    }

    /// Where the kept channel is in the category: the row the list opens on.
    private func land() async {
        guard query.isEmpty, let channel = keptChannel,
              let page = try? await live.around(category, channelId: channel),
              let index = page.channels.firstIndex(where: { $0.id == channel })
        else {
            landing = nil
            return
        }
        landing = page.offset + index
    }

    /// The list scrolled to its landing row: it isn't asked for again.
    public func landed() { landing = nil }

    /// Shows `category`'s channels, and keeps it.
    public func show(_ category: LiveCategory) {
        guard category != self.category else { return }
        self.category = category
        settings.keepLiveView(origin: origin, profileId: profileId, category: category.key)
        landing = nil
        forgetGuide()
        paging.show(category, query: query)
    }

    /// The guide or the channels, kept.
    public func show(_ view: LiveViewKind) {
        self.view = view
        tab = LiveTab(view)
        settings.keepLiveView(origin: origin, profileId: profileId, view: view.rawValue)
        if view == .guide { pagesChanged(paging.pages) }
    }

    /// A view of `tabs`: the guide and the channels are kept, Recordings never.
    public func show(tab: LiveTab) {
        guard tabs.contains(tab) else { return }
        if let view = tab.view {
            show(view)
        } else {
            self.tab = tab
            recordings.start()
        }
    }

    /// Whether Live TV is its Recordings alone: no channels to show.
    public var recordingsOnly: Bool { tabs == [.recordings] }

    /// The page's title: the category's, or Recordings'.
    public var pageTitle: String {
        status != .ready ? localized("Live TV") : tab == .recordings ? RecordingWords.tab : title
    }

    /// The server said what changed: the lineup reads everything again, the
    /// recordings which views there are, and their list once it showed.
    public func heard(_ change: ServerChange?) {
        guard let change else { return }
        if change.live || change.everything {
            reload()
        } else if change.recordings {
            refreshTabs()
        }
        recordings.heard(change)
    }

    /// Searches the category for `query` (a channel's name or number, or what's on).
    public func search(_ query: String) {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard q != self.query else { return }
        self.query = q
        forgetGuide()
        paging.show(category, query: q)
    }

    /// The groups whose names have the search in them, as quick links.
    public var foundGroups: [LiveGroup] { LiveTvRules.foundGroups(groups.groups, query: query) }

    /// The categories list's groups, by region.
    public var sections: GroupSections { LiveTvRules.groupSections(groups.groups) }

    /// The category's name, for its title.
    public var title: String { LiveTvRules.categoryName(category, groups: groups.groups) }

    /// What an empty list says: a title and a line.
    public var empty: (title: String, detail: String) {
        if !query.isEmpty {
            return (localized("No channels match"),
                    localized("No channel's name, number or program on now has “\(query)” in it."))
        }
        switch category {
        case .favorites: return (localized("No favorites yet"), localized("Star a channel to find it here."))
        case .recent:
            return (localized("Nothing watched yet"), localized("The channels you watch show here, the last first."))
        default: return (localized("No channels"), localized("No channels in this group."))
        }
    }

    /// A channel opened: kept as the one the list opens on next time.
    public func watched(_ channelId: Int) {
        settings.keepLiveView(origin: origin, profileId: profileId, channel: channelId)
    }

    /// Stars `channel` or takes its star off: at once, put back with a toast if refused.
    public func toggleFavorite(_ channel: LiveChannel) {
        let favorite = !channel.favorite
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.live.setFavorite(channel.id, favorite)
                if let groups = try? await self.live.groups() { self.groups = groups }
            } catch {
                let reason = describe(error)
                self.toast(localized("The favorite wasn't saved: \(reason)"))
            }
        }
    }

    // MARK: The guide

    /// The guide shows `from` to `to` (unix seconds): their chunks are asked for.
    public func showingTimes(from: Int64, to: Int64) {
        shownTimes = (from, to)
        loadGuide()
    }

    /// Apple TV: the guide's window moves by `slots` half hours, within the guide.
    public func moveWindow(by slots: Int) {
        let latest = guideStart + LiveTvRules.guideSpan - Self.windowSpan
        let moved = min(max(window + Int64(slots) * LiveTvRules.slot, guideStart), latest)
        guard moved != window else { return }
        window = moved
        showingTimes(from: moved, to: moved + Self.windowSpan)
    }

    /// The programs of `channel` the guide shows between `from` and `to`.
    public func programs(of channel: LiveChannel, from: Int64, to: Int64) -> [LiveProgram] {
        var list = LiveTvRules.between(programs[channel.id], from: from, to: to)
        // Before its guide is in, what the list said is on.
        if list.isEmpty, let on = channel.now, on.stop > from, on.start < to { list = [on] }
        return list
    }

    private func pagesChanged(_ pages: ChannelPages) {
        guard view == .guide else { return }
        loadGuide(pages)
    }

    private func loadGuide(_ pages: ChannelPages? = nil) {
        let pages = pages ?? paging.pages
        let chunks = LiveTvRules.chunks(start: guideStart, from: shownTimes.from, to: shownTimes.to)
        for (number, page) in pages.pages {
            let ids = page.filter(\.hasGuide).map(\.id)
            guard !ids.isEmpty else { continue }
            for chunk in chunks {
                let key = "\(number):\(chunk):\(ids.first ?? 0)"
                guard guides[key] == nil, !asking.contains(key) else { continue }
                asking.insert(key)
                Task { [weak self] in
                    guard let self else { return }
                    let guide = try? await self.live.guide(from: chunk, ids: ids)
                    guard self.asking.remove(key) != nil, let guide else { return }
                    self.guides[key] = guide
                    self.programs = LiveTvRules.merge(Array(self.guides.values))
                }
            }
        }
    }

    private func forgetGuide() {
        guides = [:]
        asking = []
        programs = [:]
        loadGuide()
    }

    // MARK: Time

    /// The page left (`false`) or came back: the clock stops while it's away.
    public func visible(_ shown: Bool) {
        if shown {
            startTicking()
        } else {
            ticking?.cancel()
        }
    }

    private func startTicking() {
        ticking?.cancel()
        ticking = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: LiveTvRules.pageTick)
                guard let self, !Task.isCancelled else { return }
                self.tick()
            }
        }
    }

    /// The time moves on: the now line and the bars; what's on is asked
    /// for again once a program on ended, at most every `refreshFloor`.
    func tick() {
        now = clock()
        let start = LiveTvRules.guideStart(now)
        if start != guideStart {
            guideStart = start
            if window < start { window = start }
        }
        let ended = paging.pages.loaded.contains { $0.now.map { $0.stop <= now } ?? false }
        if ended, now - lastRefresh >= Int64(LiveTvRules.refreshFloor.components.seconds) {
            lastRefresh = now
            live.refresh()
        }
    }

    deinit {
        ticking?.cancel()
    }
}
