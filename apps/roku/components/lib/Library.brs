' A library's page as the web app has it (apps/web/src/pages/LibraryPage.tsx):
' its tabs (Recommended, Library, and Collections for movies and shows),
' and the Library tab's listing (a music library's artists or albums),
' sort and filters. A library opens on Recommended; the listing, sort and
' filters it was left with are kept on the Roku for each server, profile
' and library, and the Library tab shows them again.

' The tabs of a library of kind, in order.
function libTabs(kind as string) as object
    if kind = "music" then return ["recommended", "library"]
    return ["recommended", "library", "collections"]
end function

function libTabLabel(which as string) as string
    if which = "recommended" then return t("browse.library.tabs.recommended")
    if which = "collections" then return t("browse.library.tabs.collections")
    return t("browse.library.tabs.library")
end function

' What the Library tab of a library of kind can list, as the web's toggle:
' a music library its artists ("", the library's own titles) or its albums
' ("albums", kind=album); none for the rest, which list their own titles.
function libLists(kind as string) as object
    if kind = "music" then return ["", "albums"]
    return []
end function

' The listings as chips before the sort's, the one shown selected and led
' by the accent's check, as a chosen filter is: Artists and Albums in a
' music library, none elsewhere.
function libListChips(kind as string, list as string) as object
    chips = []
    for each shown in libLists(kind)
        label = t("browse.library.listing.artists")
        if shown = "albums" then label = t("browse.library.listing.albums")
        chip = { label: label, selected: shown = list, width: 0 }
        if chip.selected then chip.icon = "check"
        chips.Push(chip)
    end for
    return chips
end function

' The other listing chosen: the top of it, by title A to Z, as each listing
' sorts by its own things; the filters stay, as on the web.
sub libChooseList(view as object, list as string)
    view.list = list
    view.sort = "title"
    view.order = libDefaultOrder("title")
end sub

' The Library tab's count: "8 albums" for the albums, which the library's
' own count, of its artists, doesn't give.
function libListedCount(count as dynamic, kind as string, list as string) as string
    if list = "albums" then return t("browse.counts.albums", { count: Int(httpNumber(count, 0)) })
    return fmtCount(count, kind)
end function

' The sorts a library of kind offers, in order: [{ id, label }]; a music
' library's albums (list "albums") by year too.
function libSorts(kind as string, list = "" as string) as object
    ids = ["title", "year", "added", "rating", "user_rating", "release", "duration", "last_played", "bitrate"]
    if kind = "music" then ids = ["title", "added", "user_rating", "last_played"]
    if kind = "music" and list = "albums" then ids = ["title", "year", "added", "user_rating", "last_played"]
    sorts = []
    for each id in ids
        if kind <> "shows" or id <> "duration" then sorts.Push({ id: id, label: t("browse.library.sorts." + libSortKey(id)) })
    end for
    return sorts
end function

' A sort's key among the words ("user_rating" → "userRating"); a sort this
' version doesn't know is Title's.
function libSortKey(sort as string) as string
    keys = { title: "title", year: "year", added: "added", rating: "rating", user_rating: "userRating", release: "release", duration: "duration", last_played: "lastPlayed", bitrate: "bitrate" }
    key = keys[sort]
    if key = invalid then return "title"
    return key
end function

' A sort's own order: A to Z for titles, newest or highest first for the rest.
function libDefaultOrder(sort as string) as string
    if sort = "title" then return "asc"
    return "desc"
end function

' The Library tab's sort as its chip: the sort's name, then its order's
' arrow (Android TV's, rising bars up, falling bars down).
function libSortChip(sort as string, order as string) as object
    icon = "arrow-down-wide-narrow"
    if order = "asc" then icon = "arrow-up-narrow-wide"
    return { label: t("browse.library.sorts." + libSortKey(sort)), icon: icon, iconAfter: true, width: 0 }
end function

' The view a library opens on: Recommended, the Library tab listing the
' library's own titles (list "", libLists) by title, nothing filtered.
' watched: "" for every title, "false" unwatched only, "true" watched
' only; genre "" and year 0 for any; resolution and dynamic_range a token
' of fmtResolutions and fmtDynamicRanges, "" for any.
function libDefaultView() as object
    return { tab: "recommended", list: "", sort: "title", order: "asc", watched: "", genre: "", year: 0, resolution: "", dynamic_range: "" }
