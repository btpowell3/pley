import PleyModel
import PleyPlayer
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// An audiobook's page (docs/APPLE.md, Audiobooks): its cover, its series
/// and place in it, who wrote and reads it, its year, length and parts,
/// how far the profile is in it, Play (Resume, Listen again) with From the
/// start, Mark as finished and Download beside it, the summary, and its
/// chapters (a book in one file) or parts; a row plays the book from it,
/// or pauses and plays on while it is the one playing.
struct BookView: View {
    @ObservedObject private var app: AppModel
    @ObservedObject private var music: MusicPlayback
    @StateObject private var model: BookModel
    @Environment(\.dynamicTypeSize) private var typeSize
    private let layout = WideLayout()

    init(app: AppModel, itemId: Int) {
        self.app = app
        music = app.music
        _model = StateObject(wrappedValue: BookModel(app: app, itemId: itemId))
    }

    var body: some View {
        content
            .navigationTitle(model.page?.title ?? "")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .task { await model.load() }
            .reloads(app) { await model.load() }
    }

    @ViewBuilder private var content: some View {
        switch model.state {
        case .loading:
            StateView(kind: .loading)
        case .notFound:
            StateView(kind: .empty(symbol: "book", text: BookWords.notFound, action: nil))
        case .failed(let why):
            StateView(kind: .failed(title: localized("Couldn't load this audiobook"), why: why) {
                Task { await model.load() }
            })
        case .loaded:
            if let page = model.page {
                loaded(page)
            } else {
                StateView(kind: .loading)
            }
        }
    }

