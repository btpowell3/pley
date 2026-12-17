import Combine
import Foundation
import PleyAuth
import PleyModel
import PleyNetwork

/// Whether the profile's sign-in manages the server (Me's row, and
/// Manage server's page).
public enum AdminAccess: Equatable, Sendable {
    /// Not an administrator's account, an app that doesn't manage the
    /// server (Apple TV, the Mac), or, without `server`, a server that
    /// doesn't let this app manage it (or whose metadata isn't read yet).
    case none
    /// An administrator's account whose sign-in doesn't have `server`, on
    /// a server that lets this app ask for it: signed in before the app
    /// could manage the server, with "Manage the server" left unticked, or
    /// with a code. Signing in again in the browser offers it.
    case signInAgain
    /// Allowed `server` on an administrator's account.
    case manages

    /// What `user` allows this app: the account's role (which the server
    /// tells Pley's own apps) and the sign-in's scopes, and whether the
    /// server's `metadata` lets the app ask for `server`, which a sign-in
    /// again would otherwise be refused.
    public static func of(_ user: User?, client: AppClient = .current, metadata: ServerMetadata?) -> AdminAccess {
        guard client.managesServer, let user, user.accountAdmin else { return .none }
        if user.scopes.contains(AppClient.serverScope) { return .manages }
        return metadata?.letsManage(client) == true ? .signInAgain : .none
    }
}

/// The parts of managing the server the app has, in the order of Settings
/// in the web app, Dashboard first. The server's settings, network,
/// transcoder, requests and Live TV stay in the web app: the settings and
/// Live TV's sources hold its keys and passwords, which the server keeps
/// from apps.
public enum AdminSection: String, CaseIterable, Hashable, Codable, Sendable {
    case dashboard, libraries, users, invitations

    public var title: String {
        switch self {
        case .dashboard: localized("Dashboard")
        case .libraries: localized("Libraries")
        case .users: localized("Users")
        case .invitations: localized("Invitations")
        }
    }

    /// Under its title on Manage server's page.
    public var hint: String {
        switch self {
        case .dashboard: localized("What's playing, the server's load and storage")
        case .libraries: localized("Folders, scans and order")
        case .users: localized("Accounts, profiles and what they see")
        case .invitations: localized("Links that make an account")
        }
    }

    /// An SF Symbol.
    public var symbol: String {
        switch self {
        case .dashboard: "gauge.with.dots.needle.67percent"
        case .libraries: "books.vertical"
        case .users: "person.2"
        case .invitations: "envelope"
        }
    }
}

/// What a page of managing the server read: loading, failed (with what
/// showed before, kept while it is tried again), or the answer.
public enum AdminLoad<Value> {
    case loading
    case failed(String, stale: Value?)
    case ready(Value)

    /// The answer, or what was shown before reading failed.
    public var value: Value? {
        switch self {
        case .ready(let value): value
        case .failed(_, let stale): stale
        case .loading: nil
        }
    }

    public var isLoading: Bool { if case .loading = self { true } else { false } }
}

extension AdminLoad: Equatable where Value: Equatable {}

/// Managing the server's words that its pages share.
public enum AdminWords {
    public static var title: String { localized("Manage server") }
    /// Me's row, under its title.
    public static var meHint: String { localized("Libraries, accounts and the dashboard") }
    public static var meSignIn: String { localized("Sign in again to manage it from this iPhone or iPad") }
    public static var webOnly: String {
        localized("The server's settings, network, transcoder, requests and Live TV are changed in Pley's web app.")
    }
    public static var signInTitle: String { localized("Sign in again to manage the server") }
    public static var signInBody: String {
        localized("This device wasn't allowed to manage the server when it signed in. Sign in again in the browser, not with a code, and tick Manage the server. A server that doesn't offer it needs an update.")
    }
    public static var signInAction: String { localized("Sign in again") }
    /// Over the sign-in, saying why it shows.
    public static var signInNotice: String { localized("Sign in again, and tick Manage the server, to manage it from here.") }
    public static var notAdminTitle: String { localized("Only administrators manage the server") }
    public static var notAdminBody: String {
        localized("Sign in with an administrator's account to manage it from this iPhone or iPad.")
    }
    public static var lostTitle: String { localized("You can no longer manage this server") }
    public static var lostBody: String {
        localized("The server stopped letting this device manage it: the account's administrator role or this sign-in's permission was taken away, or another profile is signed in.")
    }
    public static var lostAction: String { localized("Back to Me") }
    public static var loadFailed: String { localized("Couldn't load this page") }
    public static var retry: String { localized("Retry") }
    public static var save: String { localized("Save") }
    public static var cancel: String { localized("Cancel") }
    public static var delete: String { localized("Delete") }
    public static var done: String { localized("Done") }
}

