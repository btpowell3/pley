import Foundation
import PleyModel
import PleyNetwork

/// Users (the web's Settings → Users): every account and managed profile,
/// with what each may see; one opens its own page. The libraries name a
/// restricted account's access, and the server says whether it requires
/// two-step sign-in (an account that hasn't set it up is marked).
@MainActor
public final class UsersAdminModel: AdminModel {
    @Published public internal(set) var users: AdminLoad<[UserAccount]> = .loading
    @Published public internal(set) var libraries: AdminLoad<[Library]> = .loading
    @Published public internal(set) var server: ServerInfo?
    /// What the rows' age limits are shown in ("Up to PG-13").
    @Published public internal(set) var ratingSystems: RatingSystems?

    /// The signed-in account, marked "(you)".
    public var selfId: Int? { app.user?.id }

    public func open() async {
        await load(\UsersAdminModel.users) { try await $0.users() }
        await load(\UsersAdminModel.libraries) { try await $0.managedLibraries() }
        server = try? await api().server()
        ratingSystems = try? await api().ratingSystems()
    }
}

/// An account's page: the account, how many other enabled administrators
/// there are, and whether it is the signed-in administrator's own.
public struct UserPage: Equatable, Sendable {
    public var user: UserAccount
    public var otherAdmins: Int
    public var isSelf: Bool

    /// Pley always keeps one enabled administrator.
    public var lastAdmin: Bool { user.isAdmin && otherAdmins == 0 }

    /// Another administrator's account, which an app only reads: the server
    /// leaves everything of it to the web app.
    public var otherAdmin: Bool { !isSelf && user.isAdmin }
}

/// One account's page (the web's user dialog), each change sent as it is
/// made: its name, password, whether it is in the home or disabled,
/// requests, what it sees, its PIN; turning its two-step sign-in off,
/// signing it out everywhere or one of its apps, deleting it.
///
/// The server refuses changes to the administrator's own password, PIN,
/// two-step sign-in, sign-ins, disabling and deleting, and to an app their
/// own name, devices and apps too, which stay in the web app's Account: the
/// page doesn't offer them on one's own account. From an app it also makes
/// no administrator, and changes nothing of another administrator's
/// account: such an account is only read, and nothing is sent for it.
@MainActor
public final class UserAdminModel: AdminModel {
    public let userId: Int
    @Published public internal(set) var page: AdminLoad<UserPage> = .loading
    @Published public internal(set) var libraries: [Library] = []
    @Published public internal(set) var server: ServerInfo?
    @Published public internal(set) var ratingSystems: RatingSystems?
    /// Whether the rating systems are still being read.
    @Published public private(set) var readingSystems = true
    @Published public internal(set) var labels: [LabelUse] = []
    /// Whether the server has a TMDB key; `nil` when it doesn't say.
    @Published public internal(set) var tmdbKey: Bool?
    @Published public internal(set) var devices: AdminLoad<[UserDevice]> = .loading
    @Published public internal(set) var apps: AdminLoad<[UserApp]> = .loading
    /// The account's name, once deleted: the page goes back.
    @Published public private(set) var deleted: String?

    public init(app: AppModel, userId: Int) {
        self.userId = userId
        super.init(app: app)
    }

    private var isSelf: Bool { app.user?.id == userId }

    public func open() async {
        await readPage()
        if let api = try? await api() {
            libraries = (try? await api.managedLibraries()) ?? libraries
            server = (try? await api.server()) ?? server
            ratingSystems = (try? await api.ratingSystems()) ?? ratingSystems
            readingSystems = false
            labels = (try? await api.labels()) ?? labels
            tmdbKey = (try? await api.system())?.tmdbKey
        }
        await readSignIns()
    }

    private func readPage() async {
        let id = userId
        let mine = isSelf
        await load(\UserAdminModel.page) { api in
            let all = try await api.users()
            guard let user = all.first(where: { $0.id == id }) else {
                throw PleyError.api(status: 404, code: "not_found", message: UsersWords.notFound)
            }
            return UserPage(user: user, otherAdmins: all.filter { $0.isAdmin && !$0.disabled && $0.id != id }.count,
                            isSelf: mine)
        }
    }

