import Foundation

/// Managing the server (docs/API.md, "Scopes": `server`): the dashboard,
/// libraries, accounts and invitations, answered as the server answers an
/// administrator's app allowed `server`, and `403 insufficient_scope` to
/// any other sign-in.
extension FixtureServer {
    /// Its JSON is only read and changed under the fixture's lock.
    struct Admin: @unchecked Sendable {
        /// The server lists `server` in its metadata, and names iPhones and iPads among the apps that may ask for it.
        var listsServer = false
        /// A server from before iPhones could manage it: it lists `server` without naming them, and asking for it
        /// refuses the sign-in once the person has signed in.
        var refusesServer = false
        /// The account is an administrator who allowed the app (`account_admin`).
        var accountAdmin = true
        var libraries: [[String: Any]] = FixtureServer.adminLibraries
        var nextLibrary = 10
        /// The bodies `POST /api/libraries` and `PATCH /api/libraries/{id}` got, in order.
        var libraryChanges: [Data] = []
        var scans: [[String: Any]] = []
        var sessions: [[String: Any]] = [FixtureServer.dashboardSession]
        /// The sessions stopped from the dashboard, with their messages.
        var stopped: [(id: String, message: String?)] = []
        /// The `since` each read of the resources asked with.
        var resourceSinces: [String?] = []
        var samplesSent = 0
        var cleaned = 0
        var users: [[String: Any]] = FixtureServer.adminUsers
        var nextUser = 20
        /// The bodies `PATCH /api/users/{id}` got, in order.
        var userChanges: [Data] = []
        var invites: [[String: Any]] = []
        var signedOut: [Int] = []
    }

    // MARK: Knobs

    /// Whether the server lists `server` in its metadata, and names the apps that may ask for it
    /// (`pley_server_scope_clients`: Android's and iPhones' and iPads'), as a new server does.
    public func listServerScope(_ lists: Bool = true) {
        state.withLock { $0.admin.listsServer = lists }
    }

    /// A server from before iPhones could manage it (with `listServerScope`): its metadata lists `server` but names
    /// no app, and a sign-in asking for `server` is refused with `invalid_scope` after the person has signed in.
    public func refuseServerScope(_ refuse: Bool = true) {
        state.withLock { $0.admin.refusesServer = refuse }
    }

    /// Whether the account is an administrator: taking the role away refuses every administrator's route.
    public func setAccountAdmin(_ admin: Bool) {
        state.withLock { $0.admin.accountAdmin = admin }
    }

    /// Puts a scan of library `id` under way, or ends it (`phase` "done").
    public func setScan(library id: Int, phase: String, processed: Int = 0, total: Int = 0) {
        state.withLock { s in
            s.admin.scans.removeAll { $0["library_id"] as? Int == id }
            s.admin.scans.append(["library_id": id, "library_name": "Library \(id)", "phase": phase,
                                  "processed": processed, "total": total])
            if let at = s.admin.libraries.firstIndex(where: { $0["id"] as? Int == id }) {
                s.admin.libraries[at]["scanning"] = phase != "done"
            }
        }
    }

