' Live TV (docs/API.md, "Live TV"): the categories, the channels and their
' guide as the screens show them, a page at a time (a provider's lineup
' runs to tens of thousands of channels in hundreds of groups), what the
' player says, and where it goes on up and down. Times are unix seconds,
' as the server sends them.

' A provider's words with the letters Roboto lacks made plain: modifier
' and small capital letters ("ᴿᴬᵂ", "ʜᴅ") and superscript digits, which a
' Roku draws as empty boxes. Words of plain ASCII are left as they are.
function liveText(value as dynamic) as string
    text = httpSentence(value)
    if m.liveOdd = invalid
        m.liveOdd = CreateObject("roRegex", "[^\x01-\x7E]", "")
        m.liveLetters = { "ᴬ": "A", "ᴮ": "B", "ᴰ": "D", "ᴱ": "E", "ᴳ": "G", "ᴴ": "H", "ᴵ": "I", "ᴶ": "J", "ᴷ": "K", "ᴸ": "L", "ᴹ": "M", "ᴺ": "N", "ᴼ": "O", "ᴾ": "P", "ᴿ": "R", "ᵀ": "T", "ᵁ": "U", "ⱽ": "V", "ᵂ": "W", "ᵃ": "a", "ᵇ": "b", "ᶜ": "c", "ᵈ": "d", "ᵉ": "e", "ᶠ": "f", "ᵍ": "g", "ʰ": "h", "ⁱ": "i", "ʲ": "j", "ᵏ": "k", "ˡ": "l", "ᵐ": "m", "ⁿ": "n", "ᵒ": "o", "ᵖ": "p", "ʳ": "r", "ˢ": "s", "ᵗ": "t", "ᵘ": "u", "ᵛ": "v", "ʷ": "w", "ˣ": "x", "ʸ": "y", "ᶻ": "z", "ᴀ": "A", "ʙ": "B", "ᴄ": "C", "ᴅ": "D", "ᴇ": "E", "ꜰ": "F", "ɢ": "G", "ʜ": "H", "ɪ": "I", "ᴊ": "J", "ᴋ": "K", "ʟ": "L", "ᴍ": "M", "ɴ": "N", "ᴏ": "O", "ᴘ": "P", "ʀ": "R", "ꜱ": "S", "ᴛ": "T", "ᴜ": "U", "ᴠ": "V", "ᴡ": "W", "ʏ": "Y", "ᴢ": "Z", "⁰": "0", "⁴": "4", "⁵": "5", "⁶": "6", "⁷": "7", "⁸": "8", "⁹": "9" }
    end if
    if not m.liveOdd.IsMatch(text) then return text
    for each letter in m.liveLetters
        if Instr(1, text, letter) > 0 then text = text.Replace(letter, m.liveLetters[letter])
    end for
    return text
end function

' Logos are asked at about the size they're drawn.
function liveLogoWidth() as integer
    return 240
end function

' Channels asked for at once (GET /api/live/browse): the guide's rows, a
' page of cards, the player's list.
function livePageSize() as integer
    return 50
end function

' The guide is fetched this many seconds at a time as it is scrolled to,
' this far ahead at most (the web app's chunks and span).
function liveGuideChunk() as integer
    return 6 * 3600
end function

function liveGuideSpan() as integer
    return 48 * 3600
end function

' Where the guide starts: the half hour before the one now is in, so the
' program on now shows whole.
function liveGuideStart(now as integer) as integer
    return Int(now / 1800) * 1800 - 1800
end function

' --- Categories ---

' A category: "all", "favorites", "recent" or "group:<name>", as the web
' app writes them, or "search:<query>", every channel whose name, number
' or program on now has the query in it. The query GET /api/live/browse
' takes for it.
function liveBrowseQuery(category as string, offset as integer, limit as integer) as object
    query = { category: "all", offset: offset, limit: limit }
    if Left(category, 7) = "search:" then query.q = Mid(category, 8)
    if category = "favorites" or category = "recent" then query.category = category
    if Left(category, 6) = "group:"
        query.category = "group"
        query.group = Mid(category, 7)
    end if
    return query
end function

' A name's region and the rest, when it begins with one the way providers
' write them ("UK| Sport", "[UK] Sport", "UK: Sport"), as the server
' splits group names: [region, rest], or invalid.
function liveSplitRegion(name as string) as dynamic
    n = name.Trim()
    while Left(n, 1) = "|"
        n = Mid(n, 2).Trim()
    end while
    cache = liveCache()
    found = invalid
    for each re in [cache.bracket, cache.bar, cache.colon]
        if found = invalid
            match = re.Match(n)
            if match.Count() = 3 then found = match
        end if
    end for
    if found = invalid then return invalid
    rest = cache.lead.Replace(found[2], "").Trim()
    region = found[1].Trim()
    if region = "" or rest = "" then return invalid
    return [region, rest]
end function

