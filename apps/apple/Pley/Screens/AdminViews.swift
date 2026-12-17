import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Me's way into managing the server (iPhone and iPad): Manage server for
/// an administrator whose sign-in allows it, Sign in again for one whose
/// doesn't, where the server would let it; nothing for anyone else.
struct MeAdminSection: View {
    @ObservedObject var app: AppModel

    var body: some View {
        switch app.adminAccess {
        case .manages:
            Section {
                NavigationLink(value: Screen.manageServer) {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(AdminWords.title)
                            Text(AdminWords.meHint).font(.footnote).mutedText()
                        }
                    } icon: {
                        Image(systemName: "server.rack")
                    }
                }
                .accessibilityIdentifier("me.manageServer")
            }
        case .signInAgain:
            Section {
                Button {
                    app.signInToManage()
                } label: {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(AdminWords.title).foregroundStyle(.primary)
                            Text(AdminWords.meSignIn).font(.footnote).mutedText()
                        }
                    } icon: {
                        Image(systemName: "server.rack")
                    }
                }
                .accessibilityIdentifier("me.manageServer.signIn")
            }
        case .none:
            EmptyView()
        }
    }
}

/// Manage server: its parts, in the web's order, and where the rest is changed.
struct ManageServerView: View {
    @ObservedObject var app: AppModel

    var body: some View {
        AdminGate(app: app, lost: false) {
            List {
                Group {
                    Section {
                        ForEach(AdminSection.allCases, id: \.self) { section in
                            NavigationLink(value: Screen.admin(section)) {
                                Label {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(section.title)
                                        Text(section.hint).font(.footnote).mutedText()
                                    }
                                } icon: {
                                    Image(systemName: section.symbol)
                                }
                            }
                            .accessibilityIdentifier("admin.section.\(section.rawValue)")
                        }
                    } footer: {
                        Text(AdminWords.webOnly)
                    }
                }
                .themedRows()
            }
            .themedList()
        }
        .navigationTitle(AdminWords.title)
    }
}

/// A page of managing the server, or what keeps it from showing: the
/// sign-in doesn't allow it (Sign in again), the account isn't an
/// administrator's, or the server stopped letting this device manage it
/// (`lost`), with a way back to Me.
struct AdminGate<Content: View>: View {
    @ObservedObject var app: AppModel
    let lost: Bool
    @ViewBuilder let content: () -> Content

    var body: some View {
        if lost {
            message(symbol: "lock", title: AdminWords.lostTitle, text: AdminWords.lostBody,
                    action: (AdminWords.lostAction, { app.shell.popToRoot() }))
                .accessibilityIdentifier("admin.lost")
        } else {
            switch app.adminAccess {
            case .manages:
                content()
            case .signInAgain:
                message(symbol: "person.badge.key", title: AdminWords.signInTitle, text: AdminWords.signInBody,
                        action: (AdminWords.signInAction, { app.signInToManage() }))
                    .accessibilityIdentifier("admin.signIn")
            case .none:
                message(symbol: "lock", title: AdminWords.notAdminTitle, text: AdminWords.notAdminBody, action: nil)
                    .accessibilityIdentifier("admin.notAdmin")
            }
        }
    }

    private func message(symbol: String, title: String, text: String,
                         action: (String, () -> Void)?) -> some View {
        VStack(spacing: 12) {
            Image(systemName: symbol).font(.largeTitle).mutedText().accessibilityHidden(true)
            Text(title).font(.headline)
            Text(text).mutedText()
            if let action {
                Button(action.0, action: action.1).buttonStyle(.themedProminent)
            }
        }
        .multilineTextAlignment(.center)
        .padding()
        .frame(maxWidth: 480)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// What a page shows while it reads, when reading failed with nothing to
/// show, or what it read.
struct AdminLoaded<Value, Content: View>: View {
    let load: AdminLoad<Value>
    let retry: () async -> Void
    @ViewBuilder let content: (Value) -> Content

    var body: some View {
        if let value = load.value {
            content(value)
        } else if case .failed(let why, _) = load {
            StateView(kind: .failed(title: AdminWords.loadFailed, why: why, retry: { Task { await retry() } }))
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// A label and its value on one row, the value selectable.
struct AdminValueRow: View {
    let label: String
    let value: String

    var body: some View {
        LabeledContent {
            Text(value).textSelection(.enabled).multilineTextAlignment(.trailing)
        } label: {
            Text(label)
        }
    }
}

/// A small word in a capsule: Admin, Managed, PIN. Its color is one of
/// the theme's, which its words can be read in on the theme's surface.
struct AdminBadge: View {
    let text: String
    var tint: ThemeToken = .muted
    @Environment(\.palette) private var palette

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .foregroundStyle(palette[tint])
            .background(Capsule().strokeBorder(palette[tint].opacity(0.6)))
    }
}
