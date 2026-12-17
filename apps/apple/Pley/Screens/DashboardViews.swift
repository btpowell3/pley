import Charts
import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Manage server → Dashboard: what plays (stopped from here, with a message
/// for their screen), the libraries' work, the machine's load and network,
/// the transcoder, everyone's plays, the server and its storage.
struct DashboardView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: DashboardModel
    @State private var stopping: DashboardSession?
    @State private var confirmClean = false

    init(app: AppModel) {
        self.app = app
        _model = StateObject(wrappedValue: DashboardModel(app: app))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            List {
                Group {
                    if let stale = model.stale { staleSection(stale) }
                    sessionsSection
                    workSection
                    ResourcesSection(model: model)
                    TranscoderSection(model: model)
                    historySection
                    SystemSection(model: model)
                    storageSection
                }
                .themedRows()
            }
            .themedList()
            .refreshable {
                await model.open()
                await model.readActivity()
            }
        }
        .navigationTitle(AdminSection.dashboard.title)
        .task { await model.open() }
        .task { await model.keepFresh() }
        .sheet(item: $stopping) { session in
            StopSheet(session: session) { message in
                stopping = nil
                Task { await model.stop(session, message: message) }
            }
            .sheetThemed()
        }
        .confirmationDialog(DashboardWords.cleanUpTitle, isPresented: $confirmClean, titleVisibility: .visible) {
            Button(DashboardWords.cleanUp) { Task { await model.cleanUp() } }
        } message: {
            Text(DashboardWords.cleanUpBody)
        }
    }

    private func staleSection(_ stale: DashboardStale) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 4) {
                Label(DashboardWords.staleTitle(Words.relative(stale.since)), systemImage: "exclamationmark.triangle")
                    .font(.subheadline.weight(.semibold))
                Text(DashboardWords.staleText + " " + stale.error).font(.footnote).mutedText()
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("dashboard.stale")
        }
    }

    // MARK: Now playing

    @ViewBuilder private var sessionsSection: some View {
        let sessions = model.activity.value?.sessions ?? []
        Section {
            if model.activity.value == nil {
                if case .failed(let why, _) = model.activity { Text(why).mutedText() } else { ProgressView() }
            } else if sessions.isEmpty {
                Text(DashboardWords.nobodyWatching).mutedText()
                    .accessibilityIdentifier("dashboard.nobody")
            } else {
                ForEach(sessions) { session in
                    SessionRow(app: app, model: model, session: session) { stopping = session }
                }
            }
        } header: {
            heading(DashboardWords.nowPlaying, count: sessions.count)
        }
    }

    // MARK: Libraries' work

    @ViewBuilder private var workSection: some View {
        if let activity = model.activity.value, !activity.scans.isEmpty || activity.analysis != nil
            || activity.previewsPending > 0 || activity.seasonsPending > 0 {
            Section(DashboardWords.libraryScans) {
                ForEach(activity.scans, id: \.libraryId) { scan in
                    ProgressRow(title: scan.libraryName, detail: DashboardWords.phase(scan.phase),
                                done: scan.processed, total: scan.total)
                }
                if let analysis = activity.analysis {
                    ProgressRow(title: DashboardWords.findingMarkers,
                                detail: [analysis.title, DashboardWords.fingerprints(analysis.done, analysis.total)]
                                    .joined(separator: " · "),
                                done: analysis.done, total: analysis.total)
                } else if activity.seasonsPending > 0 {
                    workLine(DashboardWords.findingMarkers, DashboardWords.seasonsLeft(activity.seasonsPending), activity)
                }
                if activity.previewsPending > 0 {
                    let running = activity.previewsRunning > 0 ? DashboardWords.atATime(activity.previewsRunning) : nil
                    workLine(DashboardWords.makingPreviews,
                             [DashboardWords.filesLeft(activity.previewsPending), running].compactMap { $0 }
                                .joined(separator: " · "), activity)
                }
            }
        }
    }

    private func workLine(_ title: String, _ detail: String, _ activity: DashboardActivity) -> some View {
        let waits = activity.libraryWork.flatMap { DashboardWords.libraryWork($0, now: Int(Date().timeIntervalSince1970)) }
        return VStack(alignment: .leading, spacing: 2) {
            Text(title)
            Text([detail, waits].compactMap { $0 }.joined(separator: " · ")).font(.footnote).mutedText()
        }
        .accessibilityElement(children: .combine)
    }

    // MARK: Recently played

    @ViewBuilder private var historySection: some View {
        Section(DashboardWords.recentlyPlayed) {
            if model.history.value == nil {
                if case .failed(let why, _) = model.history { Text(why).mutedText() } else { ProgressView() }
            } else if model.plays.isEmpty {
                Text(DashboardWords.nothingPlayed).mutedText()
            } else {
                ForEach(model.plays) { play in
                    VStack(alignment: .leading, spacing: 2) {
                        HistoryRowView(app: app, row: play.row) { app.shell.open(play.row.opens) }
                        Text(play.user).font(.caption.weight(.semibold)).mutedText()
                            .padding(.leading, 56)
                    }
                    .swipeActions {
                        Button(role: .destructive) {
                            Task { await model.removePlay(play.id) }
                        } label: {
                            Label(DashboardWords.remove(play.row.title), systemImage: "trash")
                        }
                        .disabled(model.removing.contains(play.id))
                    }
                    .accessibilityAction(named: DashboardWords.remove(play.row.title)) {
                        Task { await model.removePlay(play.id) }
                    }
                }
                if model.canLoadMore {
                    Button {
                        Task { await model.loadMore() }
                    } label: {
                        HStack {
                            Text(DashboardWords.showMore)
                            if model.loadingMore { ProgressView().padding(.leading, 6) }
                        }
                    }
                    .disabled(model.loadingMore)
                    .accessibilityIdentifier("dashboard.history.more")
                }
            }
        }
    }

    // MARK: Storage

    @ViewBuilder private var storageSection: some View {
        Section {
            if let storage = model.storage.value {
                LabeledContent(DashboardWords.pictures) {
                    VStack(alignment: .trailing) {
                        Text(Words.bytes(storage.blobBytes))
                        Text(DashboardWords.storedOnce(storage.blobs)).font(.caption).mutedText()
                    }
                }
                LabeledContent(DashboardWords.generated) {
                    VStack(alignment: .trailing) {
                        Text(Words.bytes(storage.mediaBytes))
                        Text(DashboardWords.previewsOf(storage.mediaFolders)).font(.caption).mutedText()
                    }
                }
                LabeledContent(DashboardWords.cache) {
                    VStack(alignment: .trailing) {
                        Text(Words.bytes(storage.cacheBytes))
                        Text(DashboardWords.safeToDelete).font(.caption).mutedText()
                    }
                }
                Button(DashboardWords.cleanUp) { confirmClean = true }
                    .disabled(model.busy > 0)
                    .accessibilityIdentifier("dashboard.cleanUp")
            } else if case .failed(let why, _) = model.storage {
                Text(why).mutedText()
            } else {
                ProgressView()
            }
        } header: {
            Text(DashboardWords.storage)
        }
    }

    private func heading(_ title: String, count: Int) -> some View {
        HStack {
            Text(title)
            if count > 0 { Text(DashboardWords.number(count)).mutedText() }
        }
    }
}

