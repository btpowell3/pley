import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// What opens Make a Mix: what the server's mixes offer, and the music
/// library whose artists are listed first.
struct MixRequest: Identifiable {
    let info: MixInfo
    let libraryId: Int
    /// The music libraries to pick from (Listen's); a library's page lists its own alone.
    var libraries: [Library] = []
    var id: Int { libraryId }
}

/// Make a Mix (`MixModel`), as the web's window: what it does, the artists
/// picked (each a chip that puts it back), what the mix is for when an AI
/// service makes it, its length, and every artist of the library, which
/// the search narrows. Make the Mix opens the playlist made.
struct MakeMixSheet: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: MixModel
    @Environment(\.dismiss) private var dismiss

    init(app: AppModel, request: MixRequest) {
        self.app = app
        _model = StateObject(wrappedValue: MixModel(app: app, info: request.info, libraryId: request.libraryId,
                                                    libraries: request.libraries))
    }

    var body: some View {
        NavigationStack {
            form
                .navigationTitle("Make a Mix")
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .searchable(text: $model.search, prompt: Text("Find an Artist"))
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                            .disabled(model.busy)
                            .accessibilityIdentifier("mix.cancel")
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        if model.busy {
                            ProgressView().accessibilityLabel("Making the mix…")
                        } else {
                            Button("Make the Mix") { make() }
                                .disabled(!model.canMake)
                                .accessibilityIdentifier("mix.make")
                        }
                    }
                }
                .interactiveDismissDisabled(model.busy)
                .task { await model.load() }
        }
        #if os(iOS)
        .presentationDetents([.large])
        #else
        .frame(minWidth: 440, idealWidth: 480, minHeight: 520, idealHeight: 640)
        #endif
    }

    private var form: some View {
        Form {
            Section {
                chosen
            } footer: {
                Text(model.explanation)
            }
            if model.libraries.count > 1 {
                Picker("Library", selection: Binding(get: { model.libraryId },
                                                     set: { id in Task { await model.select(library: id) } })) {
                    ForEach(model.libraries) { library in
                        Text(library.name).tag(library.id)
                    }
                }
                .accessibilityIdentifier("mix.library")
            }
            if model.info.ai {
                Section {
                    TextField("A long drive at night", text: $model.prompt)
                        .onValueChange(of: model.prompt) { words in
                            let cut = MixModel.limited(words)
                            if cut != words { model.prompt = cut }
                        }
                        .accessibilityIdentifier("mix.prompt")
                } header: {
                    Text("What's It For?")
                } footer: {
                    Text("Optional. Only these words and the songs' names, albums and artists are sent to the AI service.")
                }
            }
            Picker("Length", selection: $model.length) {
                ForEach(model.lengths, id: \.self) { length in
                    Text(MixModel.songs(length)).tag(length)
                }
            }
            .accessibilityIdentifier("mix.length")
            if let failure = model.failure {
                Text(asSentence(failure)).font(.footnote).dangerText()
            }
            Section("Artists") {
                artists
            }
        }
        #if os(macOS)
        .formStyle(.grouped)
        #endif
    }

    /// The artists picked, each putting it back; else how many may be.
    @ViewBuilder private var chosen: some View {
        if model.chosen.isEmpty {
            Text(localized("Pick up to \(model.most) artists"))
                .foregroundStyle(.secondary)
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(model.chosen, id: \.self) { id in
                        let name = model.name(id)
                        Button { model.toggle(id) } label: {
                            HStack(spacing: 4) {
                                Text(name)
                                Image(systemName: "xmark").font(.caption.weight(.semibold))
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(Color.accentColor.opacity(0.15), in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(localized("Remove \(name)"))
                        .accessibilityIdentifier("mix.chosen.\(id)")
                    }
                }
            }
        }
    }

    @ViewBuilder private var artists: some View {
        if model.artists == nil {
            ProgressView().frame(maxWidth: .infinity)
        } else if model.shown.isEmpty {
            Text(model.search.isEmpty ? localized("No artists yet.") : localized("No artist by that name."))
                .foregroundStyle(.secondary)
        } else {
            ForEach(model.shown) { artist in
                let on = model.isChosen(artist.id)
                Button { model.toggle(artist.id) } label: {
                    HStack {
                        Text(artist.title).foregroundStyle(.primary)
                        Spacer(minLength: 8)
                        if on {
                            Image(systemName: "checkmark").foregroundStyle(Color.accentColor)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(model.isFull(artist.id))
                .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
                .accessibilityIdentifier("mix.artist.\(artist.id)")
            }
        }
    }

    private func make() {
        Task {
            guard let id = await model.make() else { return }
            dismiss()
            app.shell.open(.playlist(id))
        }
    }
}