    private func readSignIns() async {
        guard !isSelf else {
            devices = .ready([])
            apps = .ready([])
            return
        }
        let id = userId
        await load(\UserAdminModel.devices) { try await $0.userDevices(id) }
        await load(\UserAdminModel.apps) { try await $0.userApps(id) }
    }

    /// The account shown, a reload that failed included, unless it is
    /// another administrator's, whose page sends nothing.
    private var user: UserAccount? {
        guard let page = page.value, !page.otherAdmin else { return nil }
        return page.user
    }

    /// The display name; empty: none, the username shows.
    public func rename(_ name: String) async {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        await patch(["display_name": trimmed.isEmpty ? .null : .string(trimmed)])
    }

    /// A new password, which signs the account out everywhere; a managed
    /// profile's makes it an account. Whether the server took it (a common
    /// password it refuses isn't).
    @discardableResult
    public func setPassword(_ password: String) async -> Bool {
        let took = await patch(["password": .string(password)], said: user.map { UsersWords.saved($0.name) })
        if took { await readSignIns() }
        return took
    }

    public func setHome(_ on: Bool) async { await patch(["home": .bool(on)]) }

    public func setDisabled(_ on: Bool) async { await patch(["disabled": .bool(on)]) }

    public func setRequests(_ access: RequestAccess) async { await patch(["request_access": .string(access.rawValue)]) }

    /// Every library, or only `ids`: the ids are sent only when they changed.
    public func setLibraries(all: Bool, ids: [Int]) async {
        guard let user else { return }
        var body: [String: JSONValue] = [:]
        if all != user.allLibraries { body["all_libraries"] = .bool(all) }
        if !all, Set(ids) != Set(user.libraryIds) { body["library_ids"] = .ints(ids) }
        if !body.isEmpty { await patch(body) }
    }

    /// The age limit as `next` has it, what changed of it sent as the web's
    /// dialog sends it: a birthday the limit follows, else the limit (`nil`:
    /// none), which stops one following a birthday; and the rating system
    /// it's shown in.
    public func setAgeLimit(_ next: AccessChoice) async {
        guard let user else { return }
        var body: [String: JSONValue] = [:]
        if let born = next.birthMonth {
            if born != user.birthMonth { body["birth_month"] = .string(born) }
        } else if next.maxAge != user.maxAge || user.birthMonth != nil {
            body["max_age"] = next.maxAge.map { .int($0) } ?? .null
        }
        if next.maxAgeSystem != user.maxAgeSystem {
            body["max_age_system"] = next.maxAgeSystem.map { .string($0) } ?? .null
        }
        if !body.isEmpty { await patch(body) }
    }

    /// The exceptions by label: a list is sent only when it changed. The
    /// labels are read again after, as one a rule names is offered from then on.
    public func setLabels(show: [String], hide: [String]) async {
        guard let user else { return }
        var body: [String: JSONValue] = [:]
        if !Access.sameLabels(show, user.showLabels) { body["show_labels"] = .strings(show) }
        if !Access.sameLabels(hide, user.hideLabels) { body["hide_labels"] = .strings(hide) }
        guard !body.isEmpty else { return }
        await patch(body)
        if let api = try? await api() { labels = (try? await api.labels()) ?? labels }
    }

    /// A new PIN; whether the server took it.
    @discardableResult
    public func setPin(_ pin: String) async -> Bool {
        await patch(["pin": .string(pin)], said: user.map { UsersWords.saved($0.name) })
    }

    public func removePin() async { await patch(["pin": .null]) }

    /// Turns two-step sign-in off, for someone who lost their phone and
    /// recovery codes; while the server requires it, they are signed out
    /// everywhere and set it up again at their next sign-in.
    public func turnOffTwoStep() async {
        guard let user else { return }
        let said = server?.twoStepRequired == true ? UsersWords.twoStepSignedOut(user.name)
            : UsersWords.twoStepOff(user.name)
        await change(said: said) { [userId] in try await $0.turnOffTwoStep(userId) }
        await readPage()
        await readSignIns()
    }