    public var stoppedSessions: [(id: String, message: String?)] { state.withLock { $0.admin.stopped } }
    public var resourceSinces: [String?] { state.withLock { $0.admin.resourceSinces } }
    public var userChanges: [[String: Any]] {
        state.withLock { $0.admin.userChanges }.map { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] ?? [:] }
    }
    public var libraryChanges: [[String: Any]] {
        state.withLock { $0.admin.libraryChanges }.map { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] ?? [:] }
    }
    public var adminLibraryNames: [String] { state.withLock { $0.admin.libraries.compactMap { $0["name"] as? String } } }
    public var adminUserNames: [String] { state.withLock { $0.admin.users.compactMap { $0["username"] as? String } } }
    public var inviteCodes: [String] { state.withLock { $0.admin.invites.compactMap { $0["code"] as? String } } }
    public var signedOutUsers: [Int] { state.withLock { $0.admin.signedOut } }

    // MARK: Routes

    /// `/api/auth/me` with `account_admin`, for the administrator Alex (2).
    static func withAccountAdmin(_ s: State, _ user: Any, profile: Int) -> Any {
        guard var user = user as? [String: Any] else { return user }
        user["account_admin"] = s.admin.accountAdmin && profile == 2
        return user
    }

    /// Whether the request's token was allowed `server`.
    private static func manages(_ s: State, _ request: Request) -> Bool {
        let auth = request.headers["authorization"] ?? ""
        let token = auth.hasPrefix("Bearer ") ? String(auth.dropFirst(7)) : ""
        return s.accessTokens[token]?.scope.split(separator: " ").contains("server") == true
    }

    /// An administrator's route: `server`, on an administrator's account.
    private static func admin(_ s: inout State, _ request: Request,
                              _ body: (inout State, Access) -> Answer) -> Answer {
        withToken(&s, request, scope: "server") { s, access in
            guard s.admin.accountAdmin, access.profile == 2 else {
                return json(403, ["code": "insufficient_scope", "message": "this app wasn't allowed that"],
                            headers: ["WWW-Authenticate": #"Bearer error="insufficient_scope", scope="server""#])
            }
            return body(&s, access)
        }
    }

    private static func body(_ request: Request) -> [String: Any] {
        (try? JSONSerialization.jsonObject(with: request.body)) as? [String: Any] ?? [:]
    }

    private static let noContent = Answer(status: 204, headers: [:], body: Data())

    static func admin(_ s: inout State, _ request: Request, _ parts: [String]) -> Answer? {
        guard parts.count >= 2, parts[0] == "api" else { return nil }
        let method = request.method
        switch (method, parts.count, parts[1]) {
        case ("GET", 2, "activity"):
            return withToken(&s, request) { s, access in
                guard access.scope.split(separator: " ").contains("server") || access.scope.contains("activity") else {
                    return json(403, ["code": "insufficient_scope", "message": "this app wasn't allowed that"])
                }
                return json(200, ["scans": s.admin.scans, "sessions": s.admin.sessions, "analysis": NSNull(),
                                  "seasons_pending": 3, "previews_pending": 12, "previews_running": 2,
                                  "first_scans_done": [], "library_work": ["mode": "auto", "waiting": "playing"]])
            }
        case ("DELETE", 3, "sessions"):
            let id = parts[2]
            guard s.admin.sessions.contains(where: { $0["session_id"] as? String == id }) else { return nil }
            return admin(&s, request) { s, _ in
                s.admin.sessions.removeAll { $0["session_id"] as? String == id }
                s.admin.stopped.append((id, body(request)["message"] as? String))
                return noContent
            }
        case ("GET", 2, "system"):
            return admin(&s, request) { _, _ in json(200, systemInfo) }
        case ("GET", 3, "system") where parts[2] == "resources":
            return admin(&s, request) { s, _ in
                let since = request.query["since"]
                s.admin.resourceSinces.append(since)
                // Three samples at first, then one a read, 2 s apart.
                let count = since == nil ? 3 : 1
                let first = s.admin.samplesSent
                s.admin.samplesSent += count
                let samples = (first..<first + count).map { n -> [String: Any] in
                    ["at": 1_764_000_000_000 + n * 2000, "cpu": 20.0 + Double(n), "pley_cpu": 5.0,
                     "memory": 4_000_000_000, "pley_memory": 300_000_000, "net_in": 10_000, "net_out": 900_000,
                     "pley_out": 800_000]
                }
                return json(200, ["available": true, "interval_ms": 2000, "cpus": 8, "memory_total": 16_000_000_000,
                                  "samples": samples,
                                  "clients": [["user": "Sam", "device": "Pley for Android TV",
                                               "address": "192.168.1.31", "sent": 700_000],
                                              ["user": NSNull(), "device": NSNull(), "address": NSNull(),
                                               "sent": 100_000]]])
            }
        case ("GET", 3, "system") where parts[2] == "storage":
            return admin(&s, request) { s, _ in
                json(200, ["blobs": 120, "blob_bytes": s.admin.cleaned > 0 ? 9_000_000 : 12_000_000,
                           "media_folders": 40, "media_bytes": 800_000_000, "cache_bytes": 50_000_000])
            }
        case ("POST", 4, "system") where parts[2] == "storage" && parts[3] == "clean":
            return admin(&s, request) { s, _ in
                s.admin.cleaned += 1
                let first = s.admin.cleaned == 1
                return json(200, ["blobs_removed": first ? 3 : 0, "media_folders_removed": 0,
                                  "subtitles_removed": 0, "bytes_freed": first ? 3_000_000 : 0,
                                  "cache_files_removed": first ? 2 : 0, "cache_bytes_freed": first ? 1_000_000 : 0])
            }
        case ("GET", 2, "transcoder"):
            return admin(&s, request) { _, _ in
                json(200, ["available": true, "max_jobs": 4, "running_processes": 1, "hw_processes": 0,
                           "max_hw_jobs": 0, "work_dir_bytes": 120_000_000,
                           "counters": ["jobs_created": 12, "segments_produced": 400, "segments_served": 380,
                                        "bytes_served": 900_000_000, "probes": 30],
                           "jobs": [["id": "job-1", "label": "Dune: Part Two", "owner": "Sam", "state": "running",
                                     "info": ["video": "transcode", "video_in": "HEVC 3840×2160",
                                              "video_out": "H.264 1920×1080", "audio": "copy", "audio_in": "EAC3 5.1",
                                              "encoder": "h264_videotoolbox", "decoder": "videotoolbox",
                                              "pipeline": "gpu", "speed": 1.4]]]])
            }
        case ("GET", 2, "libraries") where request.query["order"] == "shared":
            return admin(&s, request) { s, _ in json(200, s.admin.libraries) }
        case ("GET", 3, "libraries") where Int(parts[2]) != nil && manages(s, request):
            let id = Int(parts[2])!
            return admin(&s, request) { s, _ in
                s.admin.libraries.first { $0["id"] as? Int == id }.map { json(200, $0) } ?? notFound(request.path)
            }
        case ("POST", 2, "libraries"):
            return admin(&s, request) { s, _ in
                let b = body(request)
                guard let name = b["name"] as? String, let kind = b["kind"] as? String,
                      let paths = b["paths"] as? [String], !paths.isEmpty
                else { return json(400, ["code": "bad_request", "message": "name, kind and paths"]) }
                s.admin.libraryChanges.append(request.body)
                let id = s.admin.nextLibrary
                s.admin.nextLibrary += 1
                var library: [String: Any] = ["id": id, "name": name, "kind": kind, "paths": paths, "item_count": 0,
                                              "scanning": true, "tmdb_collections": b["tmdb_collections"] as? Bool ?? true,
                                              "mixed": b["folder_kinds"] != nil]
                if let kinds = b["folder_kinds"] { library["folder_kinds"] = kinds }
                s.admin.libraries.append(library)
                return json(201, library)
            }
        case ("POST", 3, "libraries") where parts[2] == "scan":
            return admin(&s, request) { s, _ in
                for library in s.admin.libraries { if let id = library["id"] as? Int { setScan(&s, id, "queued") } }
                return noContent
            }
        case ("PUT", 3, "libraries") where parts[2] == "order":
            return admin(&s, request) { s, _ in
                guard let ids = body(request)["ids"] as? [Int], Set(ids) == Set(s.admin.libraries.compactMap { $0["id"] as? Int })
                else { return json(400, ["code": "bad_request", "message": "every library, once"]) }
                s.admin.libraries.sort { (ids.firstIndex(of: $0["id"] as? Int ?? 0) ?? 0) < (ids.firstIndex(of: $1["id"] as? Int ?? 0) ?? 0) }
                return json(200, s.admin.libraries)
            }
        case ("PATCH", 3, "libraries"):
            guard let id = Int(parts[2]) else { return nil }
            return admin(&s, request) { s, _ in
                guard let at = s.admin.libraries.firstIndex(where: { $0["id"] as? Int == id }) else {
                    return notFound(request.path)
                }
                let b = body(request)
                s.admin.libraryChanges.append(request.body)
                for key in ["name", "paths", "folder_kinds", "tmdb_collections"] where b[key] != nil {
                    s.admin.libraries[at][key] = b[key]
                }
                if b["folder_kinds"] != nil { s.admin.libraries[at]["mixed"] = true }
                return json(200, s.admin.libraries[at])
            }
        case ("DELETE", 3, "libraries"):
            guard let id = Int(parts[2]) else { return nil }
            return admin(&s, request) { s, _ in
                s.admin.libraries.removeAll { $0["id"] as? Int == id }
                return noContent
            }
        case ("POST", 4, "libraries") where parts[3] == "scan":
            guard let id = Int(parts[2]) else { return nil }
            return admin(&s, request) { s, _ in
                setScan(&s, id, body(request)["force"] as? Bool == true ? "probing" : "queued")
                return noContent
            }
        case ("POST", 2, "fs"):
            return admin(&s, request) { _, _ in
                switch body(request)["path"] as? String {
                case nil:
                    return json(200, ["path": NSNull(), "parent": NSNull(),
                                      "entries": [["name": "/", "path": "/"], ["name": "media", "path": "/mnt/media"]]])
                case "/mnt/media":
                    return json(200, ["path": "/mnt/media", "parent": "/mnt",
                                      "entries": [["name": "Movies", "path": "/mnt/media/Movies"],
                                                  ["name": "Shows", "path": "/mnt/media/Shows"]]])
                case let path?:
                    return json(200, ["path": path, "parent": (path as NSString).deletingLastPathComponent,
                                      "entries": []])
                }
            }
        case ("GET", 2, "users"):
            return admin(&s, request) { s, _ in json(200, s.admin.users) }
        case ("POST", 2, "users"):
            return admin(&s, request) { s, _ in
                var b = body(request)
                guard let username = b["username"] as? String, !username.isEmpty else {
                    return json(400, ["code": "bad_request", "message": "username is missing"])
                }
                if b["is_admin"] as? Bool == true {
                    return json(403, ["code": "forbidden", "message": "an administrator is made in Pley's web app"])
                }
                if (b["password"] as? String) == "password1" {
                    return json(400, ["code": "bad_request", "message": "that password is too common"])
                }
                b.removeValue(forKey: "password")
                b.removeValue(forKey: "pin")
                b["id"] = s.admin.nextUser
                s.admin.nextUser += 1
                b["name"] = (b["display_name"] as? String) ?? username
                s.admin.users.append(b)
                return json(201, b)
            }
        case ("PATCH", 3, "users"):
            guard let id = Int(parts[2]) else { return nil }
            return admin(&s, request) { s, _ in
                guard let at = s.admin.users.firstIndex(where: { $0["id"] as? Int == id }) else {
                    return notFound(request.path)
                }
                if s.admin.users[at]["is_admin"] as? Bool == true {
                    return json(403, ["code": "forbidden",
                                      "message": "another administrator's account is changed in Pley's web app"])
                }
                let b = body(request)
                s.admin.userChanges.append(request.body)
                if b["password"] as? String == "password1" {
                    return json(400, ["code": "bad_request", "message": "that password is too common"])
                }
                for (key, value) in b where key != "password" && key != "pin" {
                    s.admin.users[at][key] = value is NSNull ? nil : value
                }
                if b.keys.contains("pin") { s.admin.users[at]["has_pin"] = !(b["pin"] is NSNull) }
                if let name = b["display_name"] { s.admin.users[at]["name"] = name is NSNull ? s.admin.users[at]["username"] : name }
                return json(200, s.admin.users[at])
            }
        case ("DELETE", 3, "users"):
            guard let id = Int(parts[2]) else { return nil }
            return admin(&s, request) { s, _ in
                if s.admin.users.first(where: { $0["id"] as? Int == id })?["is_admin"] as? Bool == true {
                    return json(403, ["code": "forbidden",
                                      "message": "another administrator's account is changed in Pley's web app"])
                }
                s.admin.users.removeAll { $0["id"] as? Int == id }
                return noContent
            }
        case ("GET", 4, "users") where parts[3] == "devices":
            return admin(&s, request) { s, _ in
                let id = Int(parts[2]) ?? 0
                return json(200, s.admin.signedOut.contains(id) ? [] : [["id": "d1", "name": "Firefox on Windows",
                                                                         "ip": "192.168.1.40",
                                                                         "last_seen_at": 1_764_000_000]])
            }
        case ("DELETE", 4, "users") where parts[3] == "devices":
            return admin(&s, request) { s, _ in
                s.admin.signedOut.append(Int(parts[2]) ?? 0)
                return noContent
            }
        case ("GET", 4, "users") where parts[3] == "apps":
            return admin(&s, request) { s, _ in
                let id = Int(parts[2]) ?? 0
                return json(200, s.admin.signedOut.contains(id) ? [] : [[
                    "id": 7, "client_id": "https://pley-media-server.github.io/pley/oauth/android.json",
                    "name": "Pley for Android", "first_party": true, "host": "pley-media-server.github.io",
                    "scopes": ["library", "play"], "profile": ["id": id, "name": "Sam"],
                    "approved_by": ["id": id, "name": "Sam"], "device": "Android", "last_used_at": 1_764_000_000]])
            }
        case ("DELETE", 5, "users") where parts[3] == "apps":
            return admin(&s, request) { s, _ in
                s.admin.signedOut.append(Int(parts[2]) ?? 0)
                return noContent
            }
        case ("DELETE", 4, "users") where parts[3] == "two-step":
            return admin(&s, request) { _, _ in noContent }
        case ("GET", 2, "invites"):
            return admin(&s, request) { s, _ in json(200, s.admin.invites) }
        case ("POST", 2, "invites"):
            return admin(&s, request) { s, _ in
                var b = body(request)
                let code = "inv\(s.admin.invites.count + 1)abc"
                b["code"] = code
                b["created_at"] = 1_764_000_000
                b["uses_left"] = b["uses"]
                let days = b["expires_in_days"] as? Int ?? 0
                b["expires_at"] = days > 0 ? 1_764_000_000 + days * 86_400 : NSNull()
                s.admin.invites.append(b)
                return json(201, b)
            }
        case ("DELETE", 3, "invites"):
            let code = parts[2]
            return admin(&s, request) { s, _ in
                s.admin.invites.removeAll { $0["code"] as? String == code }
                return noContent
            }
        case ("GET", 3, "ratings") where parts[2] == "systems":
            return admin(&s, request) { _, _ in
                json(200, ["region": "US", "systems": [
                    ["country": "US", "name": "United States", "ratings": [
                        ["name": "G", "age": 0], ["name": "PG", "age": 10], ["name": "PG-13", "age": 13],
                        ["name": "R", "age": 17]]],
                    ["country": "GB", "name": "United Kingdom", "ratings": [
                        ["name": "U", "age": 0], ["name": "PG", "age": 8], ["name": "12A", "age": 12],
                        ["name": "15", "age": 15], ["name": "18", "age": 18]]],
                ]])
            }
        case ("GET", 2, "labels"):
            return admin(&s, request) { _, _ in
                json(200, [["label": "Kids", "items": 40, "rules": 1], ["label": "Horror", "items": 12, "rules": 0]])
            }
        default:
            return nil
        }
    }

    private static func setScan(_ s: inout State, _ id: Int, _ phase: String) {
        s.admin.scans.removeAll { $0["library_id"] as? Int == id }
        s.admin.scans.append(["library_id": id, "library_name": "Library \(id)", "phase": phase,
                              "processed": 0, "total": 0])
        if let at = s.admin.libraries.firstIndex(where: { $0["id"] as? Int == id }) {
            s.admin.libraries[at]["scanning"] = phase != "done"
        }
    }

    // MARK: What it holds

    nonisolated(unsafe) static let adminLibraries: [[String: Any]] = [
        ["id": 1, "name": "Movies", "kind": "movies", "paths": ["/mnt/media/Movies"], "item_count": 412,
         "scanned_at": 1_764_000_000, "scanning": false, "tmdb_collections": true, "mixed": false],
        ["id": 2, "name": "TV Shows", "kind": "shows", "paths": ["/mnt/media/Shows"], "item_count": 38,
         "scanned_at": 1_764_000_000, "scanning": false, "tmdb_collections": true, "mixed": false],
        ["id": 3, "name": "Music", "kind": "music", "paths": ["/mnt/media/Music"], "item_count": 120,
         "scanned_at": NSNull(), "scanning": false, "tmdb_collections": true, "mixed": false],
    ]

    nonisolated(unsafe) static let adminUsers: [[String: Any]] = [
        ["id": 2, "username": "alex", "name": "Alex", "is_admin": true, "home": true, "has_password": true,
         "all_libraries": true, "library_ids": [], "request_access": "auto"],
        ["id": 1, "username": "robin", "name": "Robin", "is_admin": true, "home": true, "has_password": true,
         "all_libraries": true, "library_ids": [], "request_access": "auto", "two_step": true],
        ["id": 3, "username": "sam", "name": "Sam", "home": true, "has_password": true, "has_pin": true,
         "all_libraries": false, "library_ids": [1], "max_age": 13, "request_access": "ask"],
        ["id": 4, "username": "kids", "name": "Kids", "managed": true, "home": true, "has_password": false,
         "all_libraries": true, "library_ids": [], "birth_month": "2016-03", "max_age": 10,
         "show_labels": ["Kids"], "request_access": "off"],
    ]

    nonisolated(unsafe) static let dashboardSession: [String: Any] = [
        "session_id": "s-sam", "user_id": 3, "username": "Sam", "device": "Living room TV",
        "item": ["id": 101, "library_id": 1, "kind": "movie", "title": "Dune: Part Two", "sort_title": "Dune: Part Two",
                 "duration_ms": 9_960_000, "added_at": 1_764_000_000, "backdrop_url": "/api/items/101/images/backdrop"],
        "method": "transcode", "position_ms": 600_000, "player": "pley", "state": "playing", "age_ms": 1000,
        "transcode": ["video": "transcode", "video_in": "HEVC 3840×2160", "video_out": "H.264 1920×1080",
                      "audio": "copy", "audio_in": "EAC3 5.1", "encoder": "h264_videotoolbox",
                      "decoder": "videotoolbox", "pipeline": "gpu", "speed": 1.4],
    ]

    nonisolated(unsafe) static let systemInfo: [String: Any] = [
        "name": "Living Room", "version": "0.1.20", "commit": "abc1234", "os": "linux", "arch": "x86_64",
        "uptime_secs": 200_000, "data_dir": "/data", "database": ["ok": true], "tmdb_key": false,
        "transcoder": ["available": true, "managed": true, "url": "http://127.0.0.1:7540", "version": "0.1.20",
                       "ffmpeg_version": "7.1", "encoders": ["libx264", "h264_videotoolbox"],
                       "hwaccels": ["videotoolbox"], "tonemapping": ["libplacebo"], "dolby_vision": true,
                       "max_jobs": 4, "active_jobs": 1],
        "counts": ["libraries": 3, "movies": 412, "shows": 38, "episodes": 900, "artists": 120, "albums": 300,
                   "tracks": 4000, "files": 5400, "users": 4],
    ]
}
