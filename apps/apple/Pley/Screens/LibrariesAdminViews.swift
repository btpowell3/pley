import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Manage server → Libraries: every library in the order everyone sees
/// them in, dragged to reorder (Edit), scanned one or all, with their
/// progress; one opens its page, Add library a new one's.
struct LibrariesAdminView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: LibrariesAdminModel
    /// The theme, for the swipe action's fill.
    @Environment(\.palette) private var palette

    init(app: AppModel) {
        self.app = app
        _model = StateObject(wrappedValue: LibrariesAdminModel(app: app))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            AdminLoaded(load: model.libraries, retry: model.open) { libraries in
                if libraries.isEmpty {
                    StateView(kind: .empty(symbol: "books.vertical", text: LibraryAdmin.emptyDescription,
                                           action: (LibraryAdmin.add, { app.shell.open(.adminLibrary(nil)) })))
                } else {
                    list(libraries)
                }
            }
            .toolbar {
                #if os(iOS)
                ToolbarItem(placement: .topBarTrailing) { EditButton() }
                #endif
                ToolbarItem(placement: .primaryAction) {
                    Menu {
                        Button(LibraryAdmin.add, systemImage: "plus") { app.shell.open(.adminLibrary(nil)) }
                            .accessibilityIdentifier("libraries.add")
                        Button(LibraryAdmin.scanAll, systemImage: "arrow.clockwise") { Task { await model.scanAll() } }
                            .disabled(model.busy > 0)
                            .accessibilityIdentifier("libraries.scanAll")
                    } label: {
                        Image(systemName: "ellipsis.circle").accessibilityLabel(LibraryAdmin.title)
                    }
                }
            }
        }
        .navigationTitle(LibraryAdmin.title)
        .task { await model.open() }
        .task { await model.watchScans() }
    }

    private func list(_ libraries: [Library]) -> some View {
        List {
            Group {
                Section {
                    ForEach(libraries) { library in
                        NavigationLink(value: Screen.adminLibrary(library.id)) {
                            LibraryAdminRow(library: library,
                                            scan: LibraryAdmin.scan(of: library.id, in: model.scans.value ?? []),
                                            scanning: model.scanning.contains(library.id))
                        }
                        .swipeActions {
                            Button(LibraryAdmin.scan, systemImage: "arrow.clockwise") {
                                Task { await model.scan(library, force: false) }
                            }
                            .tint(palette.whiteWordsFill)
                        }
                        .contextMenu {
                            Button(LibraryAdmin.scan, systemImage: "arrow.clockwise") {
                                Task { await model.scan(library, force: false) }
                            }
                            Button(LibraryAdmin.forceRescan, systemImage: "arrow.triangle.2.circlepath") {
                                Task { await model.scan(library, force: true) }
                            }
                        }
                        .accessibilityAction(named: LibraryAdmin.scanLibrary(library.name)) {
                            Task { await model.scan(library, force: false) }
                        }
                        .accessibilityAction(named: LibraryAdmin.moveUp(library.name)) {
                            Task { await model.move(library.id, by: -1) }
                        }
                        .accessibilityAction(named: LibraryAdmin.moveDown(library.name)) {
                            Task { await model.move(library.id, by: 1) }
                        }
                        .accessibilityIdentifier("libraries.row.\(library.id)")
                    }
                    .onMove { from, to in
                        guard let start = from.first else { return }
                        Task { await model.move(from: start, to: to > start ? to - 1 : to) }
                    }
                } header: {
                    Text(LibraryAdmin.description)
                } footer: {
                    Text(LibraryAdmin.sharedOrder)
                }
            }
            .themedRows()
        }
        .themedList()
        .refreshable { await model.open() }
    }
}

/// A library: its name, type and count, when it was scanned, or its scan's progress.
private struct LibraryAdminRow: View {
    let library: Library
    let scan: ScanStatus?
    let scanning: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(library.name).font(.body.weight(.medium))
            Text([LibraryAdmin.kindName(library.category), LibraryAdmin.count(library), scanned]
                .joined(separator: " · "))
                .font(.footnote).mutedText()
            if scanning { ScanProgress(scan: scan) }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    private var scanned: String {
        library.scannedAt.map { LibraryAdmin.scanned(Words.relative($0)) } ?? LibraryAdmin.neverScanned
    }
}

/// A scan under way: its phase and how far it got.
private struct ScanProgress: View {
    let scan: ScanStatus?

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Text(scan.map { DashboardWords.phase($0.phase) } ?? LibraryAdmin.scanningNow)
                Spacer()
                if let scan, scan.total > 0 {
                    Text(LibraryAdmin.progress(scan.processed, scan.total)).monospacedDigit()
                }
            }
            .font(.caption).mutedText()
            if let scan, scan.total > 0 {
                ProgressView(value: Double(min(scan.processed, scan.total)), total: Double(scan.total))
            } else {
                ProgressView(value: nil as Double?).progressViewStyle(.linear)
            }
        }
    }
}

