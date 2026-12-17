import Foundation
import PleyModel

/// A value of a change sent as JSON, `null` included: `PATCH
/// /api/users/{id}` takes only the fields that change, and `null` to clear
/// one (a PIN, an age limit, a display name).
public enum JSONValue: Encodable, Hashable, Sendable {
    case null
    case bool(Bool)
    case int(Int)
    case string(String)
    case strings([String])
    case ints([Int])

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let value): try c.encode(value)
        case .int(let value): try c.encode(value)
        case .string(let value): try c.encode(value)
        case .strings(let value): try c.encode(value)
        case .ints(let value): try c.encode(value)
        }
    }
}

/// Managing the server (docs/API.md, "Scopes": `server`): the routes an
/// administrator's app allowed `server` reaches, as Settings in the web
/// app uses them. The server answers anything else of its administrators'
/// `403 insufficient_scope`, and so does every one of these once the
/// account isn't an administrator any more.
extension PleyAPI {
    // MARK: Dashboard

    /// `GET /api/activity`: everyone's sessions and the libraries' work.
    public func activity() async throws -> DashboardActivity {
        try await client.get("/api/activity", as: DashboardActivity.self)
    }

    /// `GET /api/system`: the server, its transcoder and what the libraries hold.
    public func system() async throws -> SystemInfo {
        try await client.get("/api/system", as: SystemInfo.self)
    }

    /// `GET /api/system/resources?since=`: the samples after `since` (unix ms), or the last five minutes'.
    public func resources(since: Int? = nil) async throws -> SystemResources {
        let query = since.map { [URLQueryItem(name: "since", value: String($0))] } ?? []
        return try await client.get("/api/system/resources", query: query, as: SystemResources.self)
    }

    /// `GET /api/system/storage`: the space what Pley stores takes.
    public func storage() async throws -> StorageUsage {
        try await client.get("/api/system/storage", maxBytes: BodyLimit.small, as: StorageUsage.self)
    }

    /// `POST /api/system/storage/clean`: removes what nothing uses any more, and old cache files.
    public func cleanStorage() async throws -> StorageCleanReport {
        try await client.send("POST", "/api/system/storage/clean", body: AdminNoBody?.none,
                              as: StorageCleanReport.self, timeout: 120)
    }

    /// `GET /api/transcoder`: the transcoder's live numbers and its jobs.
    public func transcoder() async throws -> TranscoderStatus {
        try await client.get("/api/transcoder", as: TranscoderStatus.self)
    }

    /// `GET /api/history?all=1`: everyone's plays, newest first.
    public func everyonesHistory(offset: Int, limit: Int) async throws -> HistoryPage {
        try await client.get("/api/history", query: [URLQueryItem(name: "all", value: "1"),
                                                     URLQueryItem(name: "offset", value: String(offset)),
                                                     URLQueryItem(name: "limit", value: String(limit))],
                             as: HistoryPage.self)
    }

    // MARK: Libraries

    /// `GET /api/libraries?order=shared`: every library with its folders,
    /// in the order everyone sees them in.
    public func managedLibraries() async throws -> [Library] {
        try await client.get("/api/libraries", query: [URLQueryItem(name: "order", value: "shared")],
                             as: [Library].self)
    }

    /// `GET /api/libraries/{id}`: one library, with its folders.
    public func managedLibrary(_ id: Int) async throws -> Library {
        try await client.get("/api/libraries/\(id)", as: Library.self)
    }

    /// `POST /api/libraries`: makes a library, scanned at once.
    public func addLibrary(_ library: NewLibrary) async throws -> Library {
        try await client.send("POST", "/api/libraries", body: library, as: Library.self)
    }

    /// `PATCH /api/libraries/{id}`: its name, folders and collections from TMDB.
    public func changeLibrary(_ id: Int, _ change: LibraryChange) async throws -> Library {
        try await client.send("PATCH", "/api/libraries/\(id)", body: change, as: Library.self)
    }

    /// `DELETE /api/libraries/{id}`: its items and watch history go; its files stay.
    public func deleteLibrary(_ id: Int) async throws {
        _ = try await client.send("DELETE", "/api/libraries/\(id)", body: AdminNoBody?.none, as: NoContent.self)
    }

    /// `POST /api/libraries/{id}/scan`; `force` probes every file again and refreshes the metadata.
    public func scanLibrary(_ id: Int, force: Bool) async throws {
        _ = try await client.send("POST", "/api/libraries/\(id)/scan", body: ScanBody(force: force),
                                  as: NoContent.self)
    }