end function

' The view a row's See all opens a library on: the Library tab in the
' row's order (newest or best first), its own titles (a music library's
' artists), nothing filtered; a sort the library doesn't offer is Title.
' It isn't kept until the person changes it.
function libSeeAllView(sort as string, kind as string) as object
    view = libDefaultView()
    view.tab = "library"
    for each known in libSorts(kind)
        if known.id = sort then view.sort = sort
    end for
    view.order = libDefaultOrder(view.sort)
    return view
end function

' The query of the Library tab's page at offset: kind=album for a music
' library's albums, no kind for its own titles.
function libQuery(view as object, offset as integer, limit as integer) as object
    query = { sort: view.sort, order: view.order, offset: offset, limit: limit }
    if view.list = "albums" then query.kind = "album"
    if view.watched <> "" then query.watched = view.watched
    if view.genre <> "" then query.genre = view.genre
    if view.year > 0 then query.year = view.year
    if view.resolution <> "" then query.resolution = view.resolution
    if view.dynamic_range <> "" then query.dynamic_range = view.dynamic_range
    return query
end function

' What the filters keep, in words: "All titles", "Unwatched, Comedy, 1999,
' 4K, Dolby Vision".
function libFilterLabel(view as object) as string
    parts = []
    if view.watched = "false" or view.watched = "true" then parts.Push(libWatchedLabel(view.watched))
    if view.genre <> "" then parts.Push(view.genre)
    if view.year > 0 then parts.Push(urlValue(view.year))
    if view.resolution <> "" then parts.Push(fmtTokenLabel(fmtResolutions(), view.resolution))
    if view.dynamic_range <> "" then parts.Push(fmtTokenLabel(fmtDynamicRanges(), view.dynamic_range))
    if parts.Count() = 0 then return t("browse.library.allTitles")
    return parts.Join(", ")
end function

function libFiltered(view as object) as boolean
    return view.watched <> "" or view.genre <> "" or view.year > 0 or view.resolution <> "" or view.dynamic_range <> ""
end function

' Whether the Library tab's posters carry their quality badges ("4K",
' "DV"), as on the other apps: only sorted by bitrate or filtered by
' resolution or dynamic range, where they say why a title is where it is.
' Sorted by bitrate, its bitrate and size are under it too.
function libShowsBadges(view as object) as boolean
    return view.sort = "bitrate" or view.resolution <> "" or view.dynamic_range <> ""
end function

' Clear filters: every title again, in the same order.
sub libClearFilters(view as object)
    view.watched = ""
    view.genre = ""
    view.year = 0
    view.resolution = ""
    view.dynamic_range = ""
end sub

' --- The Filter panel ---

' What GET /api/libraries/{id}/filters offers: { genres, years,
' resolutions, dynamicRanges }. The resolutions and dynamic ranges are
' tokens, in the server's order, and only those this version can name; an
' older server sends neither.
function libFilters(data as dynamic) as object
    answer = httpObject(data)
    if answer = invalid then answer = {}
    filters = { genres: [], years: [], resolutions: libKnownTokens(answer.resolutions, fmtResolutions()), dynamicRanges: libKnownTokens(answer.dynamic_ranges, fmtDynamicRanges()) }
    for each genre in httpArray(answer.genres)
        name = httpSentence(genre)
        if name <> "" then filters.genres.Push(name)
    end for
    for each year in httpArray(answer.years)
        if httpNumber(year, 0) > 0 then filters.years.Push(Int(year))
    end for
    return filters
end function

function libKnownTokens(list as dynamic, table as object) as object
    tokens = []
    for each token in httpArray(list)
        if fmtTokenLabel(table, token) <> "" then tokens.Push(token)
    end for
    return tokens
end function

' The Filter panel's rows, in order: [{ title, action }], a filter's with
' what it keeps (value) and opens, as Android TV's rows that open a list.
' Show, Genre and Year; Resolution and Dynamic range when the library's
' titles differ in them (filters: libFilters, invalid until the server
' said) or one is chosen, so it can be changed or cleared, never for
' music; then Clear filters and Save as… once some are set. A row may say
' a filter isn't set in fewer words than its list ("Toutes" beside
' "Résolution", the list's "Toutes les résolutions"): the row names the
' filter before them.
function libFilterRows(view as object, kind as string, filters as dynamic) as object
    rows = [{ title: t("browse.library.show"), value: libWatchedLabel(view.watched), opens: true, action: "watched" }]
    genre = view.genre
    if genre = "" then genre = t("browse.library.rows.anyGenre")
    rows.Push({ title: t("browse.library.genre"), value: genre, opens: true, action: "genre" })
    year = t("browse.library.rows.anyYear")
    if view.year > 0 then year = urlValue(view.year)
    rows.Push({ title: t("browse.library.year"), value: year, opens: true, action: "year" })
    if kind <> "music"
        resolutions = []
        ranges = []
        if filters <> invalid
            resolutions = filters.resolutions
            ranges = filters.dynamicRanges
        end if
        if resolutions.Count() > 0 or view.resolution <> ""
            value = libQualityLabel(fmtResolutions(), view.resolution, t("browse.library.rows.anyResolution"))
            rows.Push({ title: t("browse.library.resolution"), value: value, opens: true, action: "resolution" })
        end if
        if ranges.Count() > 0 or view.dynamic_range <> ""
            value = libQualityLabel(fmtDynamicRanges(), view.dynamic_range, t("browse.library.rows.anyDynamicRange"))
            rows.Push({ title: t("browse.library.dynamicRange"), value: value, opens: true, action: "dynamic_range" })
        end if
    end if
    if libFiltered(view)
        rows.Push({ title: t("browse.library.rows.clear"), action: "clear" })
        rows.Push({ title: t("browse.library.rows.saveAs"), action: "save" })
    end if
    return rows
end function

function libWatchedLabel(watched as string) as string
    if watched = "false" then return t("browse.library.unwatched")
    if watched = "true" then return t("browse.library.watched")
    return t("browse.library.allTitles")
end function

' A resolution's or a dynamic range's words; `none` when none is chosen
' ("All resolutions", as the other apps say: "Any" would read beside "Any
' HDR" as the same thing).
function libQualityLabel(table as object, token as string, none as string) as string
    if token = "" then return none
    return fmtTokenLabel(table, token)
end function

' A resolution's or a dynamic range's choices: { labels, values, current }.
' `none`, then the tokens the library offers in its order, and the one
' chosen when it no longer offers it, so that it shows checked.
function libQualityChoices(table as object, offered as object, chosen as string, none as string) as object
    out = { labels: [none], values: [""], current: 0 }
    tokens = []
    tokens.Append(offered)
    if chosen <> ""
        known = false
        for each token in tokens
            if token = chosen then known = true
        end for
        if not known then tokens.Push(chosen)
    end if
    for each token in tokens
        if token = chosen then out.current = out.values.Count()
        out.labels.Push(fmtTokenLabel(table, token))
        out.values.Push(token)
    end for
    return out
end function

' --- Save as… ---

' Plex's name of each sort, as smart filters write it (docs/COMPATIBILITY.md).
function libPlexSort(sort as string) as string
    names = {
        title: "titleSort", year: "year", added: "addedAt", rating: "rating", user_rating: "userRating",
        release: "originallyAvailableAt", duration: "duration", last_played: "lastViewedAt", bitrate: "mediaBitrate"
    }
    if names.DoesExist(sort) then return names[sort]
    return "titleSort"
end function

' The Library tab's filters and order as a smart filter, in Plex's syntax
' (genre=Comedy&unwatched=1&sort=year:desc, docs/API.md's smart playlists;
' dynamicRange is Pley's own field): what Save as… saves, written as the
' other apps write it (Android's SmartFilter.of).
function libSmartFilter(view as object) as string
    parts = []
    if view.genre <> "" then parts.Push("genre=" + libFormValue(view.genre))
    if view.year > 0 then parts.Push("year=" + urlValue(view.year))
    if view.resolution <> "" then parts.Push("resolution=" + libFormValue(view.resolution))
    if view.dynamic_range <> "" then parts.Push("dynamicRange=" + libFormValue(view.dynamic_range))
    if view.watched = "true" then parts.Push("unwatched=0")
    if view.watched = "false" then parts.Push("unwatched=1")
    field = libPlexSort(view.sort)
    if view.order = "desc" then field = field + ":desc"
    parts.Push("sort=" + libFormValue(field))
    return parts.Join("&")