/// A library's page, or a new one's: its type (a new one's), name and
/// folders, picked on the server or typed, saved together; Mixed, which
/// makes a movie or TV library a mixed one, for good once saved, a warning
/// while it is chosen and not saved, and a type for each of its folders;
/// for a film or mixed library, Make collections from TMDB, which asks
/// before turning them off; then scanning, a full rescan and deleting it.
struct LibraryAdminView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: LibraryAdminModel
    @State private var typed = ""
    @State private var picking = false
    @State private var confirmOff = false
    @State private var confirmDelete = false

    init(app: AppModel, libraryId: Int?) {
        self.app = app
        _model = StateObject(wrappedValue: LibraryAdminModel(app: app, libraryId: libraryId))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            AdminLoaded(load: model.library, retry: model.open) { library in
                if let form = model.form { page(form, library) } else { ProgressView() }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.isNew ? LibraryAdmin.add : LibraryAdmin.saveChanges) {
                        if model.asksFirst { confirmOff = true } else { Task { await model.save() } }
                    }
                    .disabled(model.busy > 0 || model.form == nil || !model.changed)
                    .accessibilityIdentifier("library.save")
                }
            }
        }
        .navigationTitle(model.isNew ? LibraryAdmin.add : (model.library.value??.name).map(LibraryAdmin.editTitle) ?? "")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { await model.open() }
        .task { await model.watchScans() }
        .onValueChange(of: model.finished) { finished in if finished { app.shell.back() } }
        .sheet(isPresented: $picking) {
            FolderPickerSheet(browser: FolderBrowser(api: { try await model.api() }),
                              start: model.form?.paths.last) { path in
                model.addPath(path)
            }
            .sheetThemed()
        }
        .confirmationDialog(LibraryAdmin.tmdbCollectionsOffTitle, isPresented: $confirmOff, titleVisibility: .visible) {
            Button(LibraryAdmin.tmdbCollectionsOffConfirm, role: .destructive) { Task { await model.save() } }
        } message: {
            Text(LibraryAdmin.tmdbCollectionsOffMessage(model.form?.name ?? ""))
        }
        .confirmationDialog(LibraryAdmin.deleteTitle, isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(AdminWords.delete, role: .destructive) { Task { await model.delete() } }
        } message: {
            Text(LibraryAdmin.deleteMessage(model.library.value??.name ?? ""))
        }
    }

    private var form: Binding<LibraryForm> {
        Binding(get: { model.form ?? LibraryForm() }, set: { model.form = $0 })
    }

    @ViewBuilder private func page(_ shown: LibraryForm, _ library: Library?) -> some View {
        Form {
            Group {
                Section {
                    if model.isNew {
                        Picker(LibraryAdmin.type, selection: form.category) {
                            ForEach(model.kinds, id: \.self) { kind in
                                Text(LibraryAdmin.kindName(kind)).tag(kind)
                            }
                        }
                        .accessibilityIdentifier("library.kind")
                    }
                    TextField(LibraryAdmin.name, text: form.name, prompt: Text(LibraryAdmin.kindName(shown.category)))
                        .accessibilityIdentifier("library.name")
                    if model.offersMixed {
                        Toggle(LibraryAdmin.mixed, isOn: mixed)
                            .disabled(model.savedMixed)
                            .accessibilityIdentifier("library.mixed")
                    }
                } footer: {
                    if model.offersMixed {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(LibraryAdmin.mixedHint)
                            if model.mixedForGood {
                                Text(LibraryAdmin.mixedForGood)
                                    .accessibilityIdentifier("library.mixedForGood")
                            }
                        }
                    }
                }
                if model.warnsOfMixed {
                    Section {
                        Label(LibraryAdmin.mixedWarning, systemImage: "exclamationmark.triangle")
                            .accessibilityIdentifier("library.mixedWarning")
                    }
                }
                Section {
                    ForEach(shown.paths, id: \.self) { path in
                        folderRow(path, shown)
                            .swipeActions {
                                Button(LibraryAdmin.removePath(path), systemImage: "minus.circle", role: .destructive) {
                                    model.removePath(path)
                                }
                            }
                            .accessibilityAction(named: LibraryAdmin.removePath(path)) { model.removePath(path) }
                    }
                    Button(LibraryAdmin.browse) { picking = true }
                        .accessibilityIdentifier("library.browse")
                    HStack {
                        TextField(LibraryAdmin.folderPath, text: $typed, prompt: Text(LibraryAdmin.typePath))
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            #endif
                            .onSubmit(addTyped)
                            .accessibilityIdentifier("library.path")
                        Button(LibraryAdmin.addPath, action: addTyped)
                            .disabled(typed.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                    if shown.noFolder {
                        Text(LibraryAdmin.atLeastOneFolder).dangerText()
                            .accessibilityIdentifier("library.noFolder")
                    }
                } header: {
                    Text(LibraryAdmin.folders)
                } footer: {
                    Text(LibraryAdmin.foldersHint(shown.category))
                }
                if shown.holdsFilms {
                    Section {
                        Toggle(LibraryAdmin.tmdbCollections, isOn: form.tmdbCollections)
                            .accessibilityIdentifier("library.tmdbCollections")
                    } footer: {
                        Text(LibraryAdmin.tmdbCollectionsHint)
                    }
                }
                if let library {
                    Section {
                        if model.scanning {
                            ScanProgress(scan: model.scan)
                        }
                        Button(LibraryAdmin.scan) { Task { await model.scanNow(force: false) } }
                            .disabled(model.busy > 0)
                            .accessibilityIdentifier("library.scan")
                        Button(LibraryAdmin.forceRescan) { Task { await model.scanNow(force: true) } }
                            .disabled(model.busy > 0)
                    } footer: {
                        Text(library.scannedAt.map { LibraryAdmin.scanned(Words.relative($0)) }
                             ?? LibraryAdmin.neverScanned)
                    }
                    Section {
                        Button(LibraryAdmin.deleteLibrary, role: .destructive) { confirmDelete = true }
                            .disabled(model.busy > 0)
                            .accessibilityIdentifier("library.delete")
                    }
                }
            }
            .themedRows()
        }
        .themedList()
    }

    private var mixed: Binding<Bool> {
        Binding(get: { model.form?.mixed ?? false }, set: { model.form?.setMixed($0) })
    }

    /// A folder's path, over what it holds in a mixed library.
    @ViewBuilder private func folderRow(_ path: String, _ shown: LibraryForm) -> some View {
        if shown.mixed {
            VStack(alignment: .leading, spacing: 4) {
                Text(path).textSelection(.enabled)
                Picker(LibraryAdmin.type, selection: Binding(get: { shown.folderKind(of: path) },
                                                             set: { model.form?.setFolderKind($0, of: path) })) {
                    ForEach(LibraryAdmin.folderKinds, id: \.self) { kind in
                        Text(LibraryAdmin.folderKindName(kind)).tag(kind)
                    }
                }
                .pickerStyle(.menu)
                .accessibilityLabel(LibraryAdmin.folderType(path))
                .accessibilityIdentifier("library.folderKind")
            }
        } else {
            Text(path).textSelection(.enabled)
        }
    }

    private func addTyped() {
        model.addPath(typed)
        typed = ""
    }
}

