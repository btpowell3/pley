import Foundation
import os
@testable import PleyAuth
import PleyModel
@testable import PleyNetwork
import PleyTesting
import Testing

/// Managing the server (`server`): asked for by iPhones and iPads in the
/// browser, where the server lists it, and never with a code.
@Suite struct ManageServerSignInTests {
    private func signIn(_ server: FixtureServer, client: AppClient,
                        authenticator: FakeWebAuthenticator = FakeWebAuthenticator()) async throws -> StoredTokens {
        try await WebSignIn(client: client).run(origin: server.origin, metadata: try await metadata(server),
                                                authenticator: authenticator, store: MemoryTokenStore(),
                                                endpoints: endpoints())
    }

    @Test func anIPhoneAsksForItWhereTheServerListsIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.listServerScope()
        let tokens = try await signIn(server, client: .ios)
        #expect(tokens.scopes.contains("server"))
        #expect(server.requests("/oauth/authorize").map { $0.query["scope"] } == [FixtureServer.allScopes + " server"])
    }

    @Test func aServerThatDoesntListItIsNeverAskedForIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        let tokens = try await signIn(server, client: .ios)
        #expect(tokens.scope == FixtureServer.allScopes)
        #expect(server.requests("/oauth/authorize").count == 1)
    }

    @Test func aServerFromBeforeIPhonesCouldManageItIsNeverAskedForIt() async throws {
        // It lists `server`, for Android's phones, but would refuse it to an
        // iPhone once the person had signed in: the sheet shows once.
        let server = try await fixture()
        defer { server.stop() }
        server.listServerScope()
        server.refuseServerScope()
        let shown = OSAllocatedUnfairLock(initialState: 0)
        let tokens = try await signIn(server, client: .ios, authenticator: FakeWebAuthenticator { back in
            shown.withLock { $0 += 1 }
            return back
        })
        #expect(shown.withLock { $0 } == 1)
        #expect(tokens.scope == FixtureServer.allScopes)
        #expect(server.requests("/oauth/authorize").map { $0.query["scope"] } == [FixtureServer.allScopes])
    }

    @Test func otherRefusalsAreNotAskedAgain() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.listServerScope()
        server.setAuthorizeError("access_denied")
        await #expect(throws: AuthError.refused) { try await signIn(server, client: .ios) }
        #expect(server.requests("/oauth/authorize").count == 1)
    }

    @Test func theMacNeverAsksForIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.listServerScope()
        let tokens = try await signIn(server, client: .macos)
        #expect(tokens.scope == FixtureServer.allScopes)
    }

    @Test func aCodeNeverAsksForIt() async throws {
        let server = try await fixture()
        defer { server.stop() }
        server.listServerScope()
        let signIn = DeviceSignIn(metadata: try await metadata(server), client: .ios, store: MemoryTokenStore(),
                                  endpoints: endpoints())
        _ = try await signIn.start()
        #expect(server.requests("/api/oauth/device").count == 1)
        let m = try await metadata(server)
        #expect(m.scope == FixtureServer.allScopes)
        #expect(m.scope(managing: true) == FixtureServer.allScopes + " server")
    }

    @Test func onlyIPhonesAndIPadsManage() {
        #expect(AppClient.ios.managesServer)
        #expect(!AppClient.macos.managesServer && !AppClient.tvos.managesServer)
    }
}