end function

' A value of a form, spaces as "+" (as URLSearchParams and Java write it).
function libFormValue(text as string) as string
    return urlEncode(text).Replace("%20", "+")
end function

' What libSmartFilter's filter finds, in words, as the other apps describe
' a smart playlist: ["Genre: Comedy", "4K", "Unwatched", "Newest first"].
function libSmartFilterWords(view as object) as object
    words = []
    if view.genre <> "" then words.Push(t("browse.library.smartFilter.genre", { value: view.genre }))
    if view.year > 0 then words.Push(t("browse.library.smartFilter.year", { value: urlValue(view.year) }))
    if view.resolution <> "" then words.Push(fmtTokenLabel(fmtResolutions(), view.resolution))
    if view.dynamic_range <> "" then words.Push(fmtTokenLabel(fmtDynamicRanges(), view.dynamic_range))
    if view.watched = "true" then words.Push(t("browse.library.watched"))
    if view.watched = "false" then words.Push(t("browse.library.unwatched"))
    direction = "asc"
    if view.order = "desc" then direction = "desc"
    words.Push(t("browse.library.smartFilter.sort." + libPlexSort(view.sort) + "." + direction))
    return words
end function

' Where a library's view is kept: the server, the profile and the library.
function libViewKey(server as string, profileId as dynamic, libraryId as dynamic) as string
    return server + "|" + urlValue(profileId) + "|" + urlValue(libraryId)