/// Someone's playback: what it is, who and where, how it plays, its place
/// moving on while it plays, and Stop.
private struct SessionRow: View {
    let app: AppModel
    @ObservedObject var model: DashboardModel
    let session: DashboardSession
    let stop: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 12) {
                ServerImage(app: app, paths: DashboardWords.sessionArt(session.item), width: 96,
                            title: session.item.title, kind: session.item.kind)
                    .frame(width: 96, height: 54)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.medium)).lineLimit(2)
                    Text([session.username, session.device].compactMap { $0 }.filter { !$0.isEmpty }
                        .joined(separator: " · "))
                        .font(.subheadline).mutedText().lineLimit(1)
                    Text(how).font(.caption).mutedText().lineLimit(2)
                }
                Spacer(minLength: 0)
                Button(role: .destructive, action: stop) {
                    Image(systemName: "stop.circle")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(DashboardWords.stopLabel(title, session.username, device: session.device))
                .accessibilityIdentifier("dashboard.stop.\(session.sessionId)")
            }
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let at = session.position(receivedAtMs: model.activityAtMs, nowMs: model.clockMs())
                let duration = session.item.durationMs ?? 0
                VStack(alignment: .leading, spacing: 2) {
                    if duration > 0 {
                        ProgressView(value: Double(min(at, duration)), total: Double(duration))
                    }
                    Text([Words.clock(ms: at), duration > 0 ? Words.clock(ms: duration) : nil].compactMap { $0 }
                        .joined(separator: " / "))
                        .font(.caption.monospacedDigit()).mutedText()
                }
            }
            if let transcode = session.transcode, session.method != .direct {
                let summary = DashboardWords.transcodeSummary(transcode)
                Text(summary.isEmpty ? DashboardWords.preparing : summary)
                    .font(.caption).mutedText()
                if let error = transcode.lastError, !error.isEmpty {
                    Text(error).font(.caption).dangerText()
                }
            }
        }
        .padding(.vertical, 4)
    }

    /// The show for an episode ("Severance · S1 · E2"), else the title.
    private var title: String {
        let item = session.item
        guard item.kind == .episode, let show = item.grandparentTitle, !show.isEmpty else { return item.title }
        return [show, Words.episodeLabel(season: item.parentIndex, episode: item.index)]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// "Pley app · Playing · Transcode".
    private var how: String {
        [DashboardWords.player(session.player), DashboardWords.state(session.state), DashboardWords.method(session.method)]
            .compactMap { $0 }.joined(separator: " · ")
    }
}