/// A page of managing the server, as Settings in the web app: it reads
/// what it shows from the server when it opens, and sends each change at
/// once, as the app's own Settings save every choice as it is made. A
/// change the server refuses shows in a toast, in the server's words, and
/// what the page shows is read again. Nothing is kept on the device.
///
/// Once the server no longer lets the app manage it (`lost`: the role or
/// the scope gone, another profile signed in), the page says so instead of
/// what it read, and stops toasting the refusals that follow.
@MainActor
open class AdminModel: ObservableObject {
    public let app: AppModel
    /// The server no longer lets this device manage it.
    @Published public private(set) var lost = false
    /// Changes on their way: buttons wait while there are.
    @Published public private(set) var busy = 0
    private var watching: AnyCancellable?

    public init(app: AppModel) {
        self.app = app
        let client = app.client
        // Whether it manages: the sign-in's scope alone, not the metadata.
        var managed = AdminAccess.of(app.user, client: client, metadata: nil) == .manages
        watching = app.$user.dropFirst().sink { [weak self] user in
            let manages = AdminAccess.of(user, client: client, metadata: nil) == .manages
            if manages { managed = true } else if managed { self?.lose() }
        }
    }

    /// The administrators' routes for the profile signed in.
    public func api() async throws -> PleyAPI {
        guard let api = await app.session.api else { throw PleyError.signedOut }
        return api
    }

    /// Reads into `keyPath` with `read`; what showed stays on a failure,
    /// which a toast says once something showed. Nothing is read once the
    /// page is lost.
    public func load<Model: AdminModel, Value>(_ keyPath: ReferenceWritableKeyPath<Model, AdminLoad<Value>>,
                                               _ read: (PleyAPI) async throws -> Value) async {
        guard !lost, let model = self as? Model else { return }
        do {
            let value = try await read(try await api())
            model[keyPath: keyPath] = .ready(value)
        } catch is CancellationError {
        } catch {
            let shown = model[keyPath: keyPath].value
            model[keyPath: keyPath] = .failed(asSentence(describe(error)), stale: shown)
            if !refused(error, reading: true), shown != nil { failed(error) }
        }
    }

    /// Sends a change with `send`; `said` once the server took it.
    /// Refusals show in a toast. Whether the server took it.
    @discardableResult
    public func change(said: String? = nil, _ send: (PleyAPI) async throws -> Void) async -> Bool {
        guard !lost else { return false }
        busy += 1
        defer { busy -= 1 }
        do {
            try await send(try await api())
            if let said { app.shell.show(said) }
            return true
        } catch is CancellationError {
            return false
        } catch {
            if !refused(error, reading: false) { failed(error) }
            return false
        }
    }

    /// A toast saying what failed, unless the page is lost.
    public func failed(_ error: any Error) {
        guard !lost else { return }
        app.shell.show(asSentence(describe(error)), action: nil, error: true)
    }

    /// Whether `error` says the device can no longer manage the server,
    /// which then shows (`lost`). A read's `403` does; a change's only for
    /// a missing scope, as the server refuses some changes with a `403` of
    /// its own (making an administrator, changing another administrator's
    /// account), and the read after it tells.
    func refused(_ error: any Error, reading: Bool) -> Bool {
        let gone: Bool
        switch error {
        case PleyError.insufficientScope: gone = true
        case PleyError.api(403, _, _): gone = reading
        default: gone = false
        }
        if gone { lose() }
        return gone || lost
    }

    private func lose() {
        guard !lost else { return }
        lost = true
        // Me then says why (only administrators, or sign in again).
        Task { await app.recheckUser() }
    }
}

extension AppModel {
    /// Whether the profile signed in manages the server from this device.
    public var adminAccess: AdminAccess { AdminAccess.of(user, client: client, metadata: serverMetadata) }

    /// Signs in again to manage the server, saying why over the sign-in.
    public func signInToManage() {
        signInAgain(notice: AdminWords.signInNotice)
    }
}