    /// Signs the account out everywhere: browsers, apps and compatibility tokens.
    public func signOutEverywhere() async {
        guard let user else { return }
        await change(said: UsersWords.signedOutEverywhere(user.name)) { [userId] in
            try await $0.signOutEverywhere(userId)
        }
        await readSignIns()
    }

    /// Signs `app` out.
    public func signOut(_ app: UserApp) async {
        guard user != nil else { return }
        await change(said: UsersWords.appSignedOut(app.label)) { [userId] in
            try await $0.signOutApp(user: userId, grant: app.id)
        }
        let id = userId
        await load(\UserAdminModel.apps) { try await $0.userApps(id) }
    }

    /// Deletes the account; `deleted` once the server did.
    public func delete() async {
        guard let user else { return }
        if await change(said: UsersWords.deleted(user.name), { [userId] in try await $0.deleteUser(userId) }) {
            deleted = user.name
        }
    }

    /// Sends `body` to the account; what the server answers is shown. A
    /// refusal reads the account again, so the page shows what it has.
    @discardableResult
    private func patch(_ body: [String: JSONValue], said: String? = nil) async -> Bool {
        guard user != nil else { return false }
        var answer: UserAccount?
        let took = await change(said: said) { [userId] in answer = try await $0.changeUser(userId, body) }
        if let answer, var shown = page.value {
            shown.user = answer
            page = .ready(shown)
        } else {
            await readPage()
        }
        return took
    }
}

/// A regular account signs in with a password; a managed profile is switched to from a home member's.
public enum AccountKind: String, CaseIterable, Hashable, Sendable { case regular, managed }

/// What a new account is made with, as the web's Add user dialog asks it,
/// but for its role: the web app makes administrators.
public struct NewUserForm: Equatable, Sendable {
    public var kind = AccountKind.regular
    public var username = ""
    public var displayName = ""
    public var password = ""
    public var home = true
    public var access = AccessChoice()
    public var pin = ""
    /// Requests as chosen; `nil` until then, which follows the default.
    public var requestChoice: RequestAccess?

    public init() {}

    public var managed: Bool { kind == .managed }

    /// Requests as the page shows them.
    public var requests: RequestAccess {
        requestChoice ?? Access.requestsByDefault(managed: managed, maxAge: access.maxAge)
    }

    /// The first thing that keeps it from being sent, as the web says it
    /// before asking the server; `nil` when nothing does.
    public var problem: String? {
        if username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return UsersWords.enterUsername }
        if !managed, let problem = Access.passwordProblem(password, username: username) {
            return AccessWords.passwordProblem(problem)
        }
        if !pin.isEmpty, !Access.pinOk(pin) { return UsersWords.pinDigits }
        if access.noLibrary { return UsersWords.pickLibrary }
        if !access.labelsInBoth.isEmpty { return AccessWords.labelsInBoth(access.labelsInBoth) }
        return nil
    }
}

/// Adding a user (the web's Add user dialog): a regular account or a
/// managed profile, with its fields, sent together by one button.
@MainActor
public final class NewUserModel: AdminModel {
    @Published public var form = NewUserForm() {
        didSet { if form.kind != oldValue.kind { form.requestChoice = nil } }
    }
    @Published public internal(set) var libraries: [Library] = []
    @Published public internal(set) var ratingSystems: RatingSystems?
    @Published public private(set) var readingSystems = true
    @Published public internal(set) var labels: [LabelUse] = []
    @Published public internal(set) var tmdbKey: Bool?
    /// What keeps the form from being sent, shown once Add was tried.
    @Published public private(set) var problem: String?
    /// The account made: the page goes back.
    @Published public private(set) var created: UserAccount?

    public func open() async {
        guard let api = try? await api() else { return }
        libraries = (try? await api.managedLibraries()) ?? []
        ratingSystems = try? await api.ratingSystems()
        readingSystems = false
        labels = (try? await api.labels()) ?? []
        tmdbKey = (try? await api.system())?.tmdbKey
    }