    private func loaded(_ page: BookPage) -> some View {
        let gutter = Metrics.gutter(regular: layout.wide)
        let size: CGFloat = layout.wide ? 240 : 180
        let stack = typeSize.isAccessibilitySize || !layout.wide
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 14))
            : AnyLayout(HStackLayout(alignment: .bottom, spacing: 24))
        return ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                stack {
                    ServerImage(app: app, paths: page.posters, width: size, symbol: "book")
                        .frame(width: size, height: size)
                        .clipShape(RoundedRectangle(cornerRadius: Metrics.corner))
                        .shadow(radius: 6, y: 2)
                        .accessibilityHidden(true)
                    heading(page)
                }
                if page.started || page.finished { progress(page) }
                actions(page)
                if let summary = page.summary {
                    Text(summary).frame(maxWidth: 760, alignment: .leading)
                }
                rows(page)
            }
            .padding(.horizontal, gutter)
            .padding(.vertical, 16)
            .frame(maxWidth: 900, alignment: .leading)
        }
        .refreshable { await model.load() }
        .accessibilityIdentifier("book.page")
    }

    private func heading(_ page: BookPage) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let series = page.series {
                Text(series).font(.subheadline.weight(.semibold)).mutedText()
            }
            Text(page.title)
                .font(.title.bold())
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("book.title")
            if let by = page.writtenBy { Text(by).font(.title3) }
            if let read = page.readBy { Text(read).mutedText() }
            if !page.facts.isEmpty { Text(page.facts).mutedText() }
            if !page.genres.isEmpty {
                Text(page.genres.joined(separator: ", ")).font(.subheadline).mutedText()
            }
        }
    }

    /// How far the profile is: a bar, the share heard and the time left, and the part it goes on from.
    private func progress(_ page: BookPage) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ProgressView(value: page.fraction)
                .frame(maxWidth: 420)
                .accessibilityHidden(true)
            let line = [page.progress, page.resumesIn].filter { !$0.isEmpty }.joined(separator: " · ")
            if !line.isEmpty {
                Text(line).font(.subheadline).mutedText()
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("book.progress")
    }

    private func actions(_ page: BookPage) -> some View {
        // Download goes under Play when the row is too narrow for it, its words on one line.
        let stack = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
            : AnyLayout(FlowLayout(spacing: 12, lineSpacing: 10))
        return stack {
            Button { Task { await model.play() } } label: {
                Label(model.playing ? localized("Pause") : page.playLabel,
                      systemImage: model.playing ? "pause.fill" : "play.fill")
                    .frame(minWidth: 120)
            }
            .buttonStyle(.themedProminent)
            .controlSize(.large)
            .disabled(!model.canPlay)
            .accessibilityIdentifier("book.play")
            Menu {
                Button { Task { await model.playFromStart() } } label: {
                    Label(BookWords.fromStart, systemImage: "backward.end")
                }
                .accessibilityIdentifier("book.fromStart")
                Button { Task { await model.markFinished(!page.finished) } } label: {
                    Label(page.finished ? BookWords.markUnfinished : BookWords.markFinished,
                          systemImage: page.finished ? "circle" : "checkmark.circle")
                }
                // The server keeps what is finished; From the start plays offline as Play does.
                .disabled(app.offline)
                .accessibilityIdentifier("book.finished")
            } label: {
                Label("More", systemImage: "ellipsis.circle")
                    .labelStyle(.iconOnly)
                    .font(.title2)
                    .frame(minWidth: 44, minHeight: 44)
            }
            .disabled(!model.canPlay)
            .accessibilityIdentifier("book.more")
            BookDownloadButton(model: model)
        }
    }

    @ViewBuilder private func rows(_ page: BookPage) -> some View {
        if page.partsLoading {
            ProgressView().frame(maxWidth: .infinity)
        } else if !page.rows.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                Text(page.rowsTitle)
                    .font(.title3.bold())
                    .padding(.bottom, 6)
                    .accessibilityAddTraits(.isHeader)
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(page.rows) { row in rowView(row) }
                }
            }
            .accessibilityIdentifier("book.rows")
        }
    }

    private func rowView(_ row: BookRow) -> some View {
        // Read here so a row follows the place as it plays.
        _ = music.state
        let current = model.isPlaying(row)
        let playing = current && music.state.playing
        return Button { Task { await model.play(row) } } label: {
            HStack(alignment: .center, spacing: 12) {
                Group {
                    if current {
                        Image(systemName: playing ? "speaker.wave.2.fill" : "speaker.fill")
                            .foregroundStyle(Color.accentColor)
                    } else if row.heard {
                        Image(systemName: "checkmark.circle.fill").mutedText()
                    } else {
                        Text((row.position + 1).formatted(.number.locale(ShownLanguage.locale))).mutedText()
                    }
                }
                .monospacedDigit()
                .frame(minWidth: 28, alignment: .trailing)
                VStack(alignment: .leading, spacing: 4) {
                    Text(row.title)
                        .foregroundStyle(current ? Color.accentColor : .primary)
                        .lineLimit(typeSize.isAccessibilitySize ? 4 : 2)
                    if row.kind == .part, row.fraction > 0, !row.heard {
                        ProgressView(value: row.fraction).frame(maxWidth: 160)
                    }
                }
                Spacer(minLength: 8)
                Text(row.duration).monospacedDigit().mutedText()
            }
            .padding(.vertical, 10)
            .padding(.horizontal, 8)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .bottom) { Divider().padding(.leading, 48) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(current
            ? (playing ? localized("\(row.spoken), playing") : localized("\(row.spoken), paused"))
            : row.spoken)
        .accessibilityValue(row.heard ? Text("Heard") : Text(verbatim: ""))
        .accessibilityHint(current ? (playing ? localized("Pauses") : localized("Plays on"))
            : localized("Plays the book from here"))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("book.row.\(row.id)")
    }
}

/// A book's Download button, as its parts' downloads are: Download book,
/// where it is with a bar, Downloaded (a menu to delete it), or why a part
/// stopped with Try again.
struct BookDownloadButton: View {
    @ObservedObject var model: BookModel

    var body: some View {
        if let state = model.downloadButton {
            switch state {
            case .download:
                Button { Task { await model.download() } } label: {
                    Label(BookWords.downloadBook, systemImage: "arrow.down.circle")
                }
                .accessibilityIdentifier("book.download")
            case .progress(let status, let fraction):
                Menu {
                    Button(DownloadWords.cancel, role: .destructive) { model.removeDownload() }
                } label: {
                    HStack(spacing: 6) {
                        ProgressView(value: fraction).frame(width: 44)
                        Text(status).lineLimit(1)
                    }
                }
                .menuStyle(.button)
                .accessibilityLabel(status)
                .accessibilityIdentifier("book.downloading")
            case .downloaded:
                Menu {
                    Button(DownloadWords.delete, role: .destructive) { model.removeDownload() }
                } label: {
                    Label(DownloadWords.downloaded, systemImage: "checkmark.circle.fill")
                }
                .menuStyle(.button)
                .accessibilityIdentifier("book.downloaded")
            case .failed(let why):
                Menu {
                    Button(DownloadWords.tryAgain) { model.retryDownload() }
                    Button(DownloadWords.delete, role: .destructive) { model.removeDownload() }
                } label: {
                    Label(DownloadWords.tryAgain, systemImage: "exclamationmark.arrow.circlepath")
                }
                .menuStyle(.button)
                .accessibilityLabel(Text(verbatim: "\(why). \(DownloadWords.tryAgain)"))
                .accessibilityIdentifier("book.downloadFailed")
            }
        }
    }
}