function liveCache() as object
    globals = GetGlobalAA()
    if globals.liveCache = invalid
        globals.liveCache = {
            bracket: CreateObject("roRegex", "^\[([^\]]{1,16})\]\s*(.+)$", ""),
            bar: CreateObject("roRegex", "^([^|]{1,16})\|\s*(.+)$", ""),
            colon: CreateObject("roRegex", "^([A-Z]{1,4}):\s*(.+)$", ""),
            lead: CreateObject("roRegex", "^[|:\-\s]+", "")
        }
    end if
    return globals.liveCache
end function

' A channel's name as a list of category shows it: in a group, without
' the region its group already says ("Sky Sports 1" in UK · Sport, not
' "UK| Sky Sports 1").
function liveShortName(name as string, group as string, category as string) as string
    if Left(category, 6) <> "group:" then return name
    ofName = liveSplitRegion(name)
    ofGroup = liveSplitRegion(group)
    if ofName = invalid or ofGroup = invalid then return name
    if LCase(ofName[0]) <> LCase(ofGroup[0]) then return name
    return ofName[1]
end function

' A count as the language shown writes it: "57,176", "57 176", "57.176".
function liveThousands(n as dynamic) as string
    return i18nNumber(Int(httpNumber(n, 0)))
end function

' The groups of GET /api/live/groups: [{ name, region, label, count }].
function liveGroups(answer as dynamic) as object
    out = []
    data = httpObject(answer)
    if data = invalid then return out
    for each raw in httpArray(data.groups)
        g = httpObject(raw)
        if g <> invalid
            name = liveText(g.name)
            label = liveText(g.label)
            if label = "" then label = name
            if name <> "" then out.Push({ name: name, region: httpSentence(g.region), label: label, count: Int(httpNumber(g.count, 0)) })
        end if
    end for
    return out
end function

' What a category is called: "Favorites", "UK · Sport".
function liveCategoryName(category as string, groups as object) as string
    if Left(category, 7) = "search:" then return t("livetv.categories.resultsFor", { search: Mid(category, 8) })
    if category = "favorites" then return t("livetv.categories.favourites")
    if category = "recent" then return t("livetv.categories.recent")
    if Left(category, 6) <> "group:" then return t("livetv.categories.all")
    name = Mid(category, 7)
    for each g in groups
        if g.name = name
            if g.region <> "" then return g.region + " · " + g.label
            return g.label
        end if
    end for
    return name
end function

' Whether a category still has channels: a group gone, or nothing marked
' any more, shows every channel.
function liveCategoryValid(category as string, summary as object, groups as object) as string
    if Left(category, 7) = "search:" and Len(category) > 7 then return category
    if category = "favorites" and summary.favorites > 0 then return category
    if category = "recent" and summary.recent > 0 then return category
    if Left(category, 6) = "group:"
        name = Mid(category, 7)
        for each g in groups
            if g.name = name then return category
        end for
    end if
    return "all"
end function

' The groups as the rail sorts them: the regions with more than one
' group ("UK" of "UK| Sport", "UK| News"…), by name, and the other groups
' in the provider's order; with fewer than two regions, every group in
' its order. { regions: [{ region, groups, count }], others }.
function liveGroupSections(groups as object) as object
    byRegion = {}
    order = []
    for each g in groups
        if g.region <> ""
            key = "r" + g.region
            if not byRegion.DoesExist(key)
                byRegion[key] = []
                order.Push(g.region)
            end if
            byRegion[key].Push(g)
        end if
    end for
    regions = []
    for each region in order
        members = byRegion["r" + region]
        if members.Count() > 1
            total = 0
            for each member in members
                total = total + member.count
            end for
            ' In alphabetical order as they come.
            entry = { region: region, groups: members, count: total }
            at = regions.Count()
            while at > 0 and LCase(regions[at - 1].region) > LCase(region)
                at = at - 1
            end while
            sorted = []
            for i = 0 to regions.Count() - 1
                if i = at then sorted.Push(entry)
                sorted.Push(regions[i])
            end for
            if at = regions.Count() then sorted.Push(entry)
            regions = sorted
        end if
    end for
    if regions.Count() < 2 then return { regions: [], others: groups }
    gathered = {}
    for each r in regions
        gathered["r" + r.region] = true
    end for
    others = []
    for each g in groups
        if g.region = "" or not gathered.DoesExist("r" + g.region) then others.Push(g)
    end for
    return { regions: regions, others: others }
end function

' A group as a link to it reads: "UK · Sport", or its name.
function liveGroupLabel(g as object) as string
    if g.region <> "" then return g.region + " · " + g.label
    return g.name
end function

' The groups whose names have query in them, 12 at most, whatever their
' case: "türkiye" finds "TÜRKİYE" (liveFold).
function liveGroupsMatching(groups as object, query as string) as object
    out = []
    wanted = liveFold(query.Trim())
    if wanted = "" then return out
    for each g in groups
        if out.Count() < 12 and Instr(1, liveFold(g.name), wanted) > 0 then out.Push(g)
    end for
    return out
end function

' text in lower case for a search to find it, with Turkish's İ, I, i and ı
' all as i: LCase makes İ an i with a dot above, which a typed i doesn't
' find, and someone typing on a keyboard without ı types i.
function liveFold(text as string) as string
    return LCase(text.Replace("İ", "i")).Replace("ı", "i")