end function

' The view kept for key, checked against what a library of kind offers
' (its listings, and their sorts); the default for anything else, and on
' Recommended whatever tab was left. Music has no resolutions or dynamic
' ranges to filter by.
function libLoadView(section as object, key as string, kind as string) as object
    view = libDefaultView()
    kept = httpObject(httpJson(section.Read(key)))
    if kept = invalid then return view
    list = httpString(kept.list)
    for each known in libLists(kind)
        if known = list then view.list = list
    end for
    sort = httpString(kept.sort)
    for each known in libSorts(kind, view.list)
        if known.id = sort then view.sort = sort
    end for
    view.order = libDefaultOrder(view.sort)
    order = httpString(kept.order)
    if order = "asc" or order = "desc" then view.order = order
    watched = httpString(kept.watched)
    if watched = "true" or watched = "false" then view.watched = watched
    view.genre = httpSentence(kept.genre)
    year = httpNumber(kept.year, 0)
    if year > 0 then view.year = Int(year)
    if kind <> "music"
        if fmtTokenLabel(fmtResolutions(), kept.resolution) <> "" then view.resolution = kept.resolution
        if fmtTokenLabel(fmtDynamicRanges(), kept.dynamic_range) <> "" then view.dynamic_range = kept.dynamic_range
    end if
    return view
end function

sub libSaveView(section as object, key as string, view as object)
    section.Write(key, FormatJson(view))
    section.Flush()
end sub

' --- A to Z ---

' The Library tab sorted by title jumps to a letter, as on the other apps
' (Android's AlphaIndex). The server has no index of letters: the app reads
' the listing's titles, a page at a time, and keeps only where each
' letter's titles start.