    /// Sends the form, unless it says what's wrong.
    public func create() async {
        problem = form.problem
        guard problem == nil else { return }
        let form = form
        let name = form.displayName.trimmingCharacters(in: .whitespacesAndNewlines)
        let body = NewUserAccount(
            username: form.username.trimmingCharacters(in: .whitespacesAndNewlines),
            password: form.managed ? nil : form.password,
            displayName: name.isEmpty ? nil : name,
            managed: form.managed,
            home: form.home,
            allLibraries: form.access.allLibraries,
            libraryIds: form.access.libraryIds,
            // A limit that follows a birthday is worked out by the server.
            maxAge: form.access.birthMonth == nil ? form.access.maxAge : nil,
            maxAgeSystem: form.access.maxAgeSystem,
            birthMonth: form.access.birthMonth,
            showLabels: form.access.showLabels.isEmpty ? nil : form.access.showLabels,
            hideLabels: form.access.hideLabels.isEmpty ? nil : form.access.hideLabels,
            pin: form.pin.isEmpty ? nil : form.pin,
            requestAccess: form.requests)
        var made: UserAccount?
        await change { made = try await $0.addUser(body) }
        if let made {
            app.shell.show(UsersWords.added(made.name))
            created = made
        }
    }
}

/// The words of Users and an account's page.
public enum UsersWords {
    public static var description: String {
        localized("Who can sign in, what each person can see, and the profiles of your home.")
    }
    public static var add: String { localized("Add user") }
    public static var empty: String { localized("No users") }
    public static var you: String { localized("(you)") }
    public static var notFound: String { localized("This account isn't on the server any more.") }
    public static var badgeAdmin: String { localized("Admin") }
    public static var badgeManaged: String { localized("Managed") }
    public static var badgeHome: String { localized("Home") }
    public static var badgeDisabled: String { localized("Disabled") }
    public static var badgePin: String { localized("PIN") }
    public static var badgeTwoStep: String { localized("2FA") }
    public static var badgeTwoStepMissing: String { localized("2FA not set up") }
    public static var deleteTitle: String { localized("Delete user?") }
    public static func deleteMessage(_ name: String) -> String {
        localized("\(name) will lose access, and their watch history and settings will be deleted.")
    }
    public static func deleted(_ name: String) -> String { localized("Deleted \(name)") }
    public static var twoStepTitle: String { localized("Two-step sign-in") }
    public static var twoStepHint: String {
        localized("Signs in with a code from an authenticator app after the password.")
    }
    public static func twoStepHintRequired(_ name: String) -> String {
        localized("Signs in with a code from an authenticator app after the password. Turning it off signs \(name) out everywhere, to set it up again at the next sign-in.")
    }
    public static var twoStepTurnOff: String { localized("Turn off") }
    public static var twoStepTurnOffTitle: String {
        localized("For someone who lost their phone and their recovery codes")
    }
    public static func twoStepSignedOut(_ name: String) -> String {
        localized("\(name) is signed out, and sets up two-step sign-in again at the next sign-in")
    }
    public static func twoStepOff(_ name: String) -> String { localized("Two-step sign-in is off for \(name)") }
    public static var devicesTitle: String { localized("Signed-in devices") }
    public static var signOutEverywhere: String { localized("Sign out everywhere") }
    public static func signOutEverywhereConfirm(_ name: String) -> String { localized("Sign out \(name) everywhere?") }
    public static func signedOutEverywhere(_ name: String) -> String { localized("\(name) was signed out everywhere") }
    public static var noDevices: String { localized("No signed-in devices.") }
    public static var appsTitle: String { localized("Apps") }
    public static var noApps: String { localized("No apps use this account.") }
    public static var pleyApp: String { localized("Pley's own app") }
    public static func callsItself(_ name: String) -> String { localized("calls itself “\(name)”") }
    public static func using(_ name: String) -> String { localized("Using \(name)") }
    public static func allowedBy(_ name: String) -> String { localized("Allowed by \(name)") }
    public static func lastActive(_ when: String) -> String { localized("last active \(when)") }
    public static func signOutApp(_ name: String) -> String { localized("Sign out \(name)") }
    public static func appSignedOut(_ name: String) -> String { localized("Signed out \(name)") }
    public static var signOut: String { localized("Sign out") }