/// Now Playing for an audiobook (docs/APPLE.md, Audiobooks): the cover,
/// the chapter playing with the book (a link to its page) and its authors,
/// a scrubber over the chapter with the book's time left, previous and
/// next chapter, back 15 and forward 30 seconds, Play/Pause, then Speed,
/// Chapters and AirPlay.
struct BookPlayerView: View {
    let app: AppModel
    @ObservedObject var music: MusicPlayback
    @ObservedObject var progress: MusicProgress
    /// Closes the sheet (iPhone, iPad); `nil` in the Mac's window.
    var close: (() -> Void)?
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.palette) private var palette
    @State private var tab: Tab = .player

    private enum Tab { case player, chapters }

    init(app: AppModel, close: (() -> Void)?) {
        self.app = app
        music = app.music
        progress = app.music.progress
        self.close = close
    }

    var body: some View {
        let page = NowPlayingModel(music.state)
        let book = BookPlaying(music.state, positionMs: progress.positionMs)
        VStack(spacing: 0) {
            // Centered over the cover.
            tabs(book)
                .padding(.horizontal, 24)
                .padding(.top, 12)
                .padding(.bottom, 8)
            // Chapters can't stay open once there are none to list.
            switch book.entries.count > 1 ? tab : .player {
            case .player:
                ScrollView {
                    player(page, book)
                        .padding(.horizontal, 24)
                        .padding(.bottom, 16)
                        .frame(maxWidth: 560)
                        .frame(maxWidth: .infinity)
                }
            case .chapters:
                BookChaptersList(music: music, progress: progress) { tab = .player }
            }
        }
        .accessibilityAction(.escape) { close?() }
        // Esc on a keyboard closes it too, as Done does on the other players.
        .background {
            if let close {
                Button("Done", action: close)
                    .keyboardShortcut(.cancelAction)
                    .opacity(0)
                    .accessibilityHidden(true)
            }
        }
    }

    // MARK: The top

    /// Now Playing and Chapters (with where the book is among them) as
    /// pills; a book of one part without chapters has Now Playing alone, as
    /// its title. The sheet closes with a swipe down (VoiceOver's escape too),
    /// so there is no Close beside them.
    @ViewBuilder private func tabs(_ book: BookPlaying) -> some View {
        if book.entries.count > 1 {
            pills(book)
        } else {
            // Alone, a filled pill looked like a button: the title, plainly.
            Text("Now Playing")
                .font(.subheadline.weight(.semibold))
                .mutedText()
                .frame(maxWidth: .infinity, minHeight: 36)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("book.tab.player")
        }
    }

    private func pills(_ book: BookPlaying) -> some View {
        HStack(spacing: 8) {
            pill(selected: tab == .player) { tab = .player } label: {
                Label("Now Playing", systemImage: "play.circle.fill")
            }
            .accessibilityIdentifier("book.tab.player")
            pill(selected: tab == .chapters) { tab = .chapters } label: {
                HStack(spacing: 6) {
                    Label(book.entriesAreChapters ? BookWords.chapters : BookWords.parts,
                          systemImage: "list.bullet")
                    if !book.count.isEmpty {
                        Text(book.count)
                            .font(.caption.monospacedDigit())
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(.quaternary, in: Capsule())
                    }
                }
            }
            .accessibilityIdentifier("book.chapters")
        }
        .font(.subheadline.weight(.semibold))
        .frame(maxWidth: .infinity)
    }

    private func pill<Content: View>(selected: Bool, action: @escaping () -> Void,
                                     @ViewBuilder label: () -> Content) -> some View {
        Button(action: action) {
            label()
                .lineLimit(1)
                .padding(.horizontal, 14)
                .frame(minHeight: 36)
                .foregroundStyle(selected ? AnyShapeStyle(palette[.accentFg]) : AnyShapeStyle(.primary))
                .background {
                    Capsule().fill(selected ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary))
                }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    // MARK: The player

    private func player(_ page: NowPlayingModel, _ book: BookPlaying) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            art(page)
                .padding(.top, 12)
            heading(page)
                .padding(.top, 24)
            BookScrubber(music: music, progress: progress, book: book)
                .padding(.top, 24)
            controls(page, book)
                .padding(.top, 20)
            toolbar(page)
                .padding(.top, 28)
        }
    }

    private func art(_ page: NowPlayingModel) -> some View {
        ServerImage(app: app, paths: page.artPath.map { [$0] } ?? [], width: 480, symbol: "book", limit: 900)
            .aspectRatio(1, contentMode: .fit)
            .frame(maxWidth: typeSize.isAccessibilitySize ? 220 : .infinity)
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .shadow(color: .black.opacity(0.35), radius: 16, y: 8)
            .frame(maxWidth: .infinity)
            .accessibilityHidden(true)
    }

    /// The book's title and who wrote it, with More beside them.
    private func heading(_ page: NowPlayingModel) -> some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(page.title)
                    .font(.title3.weight(.semibold))
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("book.nowPlaying.book")
                if let artist = page.artist, let by = BookWords.writtenBy([artist]) {
                    Text(by).mutedText().lineLimit(1)
                }
                if let error = page.error {
                    Text(error)
                        .font(.footnote)
                        .dangerText()
                        .accessibilityIdentifier("music.nowPlaying.error")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let id = page.bookId {
                Menu {
                    Button { openBook(id) } label: {
                        Label(DownloadWords.goToPage, systemImage: "book")
                    }
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.body.weight(.bold))
                        .frame(width: 32, height: 32)
                        .background(.quaternary, in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("More")
                .accessibilityIdentifier("book.nowPlaying.more")
            }
        }
    }

    private func controls(_ page: NowPlayingModel, _ book: BookPlaying) -> some View {
        HStack(spacing: 0) {
            control("backward.end.fill", font: .title3, label: BookWords.previousChapter, id: "book.previous") {
                music.previous()
            }
            control("gobackward.15", font: .system(size: 30), label: BookWords.back(MusicPlayback.bookBack),
                    id: "book.back") { music.skip(seconds: -MusicPlayback.bookBack) }
            Button { music.toggle() } label: {
                ZStack {
                    if page.loading {
                        ProgressView().controlSize(.large)
                    } else {
                        Image(systemName: page.playing ? "pause.fill" : "play.fill")
                            .font(.system(size: 46))
                    }
                }
                .frame(width: 72, height: 72)
                .contentShape(Rectangle())
            }
            .frame(maxWidth: .infinity)
            .accessibilityLabel(page.playing ? Text("Pause") : Text("Play"))
            .accessibilityIdentifier("music.toggle")
            control("goforward.30", font: .system(size: 30), label: BookWords.forward(MusicPlayback.bookForward),
                    id: "book.forward") { music.skip(seconds: MusicPlayback.bookForward) }
            control("forward.end.fill", font: .title3, label: BookWords.nextChapter, id: "book.next") {
                music.next()
            }
            .disabled(!book.hasNext)
        }
        .buttonStyle(.plain)
        .foregroundStyle(.primary)
    }

    private func control(_ symbol: String, font: Font, label: String, id: String,
                         action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(font)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .frame(maxWidth: .infinity)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }

    /// Speed, the book's page and AirPlay, in a bar of their own.
    private func toolbar(_ page: NowPlayingModel) -> some View {
        HStack(spacing: 0) {
            Menu {
                Picker(BookWords.speed, selection: Binding(get: { music.state.speed },
                                                           set: { app.setBookSpeed($0) })) {
                    ForEach(MusicPlayback.speeds, id: \.self) { speed in
                        Text(BookWords.speedLabel(speed)).tag(speed)
                    }
                }
            } label: {
                Label(BookWords.speedLabel(music.state.speed), systemImage: "gauge.with.dots.needle.67percent")
                    .labelStyle(.titleAndIcon)
                    .font(.subheadline.weight(.semibold).monospacedDigit())
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(BookWords.speedSpoken(music.state.speed))
            .accessibilityIdentifier("book.speed")
            if let id = page.bookId {
                Button { openBook(id) } label: {
                    Image(systemName: "info.circle")
                        .font(.title3)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(DownloadWords.goToPage)
                .accessibilityIdentifier("book.nowPlaying.info")
            }
            RoutePicker(video: false, id: "music.airplay")
                .frame(width: 44, height: 44)
                .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(.quaternary, in: Capsule())
    }

    private func openBook(_ id: Int) {
        close?()
        app.shell.open(.book(id))
    }
}

/// The scrubber of a book: the chapter's name over a slim bar across the
/// chapter playing (a part with chapters), else the part, with the time
/// played and left in it, and the book's time left at its speed between.
/// A drag anywhere on it moves there; VoiceOver moves it 30 s at a time.
private struct BookScrubber: View {
    let music: MusicPlayback
    @ObservedObject var progress: MusicProgress
    let book: BookPlaying
    @State private var dragging: Double?

    var body: some View {
        let span = max(book.durationMs, 1)
        let at = Double(min(max(progress.positionMs - book.startMs, 0), span))
        let shown = dragging ?? at
        VStack(alignment: .leading, spacing: 8) {
            Text(book.title)
                .font(.footnote.weight(.semibold))
                .mutedText()
                .lineLimit(1)
                .accessibilityIdentifier("book.nowPlaying.chapter")
            GeometryReader { geometry in
                let width = max(geometry.size.width, 1)
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Capsule().fill(.tint).frame(width: width * min(max(shown / Double(span), 0), 1))
                }
                .frame(height: dragging == nil ? 6 : 10)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            dragging = min(max(value.location.x / width, 0), 1) * Double(span)
                        }
                        .onEnded { _ in
                            if let target = dragging { music.seek(toMs: book.startMs + Int(target)) }
                            dragging = nil
                        }
                )
                .animation(.easeOut(duration: 0.15), value: dragging == nil)
            }
            .frame(height: 24)
            .disabled(book.durationMs <= 0)
            .accessibilityElement()
            .accessibilityLabel("Position")
            .accessibilityValue(NowPlayingModel.spokenTime(Int(shown), book.durationMs))
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: music.skip(seconds: MusicPlayback.bookForward)
                case .decrement: music.skip(seconds: -MusicPlayback.bookBack)
                @unknown default: break
                }
            }
            .accessibilityIdentifier("music.scrubber")
            HStack {
                Text(NowPlayingModel.elapsed(Int(shown)))
                Spacer()
                Text(book.bookLeft).accessibilityIdentifier("book.left")
                Spacer()
                Text(NowPlayingModel.left(Int(shown), book.durationMs))
            }
            .font(.caption.monospacedDigit())
            .mutedText()
        }
    }
}