/// Stopping someone's playback: their player shows the message, where it shows one.
private struct StopSheet: View {
    let session: DashboardSession
    let stop: (String) -> Void
    @State private var message = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    Section {
                        Text(DashboardWords.stopsFor(session.item.title, session.username))
                    }
                    if session.showsStopMessage {
                        Section {
                            TextField(DashboardWords.stopMessage, text: $message, axis: .vertical)
                                .lineLimit(1...4)
                                .accessibilityIdentifier("dashboard.stop.message")
                        } footer: {
                            Text(DashboardWords.stopMessageHint)
                        }
                    }
                }
                .themedRows()
            }
            .themedList()
            .navigationTitle(DashboardWords.stopTitle)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(AdminWords.cancel) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(DashboardWords.stop, role: .destructive) { stop(message) }
                        .accessibilityIdentifier("dashboard.stop.confirm")
                }
            }
        }
        .presentationDetents([.medium])
    }
}

/// A piece of work with its progress: "Movies · Analyzing media", 120 of 400.
private struct ProgressRow: View {
    let title: String
    let detail: String
    let done: Int
    let total: Int

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                Spacer()
                if total > 0 {
                    Text(verbatim: "\(DashboardWords.number(done)) / \(DashboardWords.number(total))")
                        .font(.caption.monospacedDigit()).mutedText()
                }
            }
            Text(detail).font(.footnote).mutedText()
            if total > 0 {
                ProgressView(value: Double(min(done, total)), total: Double(total))
            } else {
                ProgressView(value: nil as Double?).progressViewStyle(.linear)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

// MARK: Resources

/// The processors, memory and network over the last five minutes, Pley's
/// share and the machine's, and who Pley is sending to.
private struct ResourcesSection: View {
    @ObservedObject var model: DashboardModel

    var body: some View {
        Section(DashboardWords.resources) {
            switch model.resources {
            case .loading:
                ProgressView()
            case .failed(let why, nil):
                Text(DashboardWords.couldntRead(why)).mutedText()
            default:
                if let resources = model.resources.value {
                    if !resources.available {
                        Text(DashboardWords.unmeasurable).mutedText()
                    } else {
                        charts(resources)
                    }
                }
            }
        }
    }

    @ViewBuilder private func charts(_ r: SystemResources) -> some View {
        let samples = r.samples
        ResourceChart(title: DashboardWords.cpu, detail: DashboardWords.processors(r.cpus), samples: samples,
                      top: 100, pley: { $0.pleyCpu }, machine: { $0.cpu }, received: nil,
                      text: { DashboardWords.percent($0) })
        let memory = Double(max(r.memoryTotal, 1))
        ResourceChart(title: DashboardWords.memory, detail: DashboardWords.inAll(Words.bytes(r.memoryTotal)),
                      samples: samples, top: memory, pley: { Double($0.pleyMemory) }, machine: { Double($0.memory) },
                      received: nil, text: { Words.bytes(Int($0)) })
        if r.chartsNetwork {
            let top = Double(DashboardWords.networkScale(samples))
            let peak = samples.map { max($0.netIn, $0.netOut, $0.pleyOut) }.max() ?? 0
            ResourceChart(title: DashboardWords.network, detail: DashboardWords.fastest(DashboardWords.speed(peak)),
                          samples: samples, top: top, pley: { Double($0.pleyOut) }, machine: { Double($0.netOut) },
                          received: { Double($0.netIn) }, text: { DashboardWords.speed(Int($0)) })
            ClientsList(clients: r.clients ?? [])
        }
    }
}

/// One measure over five minutes: Pley's, the machine's, and for the
/// network what it received, with the latest values above.
private struct ResourceChart: View {
    let title: String
    let detail: String
    let samples: [ResourceSample]
    let top: Double
    let pley: (ResourceSample) -> Double
    let machine: (ResourceSample) -> Double
    let received: ((ResourceSample) -> Double)?
    let text: (Double) -> String

    // The chart's own names for its values, never shown.
    private static let timeKey = String("time")
    private static let valueKey = String("value")
    private static let seriesKey = String("series")

    private struct Point: Identifiable {
        let id: String
        let series: String
        let at: Date
        let value: Double
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.headline)
                Spacer()
                Text(detail).font(.caption).mutedText()
            }
            if let latest = samples.last {
                HStack(spacing: 12) {
                    ForEach(series, id: \.name) { line in
                        HStack(spacing: 4) {
                            Circle().fill(line.color).frame(width: 8, height: 8)
                            Text(verbatim: "\(line.name) \(text(line.value(latest)))").font(.caption.monospacedDigit())
                        }
                    }
                }
            }
            Chart(points) { point in
                LineMark(x: .value(Self.timeKey, point.at), y: .value(Self.valueKey, point.value))
                    .foregroundStyle(by: .value(Self.seriesKey, point.series))
                    .interpolationMethod(.monotone)
            }
            .chartForegroundStyleScale(domain: series.map(\.name), range: series.map(\.color))
            .chartLegend(.hidden)
            .chartYScale(domain: 0...max(top, 1))
            .chartYAxis(.hidden)
            .chartXAxis(.hidden)
            .frame(height: 90)
            HStack {
                Text(DashboardWords.fiveMinutesAgo)
                Spacer()
                Text(DashboardWords.rightNow)
            }
            .font(.caption2).mutedText()
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    private var series: [(name: String, color: Color, value: (ResourceSample) -> Double)] {
        var out: [(name: String, color: Color, value: (ResourceSample) -> Double)] = [
            ("Pley", .accentColor, pley),
            (received == nil ? DashboardWords.machine : DashboardWords.upload, .secondary, machine),
        ]
        if let received { out.append((DashboardWords.download, .teal, received)) }
        return out
    }

    private var points: [Point] {
        series.flatMap { line in
            samples.map { sample in
                Point(id: "\(line.name)\(sample.at)", series: line.name,
                      at: Date(timeIntervalSince1970: Double(sample.at) / 1000), value: line.value(sample))
            }
        }
    }

    private var spoken: String {
        guard let latest = samples.last else { return "\(title), \(detail)" }
        return ([title, detail] + series.map { "\($0.name) \(text($0.value(latest)))" }).joined(separator: ", ")
    }
}

