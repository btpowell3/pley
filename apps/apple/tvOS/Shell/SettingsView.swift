import PleyData
import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Settings on Apple TV, which holds what Me holds on the other devices:
/// the profile signed in and its server, Switch profile, History, Servers
/// and Sign out, the profile's language, this device's Date format and Time
/// format, the profile's theme and its audio and subtitle defaults; then this
/// device's settings (Playback, Subtitles, Browsing, Always start as),
/// Diagnostics and About. Each row opens its choices; a change is kept at
/// once.
struct SettingsView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var me: MeModel
    @StateObject private var settings: SettingsModel
    @State private var confirmSignOut = false
    @FocusState private var focusedRow: String?

    init(app: AppModel) {
        self.app = app
        _me = StateObject(wrappedValue: MeModel(app: app))
        _settings = StateObject(wrappedValue: SettingsModel(app: app, offersCellular: false))
    }

    var body: some View {
        HStack(alignment: .top, spacing: 80) {
            VStack(spacing: 24) {
                if let user = app.user {
                    AvatarView(app: app, name: me.name, path: user.avatarUrl, color: user.avatarColor, size: 240)
                }
                Text(me.name)
                    .font(.title2.bold())
                    .accessibilityIdentifier("me.name")
                if let kind = me.kind {
                    Text(kind).foregroundStyle(.secondary)
                }
                VStack(spacing: 8) {
                    Text(me.serverName).font(.callout)
                    Text(me.serverAddress).font(.caption).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("me.server")
                Text(MeModel.webNote)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            .frame(width: 480)
            ScrollView {
                VStack(alignment: .leading, spacing: 48) {
                    account
                    language
                    appearance
                    trackDefaults
                    playback
                    subtitles
                    browsing
                    more
                }
                // Room for a row to grow with the focus, inside the column,
                // which clips so nothing scrolls over the tabs.
                .padding(.vertical, 40)
                .padding(.horizontal, 24)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, Metrics.gutter)
        .task(id: app.user?.id) {
            await me.load()
            await settings.load()
        }
        .task {
            // Made again by a pick of its own: the focus goes back to that row, which the column scrolls to.
            guard let row = RemadeFrom.row else { return }
            RemadeFrom.row = nil
            focusedRow = row
        }
        .alert("Sign out of \(app.server?.name ?? localized("this server"))?", isPresented: $confirmSignOut) {
            Button("Sign out", role: .destructive) { Task { await me.signOut() } }
            Button("Cancel", role: .cancel) {}
        }
    }

    /// What Me holds on the other devices, as rows like the settings' own:
    /// each opens its page, and Sign out asks first.
    private var account: some View {
        VStack(alignment: .leading, spacing: 20) {
            if me.canSwitch {
                ActionRow(title: localized("Switch profile"), symbol: "person.2", id: "me.switchProfile") {
                    me.switchProfile()
                }
            }
            ActionRow(title: localized("History"), symbol: "clock.arrow.circlepath", id: "me.history") {
                app.shell.open(.history)
            }
            ActionRow(title: localized("Servers"), symbol: "server.rack", id: "me.servers") { me.showServers() }
            ActionRow(title: localized("Sign out"), symbol: "rectangle.portrait.and.arrow.right", id: "me.signOut",
                      opens: false, danger: true) { confirmSignOut = true }
        }
        .focusSection()
    }

    /// The account's language: Automatic (each device's), or one of its own,
    /// for every device it signs in on, saved on the server at once; on a
    /// Pley from before languages, this device's, as the globe picks it.
    /// Right after it, this device's Date format and Time format, apart
    /// from the language: each choice is today's date or the time now as it
    /// writes them, Automatic with what it writes here.
    private var language: some View {
        let chosen = app.languageRowChoice
        let choices = AppModel.languageChoices(automatic: app.languageRowAutomatic)
        let note = app.keepsAccountLanguage
            ? localized("""
                What Pley is in for you, on every device you sign in on. \
                Automatic follows each device's language.
                """)
            : localized("What Pley is in on this device.")
        let formats = app.dateTimeFormats
        return SettingsGroup(title: localized("Language"), note: nil) {
            SettingRow(title: localized("Language"),
                       value: choices.first { $0.value == chosen }?.label ?? "", id: "settings.language",
                       choices: choices, selected: chosen, focus: $focusedRow) { choice in
                RemadeFrom.row = "settings.language"
                Task {
                    let before = app.language
                    await app.setAccountLanguage(choice)
                    // The same language, or a refusal: nothing was made again.
                    if app.language == before { RemadeFrom.row = nil }
                }
            }
            // The note is the language's, so it goes under its row, before the device's own two.
            Text(note).font(.caption).foregroundStyle(.secondary)
            SettingRow(title: localized("Date format"), value: DateFormats.label(formats.date),
                       id: "settings.dateFormat", choices: SettingsModel.dateFormats, selected: formats.date,
                       focus: $focusedRow) {
                if $0 != formats.date { RemadeFrom.row = "settings.dateFormat" }
                settings.setDateFormat($0)
            }
            SettingRow(title: localized("Time format"), value: DateFormats.label(formats.time),
                       id: "settings.timeFormat", choices: SettingsModel.timeFormats, selected: formats.time,
                       focus: $focusedRow) {
                if $0 != formats.time { RemadeFrom.row = "settings.timeFormat" }
                settings.setTimeFormat($0)
            }
        }
    }

    /// The theme and the accent over it (docs/THEMES.md): kept for this
    /// profile on this Apple TV, shown at once.
    private var appearance: some View {
        let palette = app.palette
        let accents = [nil] + PleyAccent.allCases.map(Optional.some)
        return SettingsGroup(title: localized("Appearance"),
                             note: localized("How Pley looks for you on this device. Each profile keeps its own.")) {
            SettingRow(title: localized("Theme"), symbol: "paintpalette", value: palette.theme.name,
                       id: "settings.theme", choices: PleyTheme.allCases.map { SettingChoice($0, $0.name) },
                       selected: palette.theme) { app.pick(Palette(theme: $0, accent: palette.accent)) }
            SettingRow(title: localized("Accent"), symbol: "drop", value: PleyAccent.name(palette.accent),
                       id: "settings.accent", choices: accents.map { SettingChoice($0, PleyAccent.name($0)) },
                       selected: palette.accent) { app.pick(Palette(theme: palette.theme, accent: $0)) }
        }
    }

    private var trackDefaults: some View {
        SettingsGroup(title: localized("Audio and subtitles"),
                      note: me.editable ? MeModel.modeHint(me.trackDefaults.subtitleMode) : MeModel.readOnlyNote) {
            SettingRow(title: localized("Audio language"), value: me.audioLabel, id: "me.audioLanguage",
                       choices: [SettingChoice<String?>(nil, localized("The file's default"))]
                           + MeModel.languages.map { SettingChoice<String?>($0.code, $0.name) },
                       selected: me.trackDefaults.audioLanguage) { code in Task { await me.setAudioLanguage(code) } }
            SettingRow(title: localized("Subtitles"), value: MeModel.modeLabel(me.trackDefaults.subtitleMode),
                       id: "me.subtitleMode",
                       choices: MeModel.modes.map { SettingChoice($0, MeModel.modeLabel($0)) },
                       selected: me.trackDefaults.subtitleMode) { mode in Task { await me.setSubtitleMode(mode) } }
            if me.showsSubtitleLanguage {
                SettingRow(title: localized("Subtitle language"), value: me.subtitleLanguageLabel,
                           id: "me.subtitleLanguage",
                           choices: [SettingChoice<String?>(nil, localized("Same as the audio language"))]
                               + MeModel.languages.map { SettingChoice<String?>($0.code, $0.name) },
                           selected: me.trackDefaults.subtitleLanguage) { code in
                    Task { await me.setSubtitleLanguage(code) }
                }
            }
        }
        .disabled(!me.editable || me.saving)
    }

    private var playback: some View {
        SettingsGroup(title: localized("Playback"), note: nil) {
            SettingRow(title: localized("Quality"), value: SettingsModel.qualityLabel(settings.qualityOther),
                       id: "settings.quality", choices: SettingsModel.qualities, selected: settings.qualityOther) {
                settings.setQuality($0, cellular: false)
            }
            SettingRow(title: localized("Play the next episode automatically"),
                       value: settings.autoplayNext ? localized("On") : localized("Off"),
                       id: "settings.autoplay",
                       choices: [SettingChoice(true, localized("On")), SettingChoice(false, localized("Off"))],
                       selected: settings.autoplayNext) { settings.setAutoplayNext($0) }
        }
    }

    private var subtitles: some View {
        SettingsGroup(title: localized("Subtitles"), note: localized("""
                          System uses your caption style from the Apple TV's Settings → \
                          Accessibility → Subtitles and Captioning. Position moves text subtitles only.
                          """)) {
            SettingRow(title: localized("Size"), value: settings.subtitles.size.label, id: "settings.subtitleSize",
                       choices: SettingsModel.sizes, selected: settings.subtitles.size) { settings.setSubtitleSize($0) }
            SettingRow(title: localized("Background"), value: settings.subtitles.background.label,
                       id: "settings.subtitleBackground", choices: SettingsModel.backgrounds,
                       selected: settings.subtitles.background) { settings.setSubtitleBackground($0) }
            SettingRow(title: localized("Font"), value: settings.subtitles.font.label, id: "settings.subtitleFont",
                       choices: SettingsModel.fonts, selected: settings.subtitles.font) { settings.setSubtitleFont($0) }
            SettingRow(title: localized("Position"), value: settings.subtitles.raise.label,
                       id: "settings.subtitlePosition", choices: SettingsModel.raises,
                       selected: settings.subtitles.raise) {
                settings.setSubtitleRaise($0)
            }
        }
    }

    private var browsing: some View {
        SettingsGroup(title: localized("Browsing"), note: nil) {
            SettingRow(title: localized("Grid size"), value: settings.gridDensity.label, id: "settings.gridSize",
                       choices: SettingsModel.densities, selected: settings.gridDensity) { settings.setGridDensity($0) }
            ActionRow(title: localized("Use the server's library order"), id: "settings.serverOrder", opens: false) {
                Task { await settings.useServerOrder() }
            }
            if settings.offersStartAs {
                SettingRow(title: localized("Always start as"), value: settings.startAsLabel, id: "settings.startAs",
                           choices: settings.startChoices, selected: settings.alwaysStartAs) {
                    settings.setAlwaysStartAs($0)
                }
            }
        }
    }

    private var more: some View {
        VStack(alignment: .leading, spacing: 20) {
            ActionRow(title: localized("Diagnostics"), symbol: "stethoscope", id: "settings.diagnostics") {
                app.shell.open(.diagnostics)
            }
            ActionRow(title: localized("About Pley"), symbol: "info.circle", id: "settings.about") {
                app.shell.open(.about)
            }
        }
        .focusSection()
    }
}

/// A group of rows under its heading, with a note under it: words in the
/// language shown (`localized`).
private struct SettingsGroup<Content: View>: View {
    let title: String
    let note: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text(title)
                .font(.headline)
                .foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            content
            if let note {
                Text(note).font(.caption).foregroundStyle(.secondary)
            }
        }
        .focusSection()
    }
}