end function

' Where rewind (by -1) and fast forward (by 1) take the rail's focus from
' at: a screen of rows (rows) on or back, past a heading the way it goes,
' no further than the ends. kinds: the rail's entries' kinds.
function liveRailPage(kinds as object, at as integer, rows as integer, by as integer) as integer
    last = kinds.Count() - 1
    if last < 0 then return 0
    target = at + by * rows
    if target > last then target = last
    if target < 0 then target = 0
    while target >= 0 and target <= last and kinds[target] = "heading"
        target = target + by
    end while
    if target > last then target = last
    if target < 0 then target = 0
    return target
end function

' The Search entry pinned above the categories: "Search", or the words
' searched for.
function liveSearchLabel(query as string) as string
    if query = "" then return t("livetv.search.rail")
    return t("livetv.search.railWith", { search: query })
end function

' The category a search goes back to, on Back or Clear: the one shown as
' the first of the searches in a row began. category: the one shown as
' another search begins; before: the one kept until then.
function liveBeforeSearch(category as string, before as string) as string
    if Left(category, 7) = "search:" then return before
    if category = "" then return "all"
    return category
end function

' The categories down the side, under the Search entry pinned above them:
' the groups whose names match the words searched for, as links,
' Favorites, Recently watched, All channels, then "Regions" in
' alphabetical order, the one open with its groups under it, and "More
' groups", the rest in the provider's order (one plain list, "Groups",
' with fewer than two regions). [{ kind ("category", "region" or
' "heading"), key (the category, or the region), label, count (-1 for
' none), inner (set in under the entry above) }].
function liveRail(summary as object, groups as object, open as string, query as string) as object
    rail = []
    for each g in liveGroupsMatching(groups, query)
        rail.Push({ kind: "category", key: "group:" + g.name, label: liveGroupLabel(g), count: g.count, inner: true })
    end for
    rail.Push({ kind: "category", key: "favorites", label: t("livetv.categories.favourites"), count: summary.favorites, inner: false })
    rail.Push({ kind: "category", key: "recent", label: t("livetv.categories.recent"), count: summary.recent, inner: false })
    rail.Push({ kind: "category", key: "all", label: t("livetv.categories.all"), count: summary.total, inner: false })
    sections = liveGroupSections(groups)
    if sections.regions.Count() > 0
        rail.Push({ kind: "heading", key: "", label: t("livetv.categories.regions"), count: -1, inner: false })
        for each r in sections.regions
            rail.Push({ kind: "region", key: r.region, label: t("livetv.categories.region", { region: r.region, count: r.groups.Count() }), count: r.count, inner: false })
            if r.region = open
                for each g in r.groups
                    rail.Push({ kind: "category", key: "group:" + g.name, label: g.label, count: g.count, inner: true })
                end for
            end if
        end for
    end if
    others = sections.others
    if others.Count() > 1 or (others.Count() = 1 and sections.regions.Count() > 0)
        heading = t("livetv.categories.groups")
        if sections.regions.Count() > 0 then heading = t("livetv.categories.moreGroups")
        rail.Push({ kind: "heading", key: "", label: heading, count: -1, inner: false })
        for each g in others
            label = g.name
            if label = "" then label = t("livetv.categories.noGroup")
            rail.Push({ kind: "category", key: "group:" + g.name, label: label, count: g.count, inner: false })
        end for
    end if
    return rail
end function

' The rail's entries as LiveRailItem draws them ([{ title, countText,
' mark, inner, heading, current }]): a region's mark says whether it is
' open, and the category shown stands out.
function liveRailItems(entries as object, open as string, shown as string) as object
    items = []
    for each entry in entries
        mark = ""
        if entry.kind = "region"
            mark = "+"
            if entry.key = open then mark = "−"
        end if
        countText = ""
        if entry.count >= 0 then countText = liveThousands(entry.count)
        items.Push({ title: entry.label, countText: countText, mark: mark, inner: entry.inner, heading: entry.kind = "heading", current: entry.kind = "category" and entry.key = shown })
    end for
    return items
end function

' The rail's headings ("Regions", "More groups"), by index: its list
' (QuickList's passOver) moves its focus past them in one jump. A Roku
' shows no focus on a row reached by a second jump made as the first
' lands on a heading.
function liveRailHeadings(entries as object) as object
    headings = []
    for i = 0 to entries.Count() - 1
        if entries[i].kind = "heading" then headings.Push(i)
    end for
    return headings
end function

' Where the rail's focus goes as it lands on at, coming from was: past a
' heading ("Regions", "More groups"), the way it was going (on, at the
' top); at itself on anything else.
function liveRailPast(entries as object, at as integer, was as integer) as integer
    if at < 0 or at >= entries.Count() or entries[at].kind <> "heading" then return at
    target = at + 1
    if was > at then target = at - 1
    if target < 0 then target = at + 1
    if target >= entries.Count() then return at
    return target
end function

' The region a group category is gathered under in the rail (open there),
' or "".
function liveRegionOf(category as string, groups as object) as string
    if Left(category, 6) <> "group:" then return ""
    name = Mid(category, 7)
    for each r in liveGroupSections(groups).regions
        for each g in r.groups
            if g.name = name then return r.region
        end for
    end for
    return ""
end function

' { total, favorites, recent } of GET /api/live/groups.
function liveSummary(answer as dynamic) as object
    data = httpObject(answer)
    if data = invalid then data = {}
    return { total: Int(httpNumber(data.total, 0)), favorites: Int(httpNumber(data.favorites, 0)), recent: Int(httpNumber(data.recent, 0)) }
end function

' --- Channels ---

' The words a program may take: its badges, and its title when it has
' none. A list of programs looks them up once, before it.
function liveProgramWords() as object
    return { untitled: t("livetv.program.untitled"), live: t("livetv.program.live"), fresh: t("livetv.program.new") }
end function

' A program as the screens keep it: { start, ends, title, line,
' description, badges, live, isNew }, or invalid for none (or one that
' ends before it starts). words: liveProgramWords', invalid to look them
' up.
function liveProgram(raw as dynamic, words = invalid as dynamic) as dynamic
    p = httpObject(raw)
    if p = invalid then return invalid
    start = Int(httpNumber(p.start, 0))
    ends = Int(httpNumber(p["stop"], 0))
    if ends <= start then return invalid
    if words = invalid then words = liveProgramWords()
    title = liveText(p.title)
    if title = "" then title = words.untitled
    line = []
    episode = fmtEpisode(p.season, p.episode)
    if episode <> "" then line.Push(episode)
    subtitle = liveText(p.subtitle)
    if subtitle <> "" and subtitle <> title then line.Push(subtitle)
    badges = []
    if httpTrue(p.is_live) then badges.Push(words.live)
    if httpTrue(p.is_new) then badges.Push(words.fresh)
    rating = httpSentence(p.rating)
    if rating <> "" then badges.Push(rating)
    return {
        start: start,
        ends: ends,
        title: title,
        line: line.Join(" · "),
        description: httpClean(p.description, 600, false),
        badges: badges.Join(" · "),
        live: httpTrue(p.is_live),
        isNew: httpTrue(p.is_new)
    }
end function

' A channel as the screens keep it: { id, name, number, group, logo,
' favorite, hasGuide, now, after }, its logo's address on server at
' width (now and after left out for none); invalid without an id. In a
' group's category, its name leaves out the region the group says.
' words: liveProgramWords', for a list.
function liveChannel(raw as dynamic, server as string, width = 240 as integer, category = "all" as string, words = invalid as dynamic) as dynamic
    c = httpObject(raw)
    if c = invalid then return invalid
    id = Int(httpNumber(c.id, 0))
    if id <= 0 then return invalid
    name = liveText(c.name)
    if name = "" then name = t("livetv.unnamedChannel", { id: id })
    group = liveText(c.group)
    channel = {
        id: id,
        name: liveShortName(name, group, category),
        number: httpSentence(c.number),
        group: group,
        logo: urlImage(server, c.logo, width),
        favorite: httpTrue(c.favorite),
        hasGuide: httpTrue(c.has_guide)
    }
    ' Left out when there are none: a node's field doesn't keep invalid,
    ' and channels go from the API task to the screens in one.
    on = liveProgram(c.now, words)
    if on <> invalid then channel.now = on
    coming = liveProgram(c["next"], words)
    if coming <> invalid then channel.after = coming
    return channel
end function

' The channels of a list, in its order.
function liveChannels(list as dynamic, server as string, category = "all" as string) as object
    out = []
    words = liveProgramWords()
    for each raw in httpArray(list)
        channel = liveChannel(raw, server, liveLogoWidth(), category, words)
        if channel <> invalid then out.Push(channel)
    end for
    return out
end function

' A page of GET /api/live/browse: { total, offset, channels }.
function livePage(answer as dynamic, server as string, category as string) as object
    data = httpObject(answer)
    if data = invalid then data = {}
    return { total: Int(httpNumber(data.total, 0)), offset: Int(httpNumber(data.offset, 0)), channels: liveChannels(data.channels, server, category) }
end function

' "101  Pley News HD", or the name alone without a number.
function liveTitle(channel as object) as string
    if channel.number = "" then return channel.name
    return channel.number + "  " + channel.name
end function

' What's on a channel at now: its now, or the one after once that has
' begun; invalid when the guide has nothing on now.
function liveOnNow(channel as object, now as integer) as dynamic
    for each p in [channel.now, channel.after]
        if p <> invalid and p.start <= now and p.ends > now then return p
    end for
    return invalid
end function

' Whether a program listed as on now has ended on one of channels,
' from index from to upto - 1 (those in view): what they show is then
' asked for again, as on Android.
function liveNowEnded(channels as object, from as integer, upto as integer, now as integer) as boolean
    if from < 0 then from = 0
    if upto > channels.Count() then upto = channels.Count()
    for i = from to upto - 1
        p = channels[i].now
        if p <> invalid and p.ends <= now then return true
    end for
    return false
end function

' What's on is asked for again at most once a minute (askedAt and nowMs
' in ms; askedAt -1 for never), the guide having nothing new at times.
function liveMayRefresh(askedAt as integer, nowMs as integer) as boolean
    return askedAt < 0 or nowMs - askedAt >= 60000
end function

' What comes on next: the first of now and after that hasn't begun.
function liveComingUp(channel as object, now as integer) as dynamic
    for each p in [channel.now, channel.after]
        if p <> invalid and p.start > now then return p
    end for
    return invalid
end function

' How far into p now is, from 0 to 1.
function liveProgress(p as dynamic, now as integer) as float
    if p = invalid then return 0
    length = p.ends - p.start
    if length <= 0 then return 0
    done = (now - p.start) / length
    if done < 0 then return 0
    if done > 1 then return 1
    return done
end function

' "12 min left", "1 h 5 min left", "2 h left".
function liveTimeLeft(p as object, now as integer) as string
    minutes = Int((p.ends - now + 30) / 60)
    if minutes < 1 then minutes = 1
    if minutes < 60 then return t("livetv.time.minutesLeft", { count: minutes })
    hours = Int(minutes / 60)
    minutes = minutes mod 60
    if minutes = 0 then return t("livetv.time.hoursLeft", { count: hours })
    return t("livetv.time.hoursMinutesLeft", { hours: hours, minutes: minutes })
end function

' "8:05 PM" on a 12-hour clock, "20:05" on a 24-hour one: twelve is
' fmtTwelveHour's, Settings' Time format, else the Roku's clock.
function liveClockText(hours as integer, minutes as integer, twelve as boolean) as string
    return fmtClockText(hours, minutes, twelve)
end function

' A time in the Roku's own time zone.
function liveClock(seconds as integer, twelve as boolean) as string
    at = CreateObject("roDateTime")
    at.FromSeconds(seconds)
    at.ToLocalTime()
    return liveClockText(at.GetHours(), at.GetMinutes(), twelve)
end function

' "8:00 PM – 9:30 PM".
function liveSpan(p as object, twelve as boolean) as string
    return liveClock(p.start, twelve) + " – " + liveClock(p.ends, twelve)
end function

' Where a channel is in channels, or -1.
function liveIndexOf(channels as object, id as dynamic) as integer
    for i = 0 to channels.Count() - 1
        if channels[i].id = id then return i
    end for
    return -1
end function

' Channel up and down (by 1 or -1) from the channel with id, in the page of
' its category the player holds ({ total, offset, channels }): the
' channel next to it, or at the page's ends the page to fetch and which of
' its channels to take ({ offset, last }), round the ends of the list.
' { channel } or { offset, last }; invalid without channels. A channel
' not in the page steps from its first.
function liveZap(page as object, id as dynamic, by as integer) as dynamic
    count = page.channels.Count()
    if count = 0 then return invalid
    at = liveIndexOf(page.channels, id)
    if at < 0 then return { channel: page.channels[0] }
    j = at + by
    if j >= 0 and j < count then return { channel: page.channels[j] }
    if page.total <= count then return { channel: page.channels[(j + count) mod count] }
    size = livePageSize()
    pages = Int((page.total + size - 1) / size)
    pageNo = Int(page.offset / size)
    if by < 0 then return { offset: ((pageNo - 1 + pages) mod pages) * size, last: true }
    return { offset: ((pageNo + 1) mod pages) * size, last: false }
end function

' The count of channels picked, after a tuning: the list, Watch again or
' the remote's pick counts, so a step waiting for a page can tell a
' channel was chosen meanwhile, the same one again too. A tuning that up
' and down led to (stepped), or one tuned again after a failure (again),
' isn't a pick: a stream's hiccup doesn't drop a step on its way.
function liveTunePicks(picks as integer, again as boolean, stepped as boolean) as integer
    if stepped or again then return picks
    return picks + 1
end function

' Whether channel up or down that waited for a page goes on: from the
' channel with fromId, picks counted when it was asked. It does while that
' channel is still the one shown or led to (shownId, invalid for none),
' no channel was picked since, and watching goes on (active, without
' trouble), so it can't undo a channel chosen meanwhile.
function liveStepGoesOn(fromId as dynamic, stepPicks as dynamic, picks as integer, shownId as dynamic, troubled as boolean, active as boolean) as boolean
    if not active or troubled or stepPicks <> picks then return false
    return shownId <> invalid and shownId = fromId
end function

' "Channels 51–100 of 2,345", or "" for a list on one page.
function liveRange(offset as integer, shown as integer, total as integer) as string
    if total <= shown or shown = 0 then return ""
    return t("livetv.channelRange", { from: offset + 1, to: offset + shown, total: total })
end function

' A channel's card (components/items/LiveCard): its logo and number, the
' name, what's on with how far along, and what's next.
function liveCard(channel as object, now as integer, twelve as boolean) as object
    on = liveOnNow(channel, now)
    coming = liveComingUp(channel, now)
    progress = 0.0
    if on <> invalid
        line = on.title
        progress = liveProgress(on, now)
    else if channel.hasGuide
        line = t("livetv.nothingNow")
    else
        line = t("livetv.noGuide")
    end if
    nextLine = ""
    if coming <> invalid then nextLine = liveClock(coming.start, twelve) + " · " + coming.title
    ' liveId, not channelId: Roku OS 16's ContentNode has a channelId field
    ' of its own, a string, which refused the number and kept "".
    return {
        liveId: channel.id,
        title: channel.name,
        number: channel.number,
        image: channel.logo,
        favorite: channel.favorite,
        line: line,
        progress: progress,
        nextLine: nextLine
    }
end function

' A channel in the player's channel list (components/items/LiveChannelRow):
' what's on with how far along, else what comes on next.
function liveListItem(channel as object, now as integer, twelve as boolean) as object
    on = liveOnNow(channel, now)
    line = ""
    progress = 0.0
    if on <> invalid
        line = on.title
        progress = liveProgress(on, now)
    else
        coming = liveComingUp(channel, now)
        if coming <> invalid then line = liveClock(coming.start, twelve) + " · " + coming.title
    end if
    return { liveId: channel.id, number: channel.number, title: channel.name, image: channel.logo, line: line, progress: progress, favorite: channel.favorite, current: false }
end function

' --- The guide ---

' Programs of GET /api/live/guide added to kept ({ "<channel id>": {
' "<start>": program } }), each once.
sub liveGuideKeep(kept as object, programs as dynamic)
    byChannel = httpObject(programs)
    if byChannel = invalid then return
    words = liveProgramWords()
    for each id in byChannel
        list = httpArray(byChannel[id])
        key = "c" + id
        if not kept.DoesExist(key) then kept[key] = {}
        known = kept[key]
        for each raw in list
            p = liveProgram(raw, words)
            if p <> invalid then known["s" + p.start.ToStr()] = p
        end for
    end for
end sub

' A channel's programs kept, by start, none overlapping the one before
' (the TimeGrid draws nothing of programs that overlap).
function liveGuidePrograms(kept as object, channelId as integer) as object
    known = kept["c" + channelId.ToStr()]
    if known = invalid then return []
    list = []
    for each key in known
        list.Push(known[key])
    end for
    list.SortBy("start")
    out = []
    lastStop = 0
    for each p in list
        if p.start >= lastStop
            out.Push(p)
            lastStop = p.ends
        else if p.ends > lastStop
            ' Overlapping the one before: from where that one stops.
            cut = {}
            cut.Append(p)
            cut.start = lastStop
            out.Push(cut)
            lastStop = p.ends
        end if
    end for
    return out
end function

' The TimeGrid's channels for channels: [{ fields, programs }], fields
' the channel's ContentNode's (its number and name apart for its cell,
' items/GuideChannel, and together as its title, its logo, whether it is a
' favorite, its id, and whether its row has the focus, which the screen
' sets) and programs its children's
' (TITLE, PLAYSTART, PLAYDURATION; the details as the screen above the
' grid shows them). Between from and upto (what is fetched), time the
' guide says nothing of is a program too (id "gap"), else the TimeGrid
' would say it is still loading: "No guide information", or across a
' channel without a guide, its name.
function liveGuideRows(channels as object, kept as object, from as integer, upto as integer) as object
    out = []
    noInformation = t("livetv.guide.noInformation")
    for each channel in channels
        gapTitle = noInformation
        if not channel.hasGuide then gapTitle = channel.name
        programs = []
        at = from
        for each p in liveGuidePrograms(kept, channel.id)
            if p.start - at >= 60 then programs.Push(liveGuideGap(at, p.start, gapTitle))
            programs.Push({
                title: p.title,
                playStart: p.start,
                playDuration: p.ends - p.start,
                description: p.description,
                shortDescriptionLine1: p.line,
                shortDescriptionLine2: p.badges
            })
            if p.ends > at then at = p.ends
        end for
        if upto - at >= 60 then programs.Push(liveGuideGap(at, upto, gapTitle))
        fields = { id: channel.id.ToStr(), title: liveTitle(channel), number: channel.number, name: channel.name, hdSmallIconUrl: channel.logo, favorite: httpTrue(channel.favorite), rowFocused: false }
        out.Push({ fields: fields, programs: programs })
    end for
    return out
end function

function liveGuideGap(from as integer, upto as integer, title as string) as object
    return { id: "gap", title: title, playStart: from, playDuration: upto - from, description: "", shortDescriptionLine1: "", shortDescriptionLine2: "" }
end function

' The part of the guide to fetch for the time shown (left edge and the
' width shown, in seconds), with loadedTo fetched so far from start:
' { from, to }, or invalid when what is fetched covers it, with an hour to
' spare, or the guide's span is reached.
function liveGuideMissing(start as integer, loadedTo as integer, leftEdge as integer, shown as integer) as dynamic
    last = start + liveGuideSpan()
    if loadedTo >= last then return invalid
    if leftEdge + shown + 3600 <= loadedTo then return invalid
    upto = loadedTo + liveGuideChunk()
    if upto > last then upto = last
    return { from: loadedTo, to: upto }
end function

' Whether the guide is away from now, so that Back brings it back first:
' now isn't in the time shown (left, and shown seconds on), or the
' program in focus (from, upto; upto 0 for none) isn't on at now. Time
' without a guide is a program too (liveGuideRows), on now where it
' spans now.
function liveGuideAway(left as integer, shown as integer, from as integer, upto as integer, now as integer) as boolean
    if now < left or now >= left + shown then return true
    return upto > 0 and (from > now or upto <= now)
end function

' Whether a page of channels or a part of the guide that failed (at
' failedAt, ms; -1 for none) may be asked for again as the list moves:
' once 10 s have passed, as on Android and Samsung. Try again asks at once.
function liveMayAskAgain(failedAt as integer, nowMs as integer) as boolean
    return failedAt < 0 or nowMs - failedAt >= 10000
end function

' "1,2,3": the ids of channels, for GET /api/live/guide?ids=.
function liveIds(channels as object) as string
    ids = []
    for each channel in channels
        ids.Push(channel.id.ToStr())
    end for
    return ids.Join(",")
end function

' --- The player ---

' A watching that didn't start, as the player says it: { kind, title,
' message, retry, connections, lines }. kind "busy" (every connection of
' the source in use, 409: the server's message, and what holds each
' connection as liveBusyConnections reads them, lines the notice's), "missing"
' (404), "closed" (403), "stopped" (410: its connection taken over, or
' stopped by an administrator, liveStopped), "unavailable" (503) or "other".
function liveTrouble(answer as object, channelName as string) as object
    status = answer.status
    message = httpSentence(answer.message)
    if status = 409
        connections = liveBusyConnections(answer.data)
        return { kind: "busy", title: t("livetv.trouble.busy"), message: message, retry: true, connections: connections, lines: liveBusyLines(message, connections) }
    end if
    if status = 410
        ' The server's own words, not a status's.
        body = httpObject(answer.data)
        words = ""
        if body <> invalid then words = httpString(body.message)
        return liveStopped(words)
    end if
    if status = 404
        problem = { kind: "missing", title: t("livetv.trouble.gone"), message: t("livetv.trouble.goneHint"), retry: false, connections: [] }
    else if status = 403
        problem = { kind: "closed", title: t("livetv.trouble.notOpen"), message: t("livetv.trouble.notOpenHint"), retry: false, connections: [] }
    else if status = 503
        problem = { kind: "unavailable", title: t("livetv.trouble.notPlaying", { channel: channelName }), message: message, retry: true, connections: [] }
    else
        problem = { kind: "other", title: t("livetv.trouble.didntStart", { channel: channelName }), message: message, retry: true, connections: [] }
    end if
    problem.lines = problem.message
    return problem
end function

' Watching ended on the server: its connection taken over (the event
' live_taken_over, or the playlist's 410), or stopped there. The server's
' own words, as every app says them, else "This channel isn't being watched
' any more."; Watch again tunes the channel as any watch does.
function liveStopped(message as dynamic) as object
    words = httpSentence(message)
    if words = "" then words = t("livetv.trouble.notWatched")
    return { kind: "stopped", title: t("livetv.trouble.stopped"), message: words, lines: words, retry: true, connections: [] }
end function

' Watching stopped from another device or by the server's administrator
' (the server's session_stopped for the player's session): who stopped
' it, and their message on a line of its own, as on Android. An event
' that doesn't say who is taken for the administrator, as
' playerStoppedMessage takes it.
function liveStoppedBy(event as dynamic) as object
    data = httpObject(event)
    words = t("livetv.trouble.stoppedByAdmin")
    if data <> invalid
        if GetInterface(data.by_admin, "ifBoolean") <> invalid and not data.by_admin then words = t("livetv.trouble.stoppedElsewhere")
        message = httpSentence(data.message)
        if message <> "" then words = words + Chr(10) + message
    end if
    return { kind: "stopped", title: t("livetv.trouble.stopped"), message: words, lines: words, retry: true, connections: [] }
end function

' Whether tuning the channel again may help after problem (liveTrouble's):
' the server let it go, it wasn't ready, or its stream broke ("other",
' "unavailable"); not after a refusal (every connection in use, stopped,
' gone, not open to the account).
function liveRetried(problem as object) as boolean
    return problem.kind = "other" or problem.kind = "unavailable"
end function

' How long the player waits before tuning a channel again after a
' failure, tried tries times since it was tuned or Try again was chosen:
' 1 s, then 3 s, as on Android and Samsung; -1 after the second, when the
' player says why.
function liveRetryDelay(tries as integer) as integer
    if tries = 0 then return 1000
    if tries = 1 then return 3000
    return -1
end function

' The connections of a 409 ({ connections: [{ channel_id, channel_name,
' watchers, people, yours, recording, can_take_over }] }): [{ channelId,
' channelName, holders, canTakeOver }]. A recording's is never taken over.
function liveBusyConnections(data as dynamic) as object
    out = []
    body = httpObject(data)
    if body = invalid then return out
    for each raw in httpArray(body.connections)
        c = httpObject(raw)
        if c <> invalid
            id = Int(httpNumber(c.channel_id, 0))
            if id > 0 then out.Push({ channelId: id, channelName: liveText(c.channel_name), holders: liveHolders(c), canTakeOver: httpTrue(c.can_take_over) and not httpTrue(c.recording) })
        end if
    end for
    return out
end function

' Who holds a connection: a recording ("Recording", then who watches its
' channel, when anyone does), else who watches (liveWatching).
function liveHolders(c as object) as string
    if not httpTrue(c.recording) then return liveWatching(c)
    word = t("livetv.trouble.recording")
    if httpNumber(c.people, 0) < 1 then return word
    return word + " · " + liveWatching(c)
end function

' Who watches a connection's channel: "You, on another device", their names
' (to administrators), or "Someone else" / "3 people".
function liveWatching(c as object) as string
    if httpTrue(c.yours) then return t("livetv.trouble.you")
    names = []
    for each name in httpArray(c.watchers)
        text = httpSentence(name)
        if text <> "" then names.Push(text)
    end for
    if names.Count() > 0 then return names.Join(", ")
    people = Int(httpNumber(c.people, 0))
    if people <= 1 then return t("livetv.trouble.someoneElse")
    return t("livetv.trouble.people", { count: people })
end function

' The busy notice's text: the server's message, then what each connection
' watches and who, and when none may be taken over, what can be done
' instead (Android's words).
function liveBusyLines(message as string, connections as object) as string
    lines = []
    if message <> "" then lines.Push(message)
    if connections.Count() > 0
        if lines.Count() > 0 then lines.Push("")
        lines.Push(t("livetv.trouble.connectionsWatching", { count: connections.Count() }))
        takeable = false
        for each c in connections
            lines.Push("•  " + c.channelName + "  —  " + c.holders)
            if c.canTakeOver then takeable = true
        end for
        if not takeable
            lines.Push("")
            lines.Push(t("livetv.trouble.joinHint"))
        end if
    end if
    return lines.Join(Chr(10))
end function

' The buttons of a trouble's notice, and what each does ([{ label, action,
' channelId }]): "Watch here instead" for each connection that may be taken
' over (naming its channel when there are several), Try again (Watch again
' when watching ended on the server), Other channels, Back.
function liveTroubleButtons(problem as object) as object
    out = []
    takeable = []
    for each c in problem.connections
        if c.canTakeOver then takeable.Push(c)
    end for
    for each c in takeable
        if takeable.Count() > 1
            label = t("livetv.player.watchHereFor", { channel: c.channelName })
        else
            label = t("livetv.player.watchHere")
        end if
        out.Push({ label: label, action: "takeOver", channelId: c.channelId })
    end for
    if problem.retry
        if problem.kind = "stopped"
            label = t("livetv.player.watchAgain")
        else
            label = t("common.actions.tryAgain")
        end if
        out.Push({ label: label, action: "retry", channelId: 0 })
    end if
    out.Push({ label: t("livetv.player.otherChannels"), action: "list", channelId: 0 })
    out.Push({ label: t("common.actions.back"), action: "back", channelId: 0 })
    return out
end function

' The registry key of the Live TV screen's tab and category, and the
' channel last watched, for a server and profile.
function liveViewKey(server as string, profileId as dynamic) as string
    return server + "|" + urlValue(profileId)
end function

' { tab: "guide" | "channels", category, channel } kept for key, or the
' defaults (channel 0: none watched yet).
function liveLoadView(section as object, key as string) as object
    view = { tab: "guide", category: "all", channel: 0 }
    saved = httpObject(httpJson(section.Read(key)))
    if saved = invalid then return view
    if httpString(saved.tab) = "channels" then view.tab = "channels"
    category = httpString(saved.category)
    if category = "favorites" or category = "recent" or (Left(category, 6) = "group:" and Len(category) > 6) then view.category = category
    channel = Int(httpNumber(saved.channel, 0))
    if channel > 0 then view.channel = channel
    return view
end function

' The tab and the category; the channel last watched stays as kept.
sub liveSaveView(section as object, key as string, view as object)
    liveWriteView(section, key, view.tab, view.category, liveLoadView(section, key).channel)
end sub

' The channel last watched, the player's: Live TV opens at it, after a
' restart too. Written only when it changes, as zapping tunes one channel
' after another.
sub liveSaveChannel(section as object, key as string, channelId as integer)
    kept = liveLoadView(section, key)
    if channelId <= 0 or kept.channel = channelId then return
    liveWriteView(section, key, kept.tab, kept.category, channelId)
end sub

sub liveWriteView(section as object, key as string, shownTab as string, category as string, channel as integer)
    view = { tab: shownTab, category: category }
    if channel > 0 then view.channel = channel
    section.Write(key, FormatJson(view))
    section.Flush()
end sub
