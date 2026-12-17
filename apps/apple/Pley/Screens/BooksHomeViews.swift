import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Listen's Audiobooks side, a home of its own for books: a search field, the profile's listening today and its streak, Continue
/// Listening with each book's time left, the books downloaded with what
/// they take, then each library's rows and the libraries.
struct BooksHome: View {
    @ObservedObject var app: AppModel
    @ObservedObject var model: ListenModel
    let libraryList: AnyView
    private let layout = WideLayout()
    @ScaledMetric(relativeTo: .body) private var typeScale: CGFloat = 1
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.palette) private var palette

    private var gutter: CGFloat { Metrics.gutter(regular: layout.wide) }
    private var coverWidth: CGFloat {
        Metrics.tileWidth(.square, regular: layout.wide) * min(max(typeScale, 1), Metrics.maxTileScale)
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Metrics.rowSpacing) {
                searchField
                if let results = model.bookResults {
                    found(results)
                } else {
                    stats
                    if !model.continueListening.isEmpty { continueListening }
                    if !model.downloadedBooks.isEmpty { downloaded }
                    ForEach(model.bookRows) { hub in
                        TileRow(app: app, key: hub.key, title: hub.title, shape: .square,
                                tiles: hub.items.map { Tile($0, shape: .square) },
                                seeAll: ShellModel.seeAll(hub).map { screen in { app.shell.open(screen) } },
                                prefix: "listen.books") { app.shell.open(item: $0.item) }
                    }
                    libraryList
                    if model.booksEmpty {
                        Text(ListenModel.noBooksTitle)
                            .mutedText()
                            .frame(maxWidth: .infinity)
                            .padding(.top, 40)
                    }
                }
            }
            .padding(.vertical)
        }
        .refreshable { await model.load() }
        .task(id: model.bookQuery) {
            // Asked once typing stops for a moment.
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            await model.searchBooks()
        }
        .accessibilityIdentifier("listen.books")
    }

    // MARK: Search

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").mutedText().accessibilityHidden(true)
            TextField(ListenModel.searchPrompt, text: $model.bookQuery)
                .textFieldStyle(.plain)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .onSubmit { Task { await model.searchBooks() } }
                .accessibilityIdentifier("listen.books.search")
            if !model.bookQuery.isEmpty {
                Button { model.bookQuery = "" } label: {
                    Image(systemName: "xmark.circle.fill").mutedText()
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(.quaternary, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .padding(.horizontal, gutter)
    }

    @ViewBuilder private func found(_ results: [Tile]) -> some View {
        if let why = model.bookSearchFailure {
            StateView(kind: .failed(title: localized("Search failed"), why: why) {
                Task { await model.searchBooks() }
            })
            .padding(.top, 40)
        } else if results.isEmpty {
            Text(ListenModel.noBooksFound(model.bookQuery.trimmingCharacters(in: .whitespacesAndNewlines)))
                .mutedText()
                .frame(maxWidth: .infinity)
                .padding(.top, 40)
        } else {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: coverWidth), spacing: Metrics.tileSpacing, alignment: .top)],
                      alignment: .leading, spacing: 18) {
                ForEach(results) { tile in
                    ArtworkTile(app: app, tile: tile, width: coverWidth) { app.shell.open(item: tile.item) }
                }
            }
            .padding(.horizontal, gutter)
            .accessibilityIdentifier("listen.books.results")
        }
    }

    // MARK: Listening Time and Streak

    private var stats: some View {
        let stats = ListeningStats(app.listening, now: Date())
        let stack = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 12))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        return stack {
            card {
                // The title alone on its line, as the streak's: beside Today it wrapped on a phone.
                Text(ListeningStats.timeTitle).font(.subheadline.weight(.semibold)).mutedText()
                if stats.today.isEmpty {
                    Label {
                        Text(ListeningStats.nothingYet).font(.subheadline).mutedText()
                    } icon: {
                        Image(systemName: "clock.fill")
                    }
                } else {
                    HStack(spacing: 4) {
                        Label {
                            Text(stats.today).font(.title2.bold()).lineLimit(1).minimumScaleFactor(0.7)
                        } icon: {
                            Image(systemName: "clock.fill")
                        }
                        Spacer(minLength: 4)
                        Text(ListeningStats.todayLabel)
                            .font(.caption.weight(.semibold))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .overlay(Capsule().strokeBorder(.tertiary))
                            .fixedSize()
                    }
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(stats.timeSpoken)
            .accessibilityIdentifier("listen.books.time")
            card {
                Text(ListeningStats.streakTitle).font(.subheadline.weight(.semibold)).mutedText()
                Label {
                    Text(stats.streak).font(.title2.bold())
                } icon: {
                    Image(systemName: "calendar")
                }
                HStack(spacing: 4) {
                    ForEach(stats.week) { day in
                        Text(day.letter)
                            .font(.caption2.weight(.bold))
                            .frame(width: 18, height: 18)
                            .foregroundStyle(day.listened ? palette[.accentFg] : palette[.muted])
                            .background {
                                if day.listened {
                                    Circle().fill(.tint)
                                } else {
                                    Circle().strokeBorder(day.today ? AnyShapeStyle(.tint) : AnyShapeStyle(.tertiary))
                                }
                            }
                            .accessibilityLabel(day.spoken)
                    }
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("listen.books.streak")
        }
        // Side by side, the two cards are as tall as the taller.
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, gutter)
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 10) { content() }
            .padding(14)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(palette[.surface], in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    // MARK: Rows

    /// A row's title; with an action, a button with a chevron. Without one
    /// it is plain words: a disabled button would draw them dimmed.
    @ViewBuilder private func heading(_ title: String, action: (() -> Void)?) -> some View {
        if let action {
            Button(action: action) {
                HStack(spacing: 6) {
                    Text(title).font(.title2.bold())
                    Image(systemName: "chevron.right").font(.headline).mutedText()
                }
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(.isHeader)
            .padding(.horizontal, gutter)
        } else {
            Text(title)
                .font(.title2.bold())
                .accessibilityAddTraits(.isHeader)
                .padding(.horizontal, gutter)
        }
    }

    private var continueListening: some View {
        VStack(alignment: .leading, spacing: 10) {
            heading(ListenModel.continueListeningTitle, action: nil)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.tileSpacing) {
                    ForEach(model.continueListening) { card in
                        Button { app.shell.open(item: card.tile.item) } label: {
                            cover(caption: card.caption) {
                                ServerImage(app: app, paths: card.tile.pictures, width: coverWidth, symbol: "book",
                                            title: card.tile.title, kind: .audiobook)
                            } badge: {
                                ProgressRing(fraction: card.fraction)
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(card.spoken)
                        .accessibilityHint("Opens its page")
                        .accessibilityIdentifier("listen.books.continue.\(card.id)")
                    }
                }
                .padding(.horizontal, gutter)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("listen.books.continue")
    }

    private var downloaded: some View {
        VStack(alignment: .leading, spacing: 10) {
            heading(ListenModel.downloadedTitle) { app.shell.open(.downloads) }
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.tileSpacing) {
                    ForEach(model.downloadedBooks) { row in
                        Button { app.shell.open(.book(row.entry.itemId)) } label: {
                            cover(caption: row.status) {
                                LocalPicture(url: row.entry.image)
                            } badge: {
                                if let progress = row.progress { ProgressRing(fraction: progress) }
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(row.accessibilityLabel)
                        .accessibilityHint("Opens its page")
                        .accessibilityIdentifier("listen.books.downloaded.\(row.id)")
                    }
                }
                .padding(.horizontal, gutter)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("listen.books.downloaded")
    }

    /// A square cover with a badge in its corner and a line under it.
    private func cover<Picture: View, Badge: View>(caption: String, @ViewBuilder picture: () -> Picture,
                                                   @ViewBuilder badge: () -> Badge) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            picture()
                .frame(width: coverWidth, height: coverWidth)
                .clipShape(RoundedRectangle(cornerRadius: Metrics.corner, style: .continuous))
                .overlay(alignment: .topTrailing) { badge().padding(6) }
            Text(caption.isEmpty ? " " : caption)
                .font(.footnote)
                .mutedText()
                .lineLimit(1)
        }
        .frame(width: coverWidth, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// How far a book is, as a ring on its cover.
private struct ProgressRing: View {
    let fraction: Double

    var body: some View {
        ZStack {
            Circle().fill(.regularMaterial)
            Circle().stroke(.tertiary, lineWidth: 3).padding(3)
            Circle()
                .trim(from: 0, to: max(fraction, 0.02))
                .stroke(.tint, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                .rotationEffect(.degrees(-90))
                .padding(3)
        }
        .frame(width: 24, height: 24)
        .accessibilityHidden(true)
    }
}
