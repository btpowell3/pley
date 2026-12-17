import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// Manage server → Users: every account and managed profile, with what
/// each sees; one opens its page, Add user a new one.
struct UsersAdminView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: UsersAdminModel

    init(app: AppModel) {
        self.app = app
        _model = StateObject(wrappedValue: UsersAdminModel(app: app))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            AdminLoaded(load: model.users, retry: model.open) { users in
                List {
                    Group {
                        Section {
                            if users.isEmpty { Text(UsersWords.empty).mutedText() }
                            ForEach(users) { user in
                                NavigationLink(value: Screen.adminUser(user.id)) { row(user) }
                                    .accessibilityIdentifier("users.row.\(user.id)")
                            }
                        } header: {
                            Text(UsersWords.description)
                        }
                    }
                    .themedRows()
                }
                .themedList()
                .refreshable { await model.open() }
            }
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button(UsersWords.add, systemImage: "person.badge.plus") { app.shell.open(.newUser) }
                        .accessibilityIdentifier("users.add")
                }
            }
        }
        .navigationTitle(AdminSection.users.title)
        .task { await model.open() }
    }

    private func row(_ user: UserAccount) -> some View {
        HStack(spacing: 12) {
            AvatarView(app: app, name: user.name, path: user.avatarUrl, color: user.avatarColor, size: 40)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    Text(user.name).font(.body.weight(.medium))
                    if user.id == model.selfId { Text(UsersWords.you).mutedText() }
                }
                let access = AccessChoice(user)
                Text([AccessWords.libraries(access, model.libraries.value ?? []),
                      AccessWords.limit(access, model.ratingSystems)].compactMap { $0 }.joined(separator: " · "))
                    .font(.footnote).mutedText()
                badges(user)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func badges(_ user: UserAccount) -> some View {
        HStack(spacing: 4) {
            if user.isAdmin { AdminBadge(text: UsersWords.badgeAdmin, tint: .accent) }
            if user.managed { AdminBadge(text: UsersWords.badgeManaged) }
            if user.home { AdminBadge(text: UsersWords.badgeHome) }
            if user.disabled { AdminBadge(text: UsersWords.badgeDisabled, tint: .danger) }
            if user.hasPin { AdminBadge(text: UsersWords.badgePin) }
            if user.twoStep { AdminBadge(text: UsersWords.badgeTwoStep) }
            if Access.mustSetUpTwoStep(user, server: model.server) {
                AdminBadge(text: UsersWords.badgeTwoStepMissing, tint: .warning)
            }
        }
    }
}