    /// `POST /api/libraries/scan`: every library.
    public func scanAllLibraries() async throws {
        _ = try await client.send("POST", "/api/libraries/scan", body: AdminNoBody?.none, as: NoContent.self)
    }

    /// `PUT /api/libraries/order`: the order everyone sees; the libraries in it.
    public func orderLibraries(_ ids: [Int]) async throws -> [Library] {
        try await client.send("PUT", "/api/libraries/order", body: LibraryOrder(ids: ids), as: [Library].self)
    }

    /// `POST /api/fs`: the folders in `path` on the server, or its drives and places to start from.
    public func folders(in path: String?) async throws -> FolderListing {
        try await client.send("POST", "/api/fs", body: FolderQuery(path: path), as: FolderListing.self)
    }

    // MARK: Accounts and invitations

    /// `GET /api/users`: every account and managed profile.
    public func users() async throws -> [UserAccount] {
        try await client.get("/api/users", as: [UserAccount].self)
    }

    /// `POST /api/users`: a new account or managed profile.
    public func addUser(_ user: NewUserAccount) async throws -> UserAccount {
        try await client.send("POST", "/api/users", body: user, as: UserAccount.self)
    }

    /// `PATCH /api/users/{id}`: the fields in `change` (snake_case), `null` clearing one.
    public func changeUser(_ id: Int, _ change: [String: JSONValue]) async throws -> UserAccount {
        try await client.send("PATCH", "/api/users/\(id)", body: change, as: UserAccount.self)
    }

    /// `DELETE /api/users/{id}`.
    public func deleteUser(_ id: Int) async throws {
        _ = try await client.send("DELETE", "/api/users/\(id)", body: AdminNoBody?.none, as: NoContent.self)
    }

    /// `GET /api/users/{id}/devices`: its browsers' and old apps' sign-ins.
    public func userDevices(_ id: Int) async throws -> [UserDevice] {
        try await client.get("/api/users/\(id)/devices", as: [UserDevice].self)
    }

    /// `DELETE /api/users/{id}/devices`: signs it out everywhere.
    public func signOutEverywhere(_ id: Int) async throws {
        _ = try await client.send("DELETE", "/api/users/\(id)/devices", body: AdminNoBody?.none, as: NoContent.self)
    }

    /// `GET /api/users/{id}/apps`: the apps it uses or allowed.
    public func userApps(_ id: Int) async throws -> [UserApp] {
        try await client.get("/api/users/\(id)/apps", as: [UserApp].self)
    }

    /// `DELETE /api/users/{id}/apps/{grant}`: signs one app out.
    public func signOutApp(user id: Int, grant: Int) async throws {
        _ = try await client.send("DELETE", "/api/users/\(id)/apps/\(grant)", body: AdminNoBody?.none,
                                  as: NoContent.self)
    }

    /// `DELETE /api/users/{id}/two-step`: turns its two-step sign-in off.
    public func turnOffTwoStep(_ id: Int) async throws {
        _ = try await client.send("DELETE", "/api/users/\(id)/two-step", body: AdminNoBody?.none,
                                  as: NoContent.self)
    }

    /// `GET /api/invites`: the links that make an account.
    public func invitations() async throws -> [Invitation] {
        try await client.get("/api/invites", as: [Invitation].self)
    }

    /// `POST /api/invites`: a new link.
    public func addInvitation(_ invitation: NewInvitation) async throws -> Invitation {
        try await client.send("POST", "/api/invites", body: invitation, as: Invitation.self)
    }

    /// `DELETE /api/invites/{code}`.
    public func deleteInvitation(_ code: String) async throws {
        _ = try await client.send("DELETE", "/api/invites/\(Self.segment(code))", body: AdminNoBody?.none,
                                  as: NoContent.self)
    }

    /// `GET /api/ratings/systems`: what an age limit is picked and shown in.
    public func ratingSystems() async throws -> RatingSystems {
        try await client.get("/api/ratings/systems", as: RatingSystems.self)
    }

    /// `GET /api/labels`: the labels titles carry and rules name.
    public func labels() async throws -> [LabelUse] {
        try await client.get("/api/labels", as: [LabelUse].self)
    }
}

/// A request without a body.
private struct AdminNoBody: Encodable, Sendable {}

private struct ScanBody: Encodable, Sendable {
    var force: Bool
}

/// `{ "path": null }` asks for the drives: the key is always there.
private struct FolderQuery: Encodable, Sendable {
    var path: String?

    func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(path, forKey: .path)
    }

    private enum CodingKeys: String, CodingKey { case path }
}