/// Who Pley is sending to now, the busiest first, with their share.
private struct ClientsList: View {
    let clients: [NetworkClient]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(DashboardWords.clients).font(.headline)
                Spacer()
                Text(DashboardWords.clientCount(clients.count)).font(.caption).mutedText()
            }
            if clients.isEmpty {
                Text(DashboardWords.noClients).font(.footnote).mutedText()
            } else {
                let total = max(clients.reduce(0) { $0 + $1.sent }, 1)
                ForEach(Array(clients.enumerated()), id: \.offset) { _, client in
                    let parts = [client.user, client.device, client.address].compactMap { $0 }.filter { !$0.isEmpty }
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text(parts.first ?? DashboardWords.others).lineLimit(1)
                            Spacer()
                            Text(DashboardWords.speed(client.sent)).font(.caption.monospacedDigit())
                        }
                        if parts.count > 1 {
                            Text(parts.dropFirst().joined(separator: " · ")).font(.caption).mutedText()
                                .lineLimit(1)
                        }
                        ProgressView(value: Double(client.sent), total: Double(total))
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

// MARK: Transcoder

/// The transcoder as the server found it, its live numbers and its jobs.
private struct TranscoderSection: View {
    @ObservedObject var model: DashboardModel

    var body: some View {
        Section(DashboardWords.transcoderTitle) {
            if let info = model.system.value?.transcoder {
                AdminValueRow(label: DashboardWords.status,
                              value: [info.available ? DashboardWords.available : DashboardWords.unavailable,
                                      info.managed ? DashboardWords.managed : DashboardWords.external]
                                .joined(separator: " · "))
                if let error = info.error, !error.isEmpty { Text(error).font(.footnote).dangerText() }
                if let version = info.version {
                    AdminValueRow(label: DashboardWords.version,
                                  value: DashboardWords.versionLabel(version, commit: info.commit))
                }
                if let url = info.url { AdminValueRow(label: DashboardWords.url, value: url) }
                if let ffmpeg = info.ffmpegVersion { AdminValueRow(label: "ffmpeg", value: ffmpeg) }
                AdminValueRow(label: DashboardWords.encoders,
                              value: info.encoders.isEmpty ? DashboardWords.none : info.encoders.joined(separator: ", "))
                if let active = info.activeEncoder { AdminValueRow(label: DashboardWords.activeEncoder, value: active) }
                AdminValueRow(label: DashboardWords.hwAccel,
                              value: info.hwaccels.isEmpty ? DashboardWords.none : info.hwaccels.joined(separator: ", "))
                AdminValueRow(label: DashboardWords.toneMapping,
                              value: info.tonemapping.isEmpty ? DashboardWords.notAvailable
                                : info.tonemapping.joined(separator: ", "))
                AdminValueRow(label: "Dolby Vision",
                              value: info.dolbyVision ? DashboardWords.supported : DashboardWords.notSupported)
            }
            switch model.transcoder {
            case .failed(let why, nil):
                Text(DashboardWords.transcoderUnavailable(why)).mutedText()
            default:
                if let status = model.transcoder.value { live(status) } else { ProgressView() }
            }
        }
    }

    @ViewBuilder private func live(_ status: TranscoderStatus) -> some View {
        let c = status.counters
        AdminValueRow(label: DashboardWords.jobs, value: DashboardWords.jobCount(status.jobs.count, status.maxJobs))
        AdminValueRow(label: DashboardWords.runningJobs,
                      value: [DashboardWords.number(status.runningProcesses), DashboardWords.created(c.jobsCreated)]
                        .joined(separator: " · "))
        if status.maxHwJobs > 0 {
            AdminValueRow(label: DashboardWords.hwSessions, value: "\(DashboardWords.number(status.hwProcesses)) / \(DashboardWords.number(status.maxHwJobs))")
        }
        AdminValueRow(label: DashboardWords.segmentsServed,
                      value: [DashboardWords.number(c.segmentsServed), DashboardWords.produced(c.segmentsProduced)]
                        .joined(separator: " · "))
        AdminValueRow(label: DashboardWords.dataServed,
                      value: [Words.bytes(c.bytesServed), DashboardWords.onDisk(Words.bytes(status.workDirBytes))]
                        .joined(separator: " · "))
        AdminValueRow(label: DashboardWords.probes,
                      value: [DashboardWords.number(c.probes),
                              DashboardWords.thumbsAndSubs(c.thumbnails, c.subtitleExtractions)].joined(separator: " · "))
        AdminValueRow(label: DashboardWords.failures,
                      value: DashboardWords.number(c.jobsFailed + c.processFailures + c.probeFailures))
        if status.jobs.isEmpty {
            Text(DashboardWords.noJobs).mutedText()
        } else {
            ForEach(status.jobs) { job in
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(job.label ?? job.id).lineLimit(1)
                        Spacer()
                        Text(DashboardWords.job(job.state)).font(.caption).mutedText()
                    }
                    let parts = [job.owner, DashboardWords.transcodeSummary(job.info),
                                 job.restarts > 0 ? DashboardWords.restarts(job.restarts) : nil,
                                 DashboardWords.pipeline(job.info.pipeline)?.label]
                    Text(parts.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.caption).mutedText()
                    if let error = job.info.lastError, !error.isEmpty {
                        Text(error).font(.caption).dangerText()
                    }
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}

// MARK: System

/// The server: where it runs, its version, how long it has run, its data
/// folder, the database's health and what the libraries hold.
private struct SystemSection: View {
    @ObservedObject var model: DashboardModel

    var body: some View {
        Section(DashboardWords.system) {
            switch model.system {
            case .loading:
                ProgressView()
            case .failed(let why, nil):
                Text(DashboardWords.couldntLoadSystem + ": " + why).mutedText()
            default:
                if let system = model.system.value { rows(system) }
            }
        }
    }

    @ViewBuilder private func rows(_ s: SystemInfo) -> some View {
        if s.databaseOk == false {
            VStack(alignment: .leading, spacing: 4) {
                Label(DashboardWords.damaged, systemImage: "exclamationmark.octagon").dangerText()
                Text(DashboardWords.damagedHint(s.databaseProblem ?? "")).font(.footnote)
            }
            .accessibilityElement(children: .combine)
        }
        AdminValueRow(label: DashboardWords.version, value: DashboardWords.versionLabel(s.version, commit: s.commit))
        AdminValueRow(label: DashboardWords.platform, value: "\(s.os) \(s.arch)")
        AdminValueRow(label: DashboardWords.uptime, value: DashboardWords.uptime(s.uptimeSecs))
        AdminValueRow(label: DashboardWords.dataDirectory, value: s.dataDir)
        let c = s.counts
        AdminValueRow(label: DashboardWords.movies, value: DashboardWords.number(c.movies))
        AdminValueRow(label: DashboardWords.shows,
                      value: [DashboardWords.number(c.shows), DashboardWords.episodes(c.episodes)].joined(separator: " · "))
        AdminValueRow(label: DashboardWords.artists,
                      value: [DashboardWords.number(c.artists), DashboardWords.albums(c.albums)].joined(separator: " · "))
        AdminValueRow(label: DashboardWords.tracks, value: DashboardWords.number(c.tracks))
        AdminValueRow(label: DashboardWords.files,
                      value: [DashboardWords.number(c.files), DashboardWords.libraries(c.libraries)].joined(separator: " · "))
        AdminValueRow(label: DashboardWords.users, value: DashboardWords.number(c.users))
    }
}