    /// What an app's scope lets it do.
    public static func scope(_ scope: String) -> String {
        switch scope {
        case "library": localized("Libraries")
        case "play": localized("Play")
        case "playlists": localized("Playlists")
        case "profiles": localized("Profiles")
        case "requests": localized("Ask for movies and shows")
        case "approvals": localized("Approve requests")
        case "activity": localized("What's playing")
        case "server": localized("Manage the server")
        default: scope
        }
    }

    public static func kind(_ kind: AccountKind) -> String {
        kind == .managed ? localized("Managed profile") : localized("Regular account")
    }
    public static func kindText(_ kind: AccountKind) -> String {
        kind == .managed ? localized("No password: a child or guest you switch to from your profile.")
            : localized("Signs in with a username and password.")
    }
    public static var administrator: String { localized("Administrator") }
    public static var username: String { localized("Username") }
    public static var usernameManagedHint: String { localized("Only used internally for managed profiles.") }
    public static var displayName: String { localized("Display name") }
    public static var displayNameHint: String { localized("Shown in the profile switcher and menus.") }
    public static var password: String { localized("Password") }
    public static var newPassword: String { localized("New password") }
    public static var ownAccount: String {
        localized("Your own name, password, PIN, two-step sign-in, devices and apps change in Account in Pley's web app.")
    }
    public static var managedPasswordHint: String { localized("Setting one turns this profile into a regular account.") }
    public static var noPasswordHint: String { localized("This account has no password: set one so it can sign in.") }
    public static var adminHint: String { localized("Can manage libraries, users and server settings.") }
    public static var adminInWeb: String { localized("Only Pley's web app makes an account an administrator.") }
    public static var otherAdmin: String {
        localized("Another administrator's role, sign-in, devices and account change in Pley's web app.")
    }
    public static var home: String { localized("Member of this home") }
    public static var homeHint: String {
        localized("Shown in the profile switcher, so household members can switch to each other.")
    }
    public static var disabled: String { localized("Disabled") }
    public static var disabledHint: String { localized("Can't sign in or play anything until enabled again.") }
    public static var requests: String { localized("Requests") }
    public static var requestsAdmin: String { localized("Administrators' requests are approved as they make them.") }
    public static var requestsAgeLimit: String {
        localized("Asking for movies and shows in Discover, which leaves out titles above the age limit.")
    }
    public static var requestsHint: String { localized("Asking for movies and shows the libraries don't have, in Discover.") }
    public static var pin: String { localized("Profile PIN") }
    public static var pinSet: String { localized("This profile has a PIN. Enter a new one to change it.") }
    public static var pinHint: String { localized("Optional, 4 to 8 digits. Needed to switch to this profile.") }
    public static var removePin: String { localized("Remove PIN") }
    public static func removePinTitle(_ name: String) -> String { localized("Remove the PIN for \(name)?") }
    public static func removePinMessage(_ name: String) -> String {
        localized("Anyone in the household can then switch to \(name) without a PIN, until a new one is set.")
    }
    public static func disableTitle(_ name: String) -> String { localized("Disable \(name)?") }
    public static func disableMessage(_ name: String) -> String {
        localized("\(name) is signed out everywhere, and can't sign in or play anything until the account is enabled again.")
    }
    public static var disableAction: String { localized("Disable") }
    public static var enterUsername: String { localized("Enter a username.") }
    public static var pinDigits: String { localized("The PIN must be 4 to 8 digits.") }
    public static var pickLibrary: String { localized("Pick at least one library, or allow all of them.") }
    public static func added(_ name: String) -> String { localized("Added \(name)") }
    public static func saved(_ name: String) -> String { localized("Saved \(name)") }
}