/// Picking a folder on the server: its drives and places to start from,
/// then folders, tapped or typed; Select chooses the one shown.
struct FolderPickerSheet: View {
    @StateObject private var browser: FolderBrowser
    let start: String?
    let chose: (String) -> Void
    @State private var typed = ""
    @Environment(\.dismiss) private var dismiss

    init(browser: FolderBrowser, start: String?, chose: @escaping (String) -> Void) {
        _browser = StateObject(wrappedValue: browser)
        self.start = start
        self.chose = chose
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        HStack {
                            TextField(LibraryAdmin.folderPath, text: $typed, prompt: Text(FolderBrowser.placeholder))
                                .autocorrectionDisabled()
                                #if os(iOS)
                                .textInputAutocapitalization(.never)
                                #endif
                                .onSubmit { browser.go(typed) }
                            Button(FolderBrowser.go) { browser.go(typed) }
                        }
                    }
                    Section {
                        if !browser.atRoots {
                            Button(FolderBrowser.upOneLevel, systemImage: "arrow.up") { browser.up() }
                            Button(FolderBrowser.backToTop, systemImage: "arrow.up.to.line") { browser.go(nil) }
                        }
                        switch browser.listing {
                        case .loading:
                            ProgressView()
                        case .failed(let why, _):
                            Text(why).mutedText()
                        case .ready(let listing):
                            if listing.entries.isEmpty {
                                Text(FolderBrowser.empty).mutedText()
                            }
                            ForEach(listing.entries) { entry in
                                Button {
                                    browser.go(entry.path)
                                } label: {
                                    Label(entry.name, systemImage: "folder")
                                }
                                .accessibilityIdentifier("folders.entry.\(entry.name)")
                            }
                        }
                    } header: {
                        if let path = browser.path { Text(path).textCase(nil) }
                    }
                }
                .themedRows()
            }
            .themedList()
            .navigationTitle(FolderBrowser.title)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(AdminWords.cancel) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(FolderBrowser.select) {
                        if let chosen = browser.chosen { chose(chosen) }
                        dismiss()
                    }
                    .disabled(browser.chosen == nil)
                    .accessibilityIdentifier("folders.select")
                }
            }
        }
        .onAppear { if case .loading = browser.listing { browser.go(start) } }
    }
}