/// The row a pick of Language, Date format or Time format came from. The
/// pick makes the app's views again (RootView's `.id`), Settings with them,
/// and the Settings made again puts the focus back on that row.
@MainActor
private enum RemadeFrom {
    static var row: String?
}

/// A setting as a wide button saying its value; Select opens its choices
/// in the system's list, the current one ticked.
private struct SettingRow<Value: Hashable & Sendable>: View {
    let title: String
    /// Its symbol, before the title.
    var symbol: String?
    let value: String
    let id: String
    let choices: [SettingChoice<Value>]
    let selected: Value
    /// Settings' focus, naming the row by its `id`, for a row whose pick makes Settings again.
    var focus: FocusState<String?>.Binding?
    let pick: (Value) -> Void
    @State private var open = false

    var body: some View {
        Button {
            open = true
        } label: {
            HStack {
                RowTitle(title: title, symbol: symbol)
                Spacer(minLength: 40)
                Text(value).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
        }
        .modifier(RowFocus(focus: focus, id: id))
        .accessibilityLabel(title)
        .accessibilityValue(value)
        .accessibilityIdentifier(id)
        .confirmationDialog(title, isPresented: $open, titleVisibility: .visible) {
            ForEach(choices) { choice in
                Button(choice.value == selected ? "\(choice.label) ✓" : choice.label) { pick(choice.value) }
            }
        }
    }
}

/// A wide button that does something rather than hold a value: a chevron
/// when it opens a page, the theme's red at rest when it signs out. tvOS
/// draws a destructive role's red words on a red fill, hard to read from the
/// sofa; here the focused row keeps the system's dark words on its light fill.
private struct ActionRow: View {
    let title: String
    var symbol: String?
    let id: String
    var opens = true
    var danger = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ActionRowLabel(title: title, symbol: symbol, opens: opens, danger: danger)
        }
        .accessibilityLabel(title)
        .accessibilityIdentifier(id)
    }
}

