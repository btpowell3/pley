import PleyModel
import PleyPlayerViews
import PleyScreens
import SwiftUI

/// What an account sees, or what an invitation's accounts will (the web's
/// AccessFields): every library or only some; an age limit by a country's
/// rating, by age, or (`birthday`, accounts only) by birthday; and titles
/// always or never shown by their labels. Each change goes through
/// `access`: an account's page sends it at once, a form keeps it.
struct AccessFields: View {
    @Binding var access: AccessChoice
    let libraries: [Library]
    let systems: RatingSystems?
    let readingSystems: Bool
    let labels: [LabelUse]
    /// Whether the server has a TMDB key; `nil` when it doesn't say.
    let tmdbKey: Bool?
    let birthday: Bool
    var disabled = false

    var body: some View {
        librariesSection
        limitSection
        LabelsSection(title: AccessWords.showLabels, hint: AccessWords.showLabelsHint, labels: labels,
                      chosen: Binding(get: { access.showLabels }, set: { access.showLabels = $0 }),
                      id: "show")
            .disabled(disabled)
        LabelsSection(title: AccessWords.hideLabels, hint: AccessWords.hideLabelsHint, labels: labels,
                      chosen: Binding(get: { access.hideLabels }, set: { access.hideLabels = $0 }),
                      id: "hide")
            .disabled(disabled)
        if !access.labelsInBoth.isEmpty {
            Section {
                Text(AccessWords.labelsInBoth(access.labelsInBoth)).dangerText()
            }
        }
    }

    // MARK: Libraries

    private var librariesSection: some View {
        Section {
            Picker(AccessWords.libraries, selection: Binding(get: { access.allLibraries },
                                                             set: { access.allLibraries = $0 })) {
                Text(AccessWords.allLibraries).tag(true)
                Text(AccessWords.onlySome).tag(false)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("access.allLibraries")
            if !access.allLibraries {
                if libraries.isEmpty {
                    Text(AccessWords.noLibrariesYet).mutedText()
                }
                ForEach(libraries) { library in
                    Toggle(library.name, isOn: Binding(
                        get: { access.libraryIds.contains(library.id) },
                        set: { on in
                            var ids = access.libraryIds.filter { $0 != library.id }
                            if on { ids.append(library.id) }
                            access.libraryIds = ids
                        }))
                    .accessibilityIdentifier("access.library.\(library.id)")
                }
            }
        } header: {
            Text(AccessWords.libraries)
        } footer: {
            if access.allLibraries { Text(AccessWords.includesLater) }
        }
        .disabled(disabled)
    }

    // MARK: Age limit

    @ViewBuilder private var limitSection: some View {
        let waiting = readingSystems && Access.limitNeedsSystems(access)
        Section {
            if waiting {
                ProgressView()
            } else {
                let mode = Access.limitMode(systems, access)
                Picker(AccessWords.ageLimit, selection: Binding(
                    get: { mode },
                    set: { access = access.with($0, systems, birthday: birthday) })) {
                    ForEach(modes, id: \.self) { mode in
                        Text(AccessWords.mode(mode)).tag(mode)
                    }
                }
                .accessibilityIdentifier("access.limitMode")
                switch mode {
                case .rating: ratingRows
                case .age: agePicker
                case .birthday: birthdayRows
                case .none: EmptyView()
                }
            }
        } header: {
            Text(AccessWords.ageLimit)
        } footer: {
            if !waiting {
                VStack(alignment: .leading, spacing: 6) {
                    Text(hint)
                    if tmdbKey == false, access.maxAge != nil {
                        Text(AccessWords.unratedTitle + ". " + AccessWords.unratedText)
                    }
                }
            }
        }
        .disabled(disabled)
    }

    private var modes: [LimitMode] {
        let all: [LimitMode] = (systems?.systems.isEmpty ?? true) ? [.none, .age, .birthday] : LimitMode.allCases
        return birthday ? all : all.filter { $0 != .birthday }
    }

    private var country: String {
        Access.shownSystem(systems, access.maxAgeSystem, access.maxAge)
    }

    @ViewBuilder private var ratingRows: some View {
        Picker(AccessWords.ratingSystem, selection: Binding(
            get: { country },
            set: { access = access.withSystem(systems, $0) })) {
            ForEach(systems?.systems ?? [], id: \.country) { system in
                Text(system.name).tag(system.country)
            }
        }
        Picker(AccessWords.rating, selection: Binding(
            get: { access.maxAge ?? 0 },
            set: { age in
                var next = access
                next.maxAge = age
                next.maxAgeSystem = access.maxAgeSystem ?? (country == systems?.region ? nil : country)
                access = next
            })) {
            ForEach(Access.ageLevels(systems, country), id: \.age) { level in
                Text(AccessWords.ratingOption(level.rating ?? "", age: level.age)).tag(level.age)
            }
        }
        .accessibilityIdentifier("access.rating")
    }

    private var agePicker: some View {
        Picker(AccessWords.age, selection: Binding(get: { access.maxAge ?? 0 }, set: { access = access.withAge($0) })) {
            ForEach(Access.ages, id: \.self) { age in
                Text(AccessWords.ageValue(age)).tag(age)
            }
        }
        .accessibilityIdentifier("access.age")
    }

    @ViewBuilder private var birthdayRows: some View {
        let born = access.birthMonth.flatMap(Access.parseBirthMonth) ?? Access.today()
        Picker(AccessWords.birthMonth, selection: Binding(
            get: { born.month },
            set: { access = access.withBirthMonth(Access.birthMonth(year: born.year, month: $0)) })) {
            ForEach(1...12, id: \.self) { month in
                Text(AccessWords.monthName(month)).tag(month)
            }
        }
        Picker(AccessWords.birthYear, selection: Binding(
            get: { born.year },
            set: { access = access.withBirthMonth(Access.birthMonth(year: $0, month: born.month)) })) {
            ForEach(Access.birthYears(access.birthMonth), id: \.self) { year in
                Text(verbatim: String(year)).tag(year)
            }
        }
        .accessibilityIdentifier("access.birthYear")
    }

    /// What the limit means, under it.
    private var hint: String {
        switch Access.limitMode(systems, access) {
        case .none:
            return AccessWords.hintNone
        case .rating:
            let age = access.maxAge ?? 0
            let rating = Access.limitRating(systems, stored: access.maxAgeSystem, maxAge: age) ?? ""
            return AccessWords.hintRating(age, rating)
        case .age:
            return AccessWords.hintAge(access.maxAge ?? 0)
        case .birthday:
            guard let birthMonth = access.birthMonth, let born = Access.parseBirthMonth(birthMonth) else { return "" }
            guard access.maxAge != nil else { return AccessWords.hintGrownUp(Access.birthdayLimitEnds) }
            return AccessWords.hintBirthday(
                month: AccessWords.monthName(born.month),
                ends: AccessWords.monthAndYear(year: born.year + Access.birthdayLimitEnds, month: born.month))
        }
    }
}

/// Labels always or never shown: those chosen, removed with a swipe, and
/// one added by typing it or picking one titles carry.
private struct LabelsSection: View {
    let title: String
    let hint: String
    let labels: [LabelUse]
    @Binding var chosen: [String]
    let id: String
    @State private var typed = ""

