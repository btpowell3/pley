import Foundation
import PleyModel

/// What an account sees, or what an invitation's accounts will (the web's
/// AccessFields, Android's `AccessChoice`): every library, including those
/// added later, or only `libraryIds`; movies and shows up to `maxAge`
/// (`nil`: no limit), picked and shown in `maxAgeSystem` (a country, or
/// `Access.ageSystem`; `nil`: the metadata region's), or following the age
/// of someone born in `birthMonth` ("2015-03", accounts only); and the
/// exceptions by label, titles always shown or never.
public struct AccessChoice: Equatable, Sendable {
    public var allLibraries = true
    public var libraryIds: [Int] = []
    public var maxAge: Int?
    public var maxAgeSystem: String?
    public var birthMonth: String?
    public var showLabels: [String] = []
    public var hideLabels: [String] = []

    public init() {}

    public init(_ user: UserAccount) {
        allLibraries = user.allLibraries
        libraryIds = user.libraryIds
        maxAge = user.maxAge
        maxAgeSystem = user.maxAgeSystem
        birthMonth = user.birthMonth
        showLabels = user.showLabels
        hideLabels = user.hideLabels
    }

    /// "Only some" without one chosen, which the web asks to fix before sending.
    public var noLibrary: Bool { !allLibraries && libraryIds.isEmpty }

    /// Labels both always and never shown, which the server refuses.
    public var labelsInBoth: [String] { Access.inBoth(showLabels, hideLabels) }
}

/// How an age limit is set: what the age limit row shows.
public enum LimitMode: String, CaseIterable, Hashable, Sendable {
    case none, rating, age, birthday
}

/// One choice of a system: an age and the ratings for it ("PG, TV-PG"); `rating` `nil` in plain ages.
public struct AgeLevel: Hashable, Sendable {
    public let age: Int
    public let rating: String?
}

/// The rules of an account's access, as the web's lib/access.ts and
/// Android's Access.kt have them.
public enum Access {
    /// The rating system of plain ages, 0 to 21.
    public static let ageSystem = "age"
    /// The age a limit that follows a birthday ends at, as the server's.
    public static let birthdayLimitEnds = 21
    public static let ages = Array(0...birthdayLimitEnds)
    /// The longest label the server keeps, in characters.
    public static let maxLabel = 120
    /// The shortest password the server takes.
    public static let minPasswordLength = 8

    /// "PG (film)": a rating's name, when it is at two ages, with which of films and TV it's for.
    public static func ratingFor(_ name: String, _ kind: String) -> String {
        kind == "tv" ? localized("\(name) (TV)") : localized("\(name) (film)")
    }

    /// The ages `system`'s ratings stand for, youngest first, with their
    /// names. A name that's at two ages (Canada's PG: 10 for a film, 8 on
    /// TV) says which.
    public static func ageLevels(_ systems: RatingSystems?, _ system: String) -> [AgeLevel] {
        guard let found = systems?.systems.first(where: { $0.country == system }) else {
            return ages.map { AgeLevel(age: $0, rating: nil) }
        }
        var agesOf: [String: Set<Int>] = [:]
        for rating in found.ratings { agesOf[rating.name, default: []].insert(rating.age) }
        var byAge: [Int: [String]] = [:]
        for rating in found.ratings {
            let name = rating.kind.map { (agesOf[rating.name]?.count ?? 0) > 1 ? ratingFor(rating.name, $0) : rating.name }
                ?? rating.name
            if !(byAge[rating.age] ?? []).contains(name) { byAge[rating.age, default: []].append(name) }
        }
        return byAge.keys.sorted().map { AgeLevel(age: $0, rating: byAge[$0]!.joined(separator: ", ")) }
    }

    public static func limitMode(_ systems: RatingSystems?, _ access: AccessChoice) -> LimitMode {
        if access.birthMonth != nil { return .birthday }
        guard let maxAge = access.maxAge else { return .none }
        return shownSystem(systems, access.maxAgeSystem, maxAge) == ageSystem ? .age : .rating
    }

    /// Whether `access`'s limit can only be told and shown with the rating
    /// systems: one set, not by birthday, nor a plain age. While they are
    /// read, such a limit isn't shown, as it would read as a plain age.
    public static func limitNeedsSystems(_ access: AccessChoice) -> Bool {
        access.maxAge != nil && access.birthMonth == nil && access.maxAgeSystem != ageSystem
    }

    /// The country to pick a rating in: the one stored, else the metadata region, else the US.
    public static func ratingSystem(_ systems: RatingSystems?, stored: String?) -> String? {
        let countries = systems?.systems ?? []
        func has(_ code: String?) -> Bool { code.map { c in countries.contains { $0.country == c } } ?? false }
        if has(stored) { return stored }
        if has(systems?.region) { return systems?.region }
        // A region without ratings here reads ratings without a country as the US's, as the server does.
        if has("US") { return "US" }
        return countries.first?.country
    }