/// The chapters of the part playing (else the book's parts), the one
/// playing marked and shown first; a tap goes to its start and back to the player.
private struct BookChaptersList: View {
    @ObservedObject var music: MusicPlayback
    @ObservedObject var progress: MusicProgress
    let done: () -> Void

    var body: some View {
        let book = BookPlaying(music.state, positionMs: progress.positionMs)
        ScrollViewReader { proxy in
            List(book.entries) { entry in
                Button {
                    switch entry.kind {
                    case .chapter: music.jumpToChapter(entry.position)
                    case .part: music.jump(to: entry.position)
                    }
                    music.play()
                    done()
                } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "speaker.wave.2.fill")
                            .font(.caption)
                            .foregroundStyle(.tint)
                            .opacity(entry.current ? 1 : 0)
                            .accessibilityHidden(true)
                        Text(entry.title)
                            .fontWeight(entry.current ? .semibold : .regular)
                            .foregroundStyle(entry.current ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                        Spacer(minLength: 8)
                        Text(entry.duration).font(.subheadline.monospacedDigit()).mutedText()
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .id(entry.id)
                .accessibilityAddTraits(entry.current ? [.isButton, .isSelected] : .isButton)
                .accessibilityIdentifier("book.chapter.\(entry.id)")
                .themedRows()
            }
            .themedList()
            .listStyle(.plain)
            .onAppear {
                if let current = book.entries.first(where: \.current) { proxy.scrollTo(current.id, anchor: .center) }
            }
        }
    }
}