private struct ActionRowLabel: View {
    let title: String
    let symbol: String?
    let opens: Bool
    let danger: Bool
    @Environment(\.isFocused) private var focused
    @Environment(\.palette) private var palette

    var body: some View {
        HStack {
            RowTitle(title: title, symbol: symbol)
            Spacer(minLength: 40)
            if opens {
                Image(systemName: "chevron.right").foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity)
        .modifier(DangerAtRest(color: danger && !focused ? palette[.danger] : nil))
    }
}

/// A row's title after its symbol, the symbols in a column of one width so
/// the titles start together.
private struct RowTitle: View {
    let title: String
    let symbol: String?

    var body: some View {
        if let symbol {
            HStack(spacing: 24) {
                Image(systemName: symbol).frame(width: 48)
                Text(title)
            }
        } else {
            Text(title)
        }
    }
}

private struct DangerAtRest: ViewModifier {
    let color: Color?

    func body(content: Content) -> some View {
        if let color {
            content.foregroundStyle(color)
        } else {
            content
        }
    }
}

/// A row's button in Settings' focus, where it has one.
private struct RowFocus: ViewModifier {
    let focus: FocusState<String?>.Binding?
    let id: String

    func body(content: Content) -> some View {
        if let focus {
            content.focused(focus, equals: id)
        } else {
            content
        }
    }
}