    /// The system a limit shows in: the one stored, else the metadata
    /// region's, else plain ages; and plain ages when the system has no
    /// rating for the limit (8 in the US), so that it never reads as no limit.
    public static func shownSystem(_ systems: RatingSystems?, _ stored: String?, _ maxAge: Int?) -> String {
        func has(_ code: String?) -> Bool {
            guard let code else { return false }
            return code == ageSystem || (systems?.systems ?? []).contains { $0.country == code }
        }
        let system: String
        if let stored, has(stored) {
            system = stored
        } else if let region = systems?.region, has(region) {
            system = region
        } else {
            system = ageSystem
        }
        guard let maxAge, system != ageSystem else { return system }
        return ageLevels(systems, system).contains { $0.age == maxAge } ? system : ageSystem
    }

    /// The limit to keep when the system changes: the new system's highest at or below it, else its lowest.
    public static func age(in systems: RatingSystems?, _ system: String, near maxAge: Int?) -> Int? {
        guard let maxAge else { return nil }
        let ages = ageLevels(systems, system).map(\.age)
        return ages.last { $0 <= maxAge } ?? ages.first ?? maxAge
    }

    /// The ratings a limit is shown as ("PG-13"); `nil` in plain ages.
    public static func limitRating(_ systems: RatingSystems?, stored: String?, maxAge: Int) -> String? {
        ageLevels(systems, shownSystem(systems, stored, maxAge)).first { $0.age == maxAge }?.rating
    }

    /// "2015-03" → its year and month; `nil` when it isn't one.
    public static func parseBirthMonth(_ birthMonth: String) -> (year: Int, month: Int)? {
        let parts = birthMonth.split(separator: "-")
        guard parts.count == 2, parts[0].count == 4, parts[1].count == 2, let year = Int(parts[0]),
              let month = Int(parts[1]), (1...12).contains(month)
        else { return nil }
        return (year, month)
    }

    public static func birthMonth(year: Int, month: Int) -> String {
        String(format: "%04d-%02d", locale: Locale(identifier: "en_US_POSIX"), year, month)
    }

    /// Today's year and month, in the device's calendar.
    public static func today(_ date: Date = Date()) -> (year: Int, month: Int) {
        let parts = Calendar(identifier: .gregorian).dateComponents([.year, .month], from: date)
        return (parts.year ?? 2026, parts.month ?? 1)
    }

    /// The limit of someone born in `birthMonth` (their age, which goes up
    /// on the first of the month they were born in), as the server works
    /// it out; `nil` from `birthdayLimitEnds`.
    public static func birthdayLimit(_ birthMonth: String, today: (year: Int, month: Int) = today()) -> Int? {
        guard let born = parseBirthMonth(birthMonth) else { return nil }
        let age = max(0, today.year - born.year - (today.month < born.month ? 1 : 0))
        return age < birthdayLimitEnds ? age : nil
    }

    /// The years a birthday is picked from: this one and the
    /// `birthdayLimitEnds` before, newest first, and `birthMonth`'s.
    public static func birthYears(_ birthMonth: String?, today: (year: Int, month: Int) = today()) -> [Int] {
        let years = (0...birthdayLimitEnds).map { today.year - $0 }
        guard let born = birthMonth.flatMap(parseBirthMonth)?.year, !years.contains(born) else { return years }
        return years + [born]
    }

    /// A label as the server matches it: the case of its letters A to Z
    /// doesn't count, as in its database ("Kids" is "kids", "École" isn't
    /// "école").
    public static func labelKey(_ label: String) -> String {
        String(label.unicodeScalars.map { ("A"..."Z").contains($0) ? Character(Unicode.Scalar($0.value + 32)!) : Character($0) })
    }

    /// `labels` with `text` added, trimmed: unchanged when it's empty or there already.
    public static func adding(_ text: String, to labels: [String]) -> [String] {
        let label = String(text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(maxLabel))
        guard !label.isEmpty, !labels.contains(where: { labelKey($0) == labelKey(label) }) else { return labels }
        return labels + [label]
    }

    /// Labels in both lists, as the server matches them.
    public static func inBoth(_ show: [String], _ hide: [String]) -> [String] {
        show.filter { s in hide.contains { labelKey($0) == labelKey(s) } }
    }

    /// Whether two lists hold the same labels, whatever their order.
    public static func sameLabels(_ a: [String], _ b: [String]) -> Bool { a.count == b.count && a.allSatisfy(b.contains) }

    /// What's wrong with a new password that can be told without asking the server.
    public enum PasswordProblem: Equatable, Sendable { case tooShort, sameAsUsername }

