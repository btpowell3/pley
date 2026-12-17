import Foundation
import PleyModel
import PleyNetwork

/// Where an invitation stands: it still makes accounts, every use is spent, or it is past its date.
public enum InvitationState: Sendable {
    case active, used, expired

    /// `invitation`'s state at `now` (unix seconds), as the web decides it: spent first, then expired.
    public init(_ invitation: Invitation, now: Int) {
        if invitation.usesLeft <= 0 {
            self = .used
        } else if let expires = invitation.expiresAt, expires <= now {
            self = .expired
        } else {
            self = .active
        }
    }

    public var label: String {
        switch self {
        case .active: localized("Active")
        case .used: localized("Used")
        case .expired: localized("Expired")
        }
    }
}

/// Invitations (the web's Settings → Invitations): the links that make an
/// account, newest first, with their state, and deleting one. A new one is
/// made on its own page (`NewInvitationModel`).
@MainActor
public final class InvitationsModel: AdminModel {
    @Published public internal(set) var invitations: AdminLoad<[Invitation]> = .loading
    @Published public internal(set) var libraries: [Library] = []
    @Published public internal(set) var ratingSystems: RatingSystems?
    /// When the page last showed: "expires" or "expired" is decided once per visit, as the web does.
    @Published public private(set) var now: Int
    private let clock: () -> Int

    public init(app: AppModel, clock: @escaping () -> Int = { Int(Date().timeIntervalSince1970) }) {
        self.clock = clock
        now = clock()
        super.init(app: app)
    }

    public func open() async {
        now = clock()
        await load(\InvitationsModel.invitations) { try await $0.invitations() }
        guard let api = try? await api() else { return }
        libraries = (try? await api.managedLibraries()) ?? libraries
        ratingSystems = (try? await api.ratingSystems()) ?? ratingSystems
    }

    /// `invitation`'s link; `nil` while the server isn't known.
    public func link(_ invitation: Invitation) -> String? {
        app.server.map { InvitationsWords.link(server: $0.origin, code: invitation.code) }
    }

    public func delete(_ invitation: Invitation) async {
        await change(said: InvitationsWords.deleted) { try await $0.deleteInvitation(invitation.code) }
        await load(\InvitationsModel.invitations) { try await $0.invitations() }
    }
}

/// A new invitation, as the web's New invitation dialog asks it.
public struct NewInvitationForm: Equatable, Sendable {
    public var days = 7
    public var uses = 1
    public var note = ""
    public var access = AccessChoice()

    public init() {}

    /// What keeps it from being sent; `nil` when nothing does.
    public var problem: String? {
        if access.noLibrary { return InvitationsWords.pickLibrary }
        if uses < 1 { return InvitationsWords.atLeastOne }
        if !access.labelsInBoth.isEmpty { return AccessWords.labelsInBoth(access.labelsInBoth) }
        return nil
    }
}

/// Making an invitation: how long it lasts, how many accounts it makes, a
/// note, and what they see, sent together; then its link, to copy or share.
@MainActor
public final class NewInvitationModel: AdminModel {
    /// How long a new link lasts, in days, as the web offers; 0 is never.
    public static let expiryDays = [1, 7, 30, 0]
    /// The most accounts one link makes, as the server allows.
    public static let maxUses = 1000

    @Published public var form = NewInvitationForm()
    @Published public internal(set) var libraries: [Library] = []
    @Published public internal(set) var ratingSystems: RatingSystems?
    @Published public private(set) var readingSystems = true
    @Published public internal(set) var labels: [LabelUse] = []
    @Published public internal(set) var tmdbKey: Bool?
    @Published public private(set) var problem: String?
    /// The invitation made, whose link the page shows.
    @Published public private(set) var created: Invitation?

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
        let note = form.note.trimmingCharacters(in: .whitespacesAndNewlines)
        let body = NewInvitation(
            expiresInDays: form.days, uses: min(form.uses, Self.maxUses), allLibraries: form.access.allLibraries,
            libraryIds: form.access.libraryIds, maxAge: form.access.maxAge, maxAgeSystem: form.access.maxAgeSystem,
            showLabels: form.access.showLabels.isEmpty ? nil : form.access.showLabels,
            hideLabels: form.access.hideLabels.isEmpty ? nil : form.access.hideLabels,
            note: note.isEmpty ? nil : note)
        var made: Invitation?
        await change { made = try await $0.addInvitation(body) }
        created = made
    }

    /// The link of the invitation made; `nil` before, or while the server isn't known.
    public var link: String? {
        guard let code = created?.code, let server = app.server else { return nil }
        return InvitationsWords.link(server: server.origin, code: code)
    }
}

/// The words of Invitations.
public enum InvitationsWords {
    /// The link to send: the server's address and `/invite/<code>`, where the web's sign-up page takes it.
    public static func link(server: String, code: String) -> String {
        var base = server
        while base.hasSuffix("/") { base.removeLast() }
        return base + "/invite/" + code
    }

    public static var description: String {
        localized("Share your libraries with friends: each link lets people create their own account.")
    }
    public static var new: String { localized("New invitation") }
    public static var emptyTitle: String { localized("No invitations yet") }
    public static var emptyDescription: String {
        localized("Create a link and send it to someone. You choose which libraries they can see and an optional age limit.")
    }
    public static var copyLink: String { localized("Copy link") }
    public static var copied: String { localized("Copied") }
    public static func days(_ n: Int) -> String { localized("\(n) days") }
    public static var never: String { localized("Never") }
    public static func signUpsLeft(_ n: Int) -> String { localized("\(n) sign-ups left") }
    public static func expires(_ when: String) -> String { localized("expires \(when)") }
    public static func expired(_ when: String) -> String { localized("expired \(when)") }
    public static var neverExpires: String { localized("never expires") }
    public static func created(_ when: String) -> String { localized("created \(when)") }
    public static var deleteTitle: String { localized("Delete invitation?") }
    public static var deleteMessage: String {
        localized("The link stops working. Accounts already created with it are kept.")
    }
    public static var deleted: String { localized("Invitation deleted") }
    public static var createLink: String { localized("Create link") }
    public static var intro: String {
        localized("Anyone with the link can create their own account. They join as friends of this server (not home members) with the access you choose here.")
    }
    public static var expiresLabel: String { localized("Link expires") }
    public static var uses: String { localized("Number of sign-ups") }
    public static var note: String { localized("Note") }
    public static var noteHint: String { localized("Only you see it, e.g. who the link is for.") }
    public static var pickLibrary: String { localized("Pick at least one library, or share all of them.") }
    public static var atLeastOne: String { localized("The link must allow at least one sign-up.") }
    public static var readyTitle: String { localized("Invitation ready") }
    public static var readySend: String { localized("Send this link to the person you're inviting:") }
    public static func readyExpires(_ when: String) -> String { localized("Expires \(when).") }
    public static var share: String { localized("Share") }
}
