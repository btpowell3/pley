import Foundation
import PleyData
import PleyModel
import PleyPlayer

/// Live TV's Recordings view, and a show's page of it: the recordings that
/// play, in their rows (`RecordingRules.rows`), read when the view first
/// shows and again when the server says they changed or were watched.
@MainActor
public final class RecordingsModel: ObservableObject {
    public enum Status: Equatable, Sendable {
        case loading
        case ready
        case failed(String)
    }

    @Published public private(set) var status: Status = .loading
    @Published public private(set) var rows = RecordingRows()

    private let live: LiveTvRepository
    private var started = false
    private var loads = 0

    public init(live: LiveTvRepository) {
        self.live = live
    }

    /// Reads the recordings, the first time only.
    public func start() {
        guard !started else { return }
        started = true
        reload()
    }

    /// Reads the recordings again (Try again, or they changed). What shows stays until the answer comes.
    public func reload() {
        started = true
        loads += 1
        let asked = loads
        Task { [weak self] in
            guard let self else { return }
            do {
                let recordings = try await self.live.recordings()
                guard asked == self.loads else { return }
                self.rows = RecordingRules.rows(recordings)
                self.status = .ready
            } catch {
                guard asked == self.loads else { return }
                if self.status != .ready { self.status = .failed(describe(error)) }
            }
        }
    }

    /// The server said what changed: the recordings are read again once they
    /// were, and when one listed was watched, here or on another device: that
    /// names its item, and where it plays from comes with the list.
    public func heard(_ change: ServerChange?) {
        guard started, let change else { return }
        let watched = listed.contains { $0.itemId.map(change.itemIds.contains) == true }
        guard change.recordings || change.everything || watched else { return }
        reload()
    }

    /// Nothing plays at all.
    public var isEmpty: Bool { status == .ready && rows.isEmpty }

    /// The show of `group`, as last read.
    public func show(_ group: String) -> RecordingShow? {
        rows.shows.first { $0.group == group }
    }

    /// Whether the show of `group` has nothing left, now that the recordings
    /// were read: its page closes.
    public func isGone(_ group: String) -> Bool { status == .ready && show(group) == nil }

    /// What plays `recording`: its item, where it was stopped unless watched.
    public func request(_ recording: LiveRecording) -> PlayRequest? {
        RecordingRules.request(recording)
    }

    /// What plays the recording of item `itemId`, as listed.
    public func request(itemId: Int) -> PlayRequest? {
        listed.first { $0.itemId == itemId }.flatMap(RecordingRules.request)
    }

    /// Every recording listed: each is an episode of a show, or a film.
    private var listed: [LiveRecording] { rows.films + rows.shows.flatMap(\.episodes) }
}