    /// `password`'s problem for the account `username`, or `nil`; the server also refuses common passwords.
    public static func passwordProblem(_ password: String, username: String = "") -> PasswordProblem? {
        if password.unicodeScalars.count < minPasswordLength { return .tooShort }
        let name = username.trimmingCharacters(in: .whitespacesAndNewlines)
        if !name.isEmpty, password.lowercased() == name.lowercased() { return .sameAsUsername }
        return nil
    }

    /// A profile's PIN: 4 to 8 digits.
    public static func pinOk(_ pin: String) -> Bool {
        (4...8).contains(pin.count) && pin.allSatisfy { $0.isASCII && $0.isNumber }
    }

    /// Whether `user` has to set up two-step sign-in at their next sign-in, which the server requires.
    public static func mustSetUpTwoStep(_ user: UserAccount, server: ServerInfo?) -> Bool {
        server?.twoStepRequired == true && user.hasPassword && !user.managed && !user.twoStep
    }

    /// What may `user` do with requests, as the page shows it: always approved for an administrator.
    public static func requestsShown(_ user: UserAccount) -> RequestAccess? {
        user.isAdmin && !user.managed ? .auto : user.requestAccess
    }

    /// What a new account may do with requests until it is chosen: as the
    /// server decides for one made without it, a managed profile, or one
    /// with an age limit, may not ask; others ask an administrator.
    public static func requestsByDefault(managed: Bool, maxAge: Int?) -> RequestAccess {
        managed || maxAge != nil ? .off : .ask
    }
}

extension AccessChoice {
    /// The access with its age limit set `mode`'s way, kept as near as it
    /// can be, and strict when there was none (the web's AccessFields
    /// setMode). `birthday`: the limit can follow one (accounts, not
    /// invitations); a limit set another way then stops following it.
    public func with(_ mode: LimitMode, _ systems: RatingSystems?, birthday: Bool,
                     today: (year: Int, month: Int) = Access.today()) -> AccessChoice {
        var fixed = self
        if birthday { fixed.birthMonth = nil }
        switch mode {
        case .none:
            fixed.maxAge = nil
        case .age:
            fixed.maxAgeSystem = Access.ageSystem
            fixed.maxAge = maxAge ?? 0
        case .birthday:
            // Born this month, as many years ago as the limit was: the limit stays.
            return withBirthMonth(Access.birthMonth(year: today.year - (maxAge ?? 10), month: today.month),
                                  today: today)
        case .rating:
            guard let country = Access.ratingSystem(systems, stored: maxAgeSystem) else { return self }
            // The region's ratings stay "the region's" (nil) unless another country is picked.
            fixed.maxAgeSystem = maxAgeSystem == nil && country == systems?.region ? nil : country
            fixed.maxAge = Access.age(in: systems, country, near: maxAge ?? 0)
        }
        return fixed
    }

    /// The limit picked in `system`'s ratings, kept as near as it can be.
    public func withSystem(_ systems: RatingSystems?, _ system: String) -> AccessChoice {
        var out = self
        out.maxAgeSystem = system
        out.maxAge = Access.age(in: systems, system, near: maxAge)
        return out
    }

    /// A plain age, kept as one, so that one a rating also has (12 in the UK) doesn't turn into that rating.
    public func withAge(_ age: Int) -> AccessChoice {
        var out = self
        out.maxAgeSystem = Access.ageSystem
        out.maxAge = age
        return out
    }

    /// A limit that follows the age of someone born in `birthMonth`.
    public func withBirthMonth(_ birthMonth: String, today: (year: Int, month: Int) = Access.today()) -> AccessChoice {
        var out = self
        out.birthMonth = birthMonth
        out.maxAge = Access.birthdayLimit(birthMonth, today: today)
        return out
    }
}