/// An account's page: what an administrator changes on the web, each
/// change sent at once. One's own account and another administrator's
/// show what the server leaves to the web app instead of changing it.
struct UserAdminView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: UserAdminModel
    @State private var name = ""
    /// The display name was typed in and not sent yet.
    @State private var nameEdited = false
    @FocusState private var naming: Bool
    @State private var password = ""
    @State private var pin = ""
    @State private var confirmDisable = false
    @State private var confirmRemovePin = false
    @State private var confirmTwoStep = false
    @State private var confirmSignOut = false
    @State private var confirmDelete = false
    /// The access being chosen, until the server's answer shows it: "Only
    /// some" with no library ticked yet, or a label both always and never
    /// shown, can't be sent and stays here meanwhile.
    @State private var access: AccessChoice?

    init(app: AppModel, userId: Int) {
        self.app = app
        _model = StateObject(wrappedValue: UserAdminModel(app: app, userId: userId))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            AdminLoaded(load: model.page, retry: model.open) { page in form(page) }
        }
        .navigationTitle(model.page.value?.user.name ?? "")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task {
            await model.open()
            name = model.page.value?.user.displayName ?? ""
        }
        .onValueChange(of: model.deleted) { deleted in if deleted != nil { app.shell.back() } }
        .onDisappear(perform: saveName)
    }

    /// Sends the display name typed: on Return, as the field loses the
    /// focus, and as the page closes, so that it is never left unsaved.
    private func saveName() {
        guard nameEdited else { return }
        nameEdited = false
        let typed = name
        Task { await model.rename(typed) }
    }

    @ViewBuilder private func form(_ page: UserPage) -> some View {
        let user = page.user
        let readOnly = page.isSelf || page.otherAdmin
        Form {
            Group {
                Section {
                    HStack(spacing: 12) {
                        AvatarView(app: app, name: user.name, path: user.avatarUrl, color: user.avatarColor, size: 48)
                        VStack(alignment: .leading) {
                            Text(user.name).font(.headline)
                            Text(user.username).font(.footnote).mutedText()
                        }
                    }
                    if user.isAdmin {
                        LabeledContent(UsersWords.administrator) { Image(systemName: "checkmark") }
                    }
                } footer: {
                    if page.isSelf {
                        Text(UsersWords.ownAccount)
                    } else if page.otherAdmin {
                        Text(UsersWords.otherAdmin)
                    } else {
                        Text(UsersWords.adminInWeb)
                    }
                }
                if !readOnly {
                    editable(page)
                } else if page.isSelf {
                    accessOnly(page)
                }
                if !page.isSelf {
                    signIns(page)
                }
                if !readOnly {
                    Section {
                        Button(AdminWords.delete, role: .destructive) { confirmDelete = true }
                            .disabled(model.busy > 0 || page.lastAdmin)
                            .accessibilityIdentifier("user.delete")
                    }
                }
            }
            .themedRows()
        }
        .themedList()
        .disabled(model.busy > 0)
        .confirmationDialog(UsersWords.disableTitle(user.name), isPresented: $confirmDisable, titleVisibility: .visible) {
            Button(UsersWords.disableAction, role: .destructive) { Task { await model.setDisabled(true) } }
        } message: {
            Text(UsersWords.disableMessage(user.name))
        }
        .confirmationDialog(UsersWords.removePinTitle(user.name), isPresented: $confirmRemovePin,
                            titleVisibility: .visible) {
            Button(UsersWords.removePin, role: .destructive) { Task { await model.removePin() } }
        } message: {
            Text(UsersWords.removePinMessage(user.name))
        }
        .confirmationDialog(UsersWords.twoStepTurnOffTitle, isPresented: $confirmTwoStep, titleVisibility: .visible) {
            Button(UsersWords.twoStepTurnOff, role: .destructive) { Task { await model.turnOffTwoStep() } }
        }
        .confirmationDialog(UsersWords.signOutEverywhereConfirm(user.name), isPresented: $confirmSignOut,
                            titleVisibility: .visible) {
            Button(UsersWords.signOutEverywhere, role: .destructive) { Task { await model.signOutEverywhere() } }
        }
        .confirmationDialog(UsersWords.deleteTitle, isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(AdminWords.delete, role: .destructive) { Task { await model.delete() } }
        } message: {
            Text(UsersWords.deleteMessage(user.name))
        }
    }

    /// Everything an administrator changes of an account that isn't an administrator's own or another's.
    @ViewBuilder private func editable(_ page: UserPage) -> some View {
        let user = page.user
        Section {
            TextField(UsersWords.displayName, text: $name, prompt: Text(user.username))
                .focused($naming)
                .onSubmit(saveName)
                .onValueChange(of: name) { _ in if naming { nameEdited = true } }
                .onValueChange(of: naming) { focused in if !focused { saveName() } }
                .accessibilityIdentifier("user.displayName")
        } header: {
            Text(UsersWords.displayName)
        } footer: {
            Text(UsersWords.displayNameHint)
        }
        Section {
            SecureField(UsersWords.newPassword, text: $password)
                .textContentType(.newPassword)
                .accessibilityIdentifier("user.password")
            if !password.isEmpty {
                if let problem = Access.passwordProblem(password, username: user.username) {
                    Text(AccessWords.passwordProblem(problem)).dangerText()
                } else {
                    Button(AdminWords.save) {
                        Task { if await model.setPassword(password) { password = "" } }
                    }
                    .accessibilityIdentifier("user.password.save")
                }
            }
        } header: {
            Text(UsersWords.password)
        } footer: {
            if user.managed {
                Text(UsersWords.managedPasswordHint)
            } else if !user.hasPassword {
                Text(UsersWords.noPasswordHint)
            }
        }
        Section {
            Toggle(UsersWords.home, isOn: Binding(get: { user.home }, set: { on in Task { await model.setHome(on) } }))
                .accessibilityIdentifier("user.home")
        } footer: {
            Text(UsersWords.homeHint)
        }
        if !user.isAdmin {
            Section {
                Toggle(UsersWords.disabled, isOn: Binding(get: { user.disabled }, set: { on in
                    if on { confirmDisable = true } else { Task { await model.setDisabled(false) } }
                }))
                .accessibilityIdentifier("user.disabled")
            } footer: {
                Text(UsersWords.disabledHint)
            }
        }
        requestsSection(user)
        accessSection(user)
        Section {
            SecureField(UsersWords.pin, text: $pin)
                #if os(iOS)
                .keyboardType(.numberPad)
                #endif
                .accessibilityIdentifier("user.pin")
            if !pin.isEmpty {
                if Access.pinOk(pin) {
                    Button(AdminWords.save) { Task { if await model.setPin(pin) { pin = "" } } }
                } else {
                    Text(UsersWords.pinDigits).dangerText()
                }
            }
            if user.hasPin {
                Button(UsersWords.removePin, role: .destructive) { confirmRemovePin = true }
            }
        } header: {
            Text(UsersWords.pin)
        } footer: {
            Text(user.hasPin ? UsersWords.pinSet : UsersWords.pinHint)
        }
        if user.twoStep {
            Section {
                Button(UsersWords.twoStepTurnOff, role: .destructive) { confirmTwoStep = true }
                    .accessibilityIdentifier("user.twoStep.off")
            } header: {
                Text(UsersWords.twoStepTitle)
            } footer: {
                Text(model.server?.twoStepRequired == true ? UsersWords.twoStepHintRequired(user.name)
                    : UsersWords.twoStepHint)
            }
        }
    }

    /// The administrator's own account: what it sees isn't theirs to limit, and the rest is in Account.
    @ViewBuilder private func accessOnly(_ page: UserPage) -> some View {
        Section {
            Text(UsersWords.requestsAdmin).mutedText()
        } header: {
            Text(UsersWords.requests)
        }
    }

    @ViewBuilder private func requestsSection(_ user: UserAccount) -> some View {
        if let shown = Access.requestsShown(user) {
            Section {
                if user.isAdmin {
                    Text(AccessWords.requests(.auto))
                } else {
                    Picker(UsersWords.requests, selection: Binding(get: { shown },
                                                                   set: { access in Task { await model.setRequests(access) } })) {
                        ForEach([RequestAccess.ask, .auto, .off], id: \.self) { access in
                            Text(AccessWords.requests(access)).tag(access)
                        }
                    }
                    .accessibilityIdentifier("user.requests")
                }
            } header: {
                Text(UsersWords.requests)
            } footer: {
                Text(user.isAdmin ? UsersWords.requestsAdmin
                    : user.maxAge != nil ? UsersWords.requestsAgeLimit : UsersWords.requestsHint)
            }
        }
    }

    /// What the account sees, each change sent: an administrator's has no
    /// age limit or label exceptions, which don't apply to one.
    @ViewBuilder private func accessSection(_ user: UserAccount) -> some View {
        if !user.isAdmin {
            AccessFields(access: Binding(get: { access ?? AccessChoice(user) }, set: { next in
                access = next
                Task {
                    let before = AccessChoice(user)
                    if next.allLibraries != before.allLibraries || next.libraryIds != before.libraryIds {
                        if !next.noLibrary { await model.setLibraries(all: next.allLibraries, ids: next.libraryIds) }
                    }
                    if next.maxAge != before.maxAge || next.maxAgeSystem != before.maxAgeSystem
                        || next.birthMonth != before.birthMonth {
                        await model.setAgeLimit(next)
                    }
                    if next.showLabels != before.showLabels || next.hideLabels != before.hideLabels,
                       next.labelsInBoth.isEmpty {
                        await model.setLabels(show: next.showLabels, hide: next.hideLabels)
                    }
                    // Sent: the server's answer shows, unless another change came since.
                    if access == next, !next.noLibrary, next.labelsInBoth.isEmpty { access = nil }
                }
            }), libraries: model.libraries, systems: model.ratingSystems, readingSystems: model.readingSystems,
                         labels: model.labels, tmdbKey: model.tmdbKey, birthday: true)
        }
    }

    /// Its browsers' sign-ins and apps, signed out from here unless the account is another administrator's.
    @ViewBuilder private func signIns(_ page: UserPage) -> some View {
        Section {
            if let devices = model.devices.value {
                if devices.isEmpty { Text(UsersWords.noDevices).mutedText() }
                ForEach(devices) { device in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(device.name)
                        Text([device.ip, Words.relative(device.lastSeenAt)].compactMap { $0 }.joined(separator: " · "))
                            .font(.caption).mutedText()
                    }
                    .accessibilityElement(children: .combine)
                }
                if !devices.isEmpty || !(model.apps.value ?? []).isEmpty, !page.otherAdmin {
                    Button(UsersWords.signOutEverywhere, role: .destructive) { confirmSignOut = true }
                        .accessibilityIdentifier("user.signOutEverywhere")
                }
            } else {
                ProgressView()
            }
        } header: {
            Text(UsersWords.devicesTitle)
        }
        Section {
            if let apps = model.apps.value {
                if apps.isEmpty { Text(UsersWords.noApps).mutedText() }
                ForEach(apps) { grant in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(grant.label).font(.body.weight(.medium))
                        Text(grant.firstParty ? UsersWords.pleyApp : (grant.name.map(UsersWords.callsItself) ?? grant.host))
                            .font(.caption).mutedText()
                        Text([UsersWords.using(grant.profile.name), UsersWords.allowedBy(grant.approvedBy.name)]
                            .joined(separator: " · "))
                            .font(.caption).mutedText()
                        Text(grant.scopes.map(UsersWords.scope).joined(separator: ", "))
                            .font(.caption).mutedText()
                        Text([grant.device, grant.ip, UsersWords.lastActive(Words.relative(grant.lastUsedAt))]
                            .compactMap { $0 }.joined(separator: " · "))
                            .font(.caption).mutedText()
                    }
                    .accessibilityElement(children: .combine)
                    .swipeActions {
                        if !page.otherAdmin {
                            Button(UsersWords.signOut, role: .destructive) { Task { await model.signOut(grant) } }
                        }
                    }
                    .accessibilityAction(named: UsersWords.signOutApp(grant.label)) {
                        if !page.otherAdmin { Task { await model.signOut(grant) } }
                    }
                }
            } else {
                ProgressView()
            }
        } header: {
            Text(UsersWords.appsTitle)
        }
    }
}