    var body: some View {
        Section {
            ForEach(chosen, id: \.self) { label in
                Text(label)
                    .swipeActions {
                        Button(AccessWords.removeLabel(label), systemImage: "minus.circle", role: .destructive) {
                            chosen.removeAll { $0 == label }
                        }
                    }
                    .accessibilityAction(named: AccessWords.removeLabel(label)) { chosen.removeAll { $0 == label } }
            }
            HStack {
                TextField(AccessWords.labelPlaceholder, text: $typed)
                    .autocorrectionDisabled()
                    .onSubmit(add)
                    .accessibilityIdentifier("access.label.\(id)")
                if !suggestions.isEmpty {
                    Menu {
                        ForEach(suggestions, id: \.label) { use in
                            Button {
                                chosen = Access.adding(use.label, to: chosen)
                            } label: {
                                Text(use.label)
                                Text(use.rules > 0 && use.items == 0 ? AccessWords.labelInRules
                                    : AccessWords.labelTitles(use.items))
                            }
                        }
                    } label: {
                        Image(systemName: "tag").accessibilityLabel(AccessWords.labelPlaceholder)
                    }
                }
            }
            let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                Button(AccessWords.labelCreate(trimmed), action: add)
            }
        } header: {
            Text(title)
        } footer: {
            Text(hint)
        }
    }

    /// The labels titles carry or rules name, not chosen yet, matching what is typed.
    private var suggestions: [LabelUse] {
        let typedKey = Access.labelKey(typed.trimmingCharacters(in: .whitespacesAndNewlines))
        return labels.filter { use in
            !chosen.contains { Access.labelKey($0) == Access.labelKey(use.label) }
                && (typedKey.isEmpty || Access.labelKey(use.label).contains(typedKey))
        }
    }

    private func add() {
        chosen = Access.adding(typed, to: chosen)
        typed = ""
    }
}