/// The words of who sees what: accounts' and invitations' access.
public enum AccessWords {
    public static var libraries: String { localized("Libraries") }
    public static var allLibraries: String { localized("All libraries") }
    public static var onlySome: String { localized("Only some") }
    public static var includesLater: String { localized("Includes libraries you add later.") }
    public static var noLibrariesYet: String { localized("No libraries yet.") }
    public static var noLibraries: String { localized("No libraries") }
    public static func librariesCount(_ n: Int) -> String { localized("\(n) libraries") }
    public static var ageLimit: String { localized("Age limit") }
    public static func mode(_ mode: LimitMode) -> String {
        switch mode {
        case .none: localized("No limit")
        case .rating: localized("By rating")
        case .age: localized("By age")
        case .birthday: localized("By birthday")
        }
    }
    public static var ratingSystem: String { localized("Rating system") }
    public static var rating: String { localized("Rating") }
    public static var age: String { localized("Age") }
    public static func ratingOption(_ rating: String, age: Int) -> String { localized("\(rating) (age \(age))") }
    public static func ageValue(_ age: Int) -> String { localized("Age \(age)") }
    public static var hintNone: String { localized("Every movie and show, rated or not.") }
    public static func hintRating(_ age: Int, _ rating: String) -> String {
        age == 0 ? localized("Titles for all ages only, such as \(rating), from any country.")
            : localized("Titles suitable for age \(age): \(rating) and gentler ratings, from any country.")
    }
    public static func hintAge(_ age: Int) -> String {
        age == 0 ? localized("Titles for all ages only, from any country's ratings.")
            : localized("Titles suitable for age \(age), from any country's ratings.")
    }
    public static var birthMonth: String { localized("Birthday month") }
    public static var birthYear: String { localized("Year") }
    public static func hintBirthday(month: String, ends: String) -> String {
        localized("The limit goes up each year on the first of \(month), and ends in \(ends).")
    }
    public static func hintGrownUp(_ age: Int) -> String { localized("No limit: they're \(age) or older.") }
    public static var unratedTitle: String { localized("Unrated movies are hidden") }
    public static var unratedText: String {
        localized("Without a TMDB key, only NFO files give movies a rating. A key is added in Pley's web app.")
    }
    public static func upTo(_ rating: String) -> String { localized("Up to \(rating)") }
    public static func upToAge(_ age: Int) -> String { localized("Up to age \(age)") }
    public static func upToByBirthday(_ rating: String, age: Int) -> String {
        localized("Up to \(rating) (age \(age), by birthday)")
    }
    public static func upToAgeByBirthday(_ age: Int) -> String { localized("Up to age \(age) (by birthday)") }
    public static var exceptions: String { localized("Exceptions") }
    public static var exceptionsHint: String {
        localized("By the labels on titles, which you set in a title's Edit details in Pley's web app.")
    }
    public static var showLabels: String { localized("Always show") }
    public static var showLabelsHint: String { localized("Titles with one of these labels show even above the age limit.") }
    public static var hideLabels: String { localized("Never show") }
    public static var hideLabelsHint: String { localized("Titles with one of these labels never show, whatever their rating.") }
    public static func removeLabel(_ label: String) -> String { localized("Remove \(label)") }
    public static func labelsInBoth(_ labels: [String]) -> String {
        localized("A label can't be both always and never shown: \(Words.names(labels)).")
    }
    public static var labelPlaceholder: String { localized("Add a label") }
    public static var labelInRules: String { localized("In exceptions") }
    public static func labelCreate(_ label: String) -> String { localized("Add “\(label)”") }
    public static func labelTitles(_ n: Int) -> String { localized("\(n) titles") }

    /// A month's name in the language shown: "March".
    public static func monthName(_ month: Int) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = ShownLanguage.locale
        let names = calendar.standaloneMonthSymbols
        return names.indices.contains(month - 1) ? names[month - 1] : String(month)
    }

    /// "March 2036": a month and its year in the language shown.
    public static func monthAndYear(year: Int, month: Int) -> String {
        var parts = DateComponents()
        parts.year = year
        parts.month = month
        parts.day = 1
        let date = Calendar(identifier: .gregorian).date(from: parts) ?? Date()
        let style = Date.FormatStyle(date: .omitted, time: .omitted).month(.wide).year().locale(ShownLanguage.locale)
        return date.formatted(style)
    }

    /// What a limit says in a row: "Up to PG-13", "Up to age 12 (by
    /// birthday)"; `nil` without a limit.
    public static func limit(_ access: AccessChoice, _ systems: RatingSystems?) -> String? {
        guard let maxAge = access.maxAge else { return nil }
        let rating = Access.limitRating(systems, stored: access.maxAgeSystem, maxAge: maxAge)
        if access.birthMonth != nil {
            return rating.map { upToByBirthday($0, age: maxAge) } ?? upToAgeByBirthday(maxAge)
        }
        return rating.map(upTo) ?? upToAge(maxAge)
    }

    /// What a row says of the libraries: "All libraries", "2 libraries", or their names when one.
    public static func libraries(_ access: AccessChoice, _ all: [Library]) -> String {
        if access.allLibraries { return allLibraries }
        let picked = all.filter { access.libraryIds.contains($0.id) }
        if picked.isEmpty { return noLibraries }
        return picked.count == 1 ? picked[0].name : librariesCount(picked.count)
    }

    /// Requests' choices, as Users shows them.
    public static func requests(_ access: RequestAccess) -> String {
        switch access {
        case .auto: localized("May ask, approved as asked")
        case .off: localized("May not ask")
        default: localized("May ask, for an administrator to approve")
        }
    }

    public static func passwordProblem(_ problem: Access.PasswordProblem) -> String {
        switch problem {
        case .tooShort: localized("Use at least \(Access.minPasswordLength) characters for the password.")
        case .sameAsUsername: localized("The password can't be the username.")
        }
    }
}