/// Adding a user: a regular account or a managed profile, with its
/// fields, made with one button.
struct NewUserView: View {
    @ObservedObject private var app: AppModel
    @StateObject private var model: NewUserModel

    init(app: AppModel) {
        self.app = app
        _model = StateObject(wrappedValue: NewUserModel(app: app))
    }

    var body: some View {
        AdminGate(app: app, lost: model.lost) {
            Form {
                Group {
                    Section {
                        Picker(UsersWords.add, selection: $model.form.kind) {
                            ForEach(AccountKind.allCases, id: \.self) { kind in
                                Text(UsersWords.kind(kind)).tag(kind)
                            }
                        }
                        .pickerStyle(.segmented)
                        .accessibilityIdentifier("newUser.kind")
                    } footer: {
                        Text(UsersWords.kindText(model.form.kind))
                    }
                    Section {
                        TextField(UsersWords.username, text: $model.form.username)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            #endif
                            .accessibilityIdentifier("newUser.username")
                        TextField(UsersWords.displayName, text: $model.form.displayName)
                            .accessibilityIdentifier("newUser.displayName")
                        if !model.form.managed {
                            SecureField(UsersWords.password, text: $model.form.password)
                                .textContentType(.newPassword)
                                .accessibilityIdentifier("newUser.password")
                        }
                    } footer: {
                        Text(model.form.managed ? UsersWords.usernameManagedHint : UsersWords.displayNameHint)
                    }
                    Section {
                        Toggle(UsersWords.home, isOn: $model.form.home)
                    } footer: {
                        Text(UsersWords.homeHint)
                    }
                    Section {
                        Picker(UsersWords.requests, selection: Binding(get: { model.form.requests },
                                                                       set: { model.form.requestChoice = $0 })) {
                            ForEach([RequestAccess.ask, .auto, .off], id: \.self) { access in
                                Text(AccessWords.requests(access)).tag(access)
                            }
                        }
                    } footer: {
                        Text(model.form.access.maxAge != nil ? UsersWords.requestsAgeLimit : UsersWords.requestsHint)
                    }
                    AccessFields(access: $model.form.access, libraries: model.libraries, systems: model.ratingSystems,
                                 readingSystems: model.readingSystems, labels: model.labels, tmdbKey: model.tmdbKey,
                                 birthday: true)
                    Section {
                        SecureField(UsersWords.pin, text: $model.form.pin)
                            #if os(iOS)
                            .keyboardType(.numberPad)
                            #endif
                    } footer: {
                        Text(UsersWords.pinHint)
                    }
                    if let problem = model.problem {
                        Section { Text(problem).dangerText().accessibilityIdentifier("newUser.problem") }
                    }
                }
                .themedRows()
            }
            .themedList()
            .disabled(model.busy > 0)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(UsersWords.add) { Task { await model.create() } }
                        .disabled(model.busy > 0)
                        .accessibilityIdentifier("newUser.create")
                }
            }
        }
        .navigationTitle(UsersWords.add)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { await model.open() }
        .onValueChange(of: model.created) { created in if created != nil { app.shell.back() } }
    }
}