' The letters of the jump: "#", then A to Z.
function libLetters() as object
    return ["#", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z"]
end function

' Whether the Library tab offers the jump: sorted by title (either way),
' with more than 30 titles.
function libShowsJump(view as object, total as integer) as boolean
    return view.sort = "title" and total > 30
end function

' The letter a title goes under: 1 to 26 for A to Z, accents taken off
' ("Élan" under E); 0 ("#") for anything else, digits and other alphabets.
function libLetterOf(title as string) as integer
    first = Left(title.Trim(), 1)
    if first = "" then return 0
    code = Asc(UCase(first))
    if code >= 65 and code <= 90 then return code - 64
    plain = libAccented()[first]
    if plain = invalid then return 0
    return plain
end function

' The Latin letters with an accent that comes off (Unicode's decomposition,
' as the other apps take it off), each to its letter's number; made once
' per thread. Letters of their own (Ø, Ł, Æ) aren't among them.
function libAccented() as object
    globals = GetGlobalAA()
    if globals.libAccented = invalid
        accented = {}
        groups = {
            A: "ÀÁÂÃÄÅàáâãäåĀāĂăĄąǍǎ",
            C: "ÇçĆćĈĉĊċČč",
            D: "Ďď",
            E: "ÈÉÊËèéêëĒēĔĕĖėĘęĚě",
            G: "ĜĝĞğĠġĢģ",
            H: "Ĥĥ",
            I: "ÌÍÎÏìíîïĨĩĪīĬĭĮįİǏǐ",
            J: "Ĵĵ",
            K: "Ķķ",
            L: "ĹĺĻļĽľ",
            N: "ÑñŃńŅņŇň",
            O: "ÒÓÔÕÖòóôõöŌōŎŏŐőǑǒ",
            R: "ŔŕŖŗŘř",
            S: "ŚśŜŝŞşŠš",
            T: "ŢţŤť",
            U: "ÙÚÛÜùúûüŨũŪūŬŭŮůŰűŲųǓǔ",
            W: "Ŵŵ",
            Y: "ÝýÿŶŷŸ",
            Z: "ŹźŻżŽž"
        }
        for each letter in groups
            number = Asc(UCase(letter)) - 64
            characters = groups[letter]
            for i = 1 to Len(characters)
                accented[Mid(characters, i, 1)] = number
            end for
        end for
        globals.libAccented = accented
    end if
    return globals.libAccented
end function

' The letters of a page of a listing (ItemSummary[]: the sort title, else
' the title) as runs, one where the letter changes: [[letter, position in
' the page]].
function libLetterRuns(items as dynamic) as object
    runs = []
    previous = -1
    position = 0
    for each item in httpArray(items)
        title = ""
        if GetInterface(item, "ifAssociativeArray") <> invalid
            title = httpString(item.sort_title)
            if title.Trim() = "" then title = httpString(item.title)
        end if
        letter = libLetterOf(title)
        if letter <> previous then runs.Push([letter, position])
        previous = letter
        position = position + 1
    end for
    return runs
end function

' A listing's A to Z, made a page at a time (libAlphaAdd): { firsts (each
' letter's first title, -1 for none), starts and letters (the runs, in
' order), count (the titles so far) }.
function libAlphaNew() as object
    firsts = []
    for i = 0 to 26
        firsts.Push(-1)
    end for
    return { firsts: firsts, starts: [], letters: [], count: 0 }
end function

' The next page's runs (libLetterRuns) and how many titles it listed.
sub libAlphaAdd(index as object, runs as object, listed as integer)
    for each pair in runs
        letter = pair[0]
        at = index.count + pair[1]
        if index.firsts[letter] < 0 then index.firsts[letter] = at
        last = index.letters.Count() - 1
        if last < 0 or index.letters[last] <> letter
            index.starts.Push(at)
            index.letters.Push(letter)
        end if
    end for
    index.count = index.count + listed
end sub

function libAlphaHas(index as object, letter as integer) as boolean
    return index.firsts[letter] >= 0
end function

' Where letter jumps to: its first title, else the next letter's that has
' one, else the last letter's before it, else the top.
function libAlphaJump(index as object, letter as integer) as integer
    for l = letter to 26
        if index.firsts[l] >= 0 then return index.firsts[l]
    end for
    for l = letter to 0 step -1
        if index.firsts[l] >= 0 then return index.firsts[l]
    end for
    return 0
end function

' The letter of the run position is in.
function libAlphaLetterAt(index as object, position as integer) as integer
    starts = index.starts
    if starts.Count() = 0 then return 0
    lo = 0
    hi = starts.Count() - 1
    if position < starts[0] then return index.letters[0]
    while lo < hi
        middle = Int((lo + hi + 1) / 2)
        if starts[middle] <= position
            lo = middle
        else
            hi = middle - 1
        end if
    end while
    return index.letters[lo]
end function
