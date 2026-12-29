' The server's JSON as the screens show it: plain fields, which become
' ContentNodes (lib/Nodes.brs): movies, TV shows and music.

function contentShown(kind as string) as boolean
    return kind = "movie" or kind = "show" or kind = "season" or kind = "episode" or contentMusic(kind)
end function

' Artists, albums and tracks: square pictures, played by the music player.
function contentMusic(kind as string) as boolean
    return kind = "artist" or kind = "album" or kind = "track"
end function

' Movies, episodes and extras (trailers and the like) play in the player.
function contentPlayable(kind as string) as boolean
    return kind = "movie" or kind = "episode" or kind = "extra"
end function

' Picture widths asked of the server, those of the cells that show them
' (the server resizes to buckets): small pictures load fast and keep a
' Roku Express's texture memory free.
function contentPosterWidth() as integer
    return 220
end function

function contentWideWidth() as integer
    return 400
end function

function contentEpisodeWidth() as integer
    return 300
end function

' Square tiles: an album's cover, an artist's picture.
function contentSquareWidth() as integer
    return 260
end function

' Backdrops are drawn faint (15 % and 40 %) behind text: a third of the
' screen's width is plenty.
function contentBackdropWidth() as integer
    return 640
end function

' The poster beside a title's details.
function contentDetailPosterWidth() as integer
    return 420
end function

' One tile of a row or a grid. wide: a 16:9 picture (Continue Watching,
' episodes) instead of a poster. A video started and not finished says
' what is left instead of its year, as on Android TV ("1 h 14 min left";
' an episode "S1 E3 · 18 min left"); place is the line without it, for
' lists that add their own.
function contentTile(item as object, server as string, wide as boolean) as object
    kind = httpString(item.kind)
    title = httpSentence(item.title)
    subtitle = ""
    code = ""
    showTitle = ""
    if kind = "movie" or kind = "show"
        year = httpNumber(item.year, 0)
        if year > 0 then subtitle = Int(year).ToStr()
    else if kind = "season"
        subtitle = httpSentence(item.parent_title)
    else if kind = "artist"
        albums = Int(httpNumber(item.child_count, 0))
        if albums > 0 then subtitle = t("browse.counts.albums", { count: albums })
    else if kind = "album"
        subtitle = httpSentence(item.parent_title)
        year = httpNumber(item.year, 0)
        if subtitle = "" and year > 0 then subtitle = urlValue(year)
    else if kind = "track"
        subtitle = httpSentence(item.grandparent_title)
    else if kind = "episode"
        showTitle = httpSentence(item.grandparent_title)
        code = fmtEpisode(item.parent_index, item.index)
        parts = []
        if code <> "" then parts.Push(code)
        if title <> "" then parts.Push(title)
        if showTitle <> ""
            subtitle = parts.Join(" · ")
            title = showTitle
        else
            subtitle = code
        end if
    end if
    placeLine = subtitle
    state = httpObject(item.user_state)
    position = 0
    watched = false
    if state <> invalid
        position = httpNumber(state.position_ms, 0)
        watched = httpTrue(state.watched)
    end if
    duration = httpNumber(item.duration_ms, 0)
    video = kind = "movie" or kind = "episode" or kind = "extra"
    ' A watched video with a place is a rewatch stopped part way: its bar shows.
    progress = 0.0
    if video or not watched then progress = fmtProgress(position, duration)
    if progress > 0 and progress < 1 and video
        left = fmtLeft(position, duration, not wide)
        if left <> ""
            subtitle = left
            if kind = "episode" and showTitle <> "" and code <> "" then subtitle = code + " · " + left
        end if
    end if
    return {
        title: title,
        subtitle: subtitle,
        place: placeLine,
        image: contentTileImage(item, server, wide, 0),
        wide: wide,
        square: contentMusic(kind) and not wide,
        progress: progress,
        watched: watched,
        itemId: httpNumber(item.id, 0),
        kind: kind,
        parentId: httpNumber(item.parent_id, 0),
        grandparentId: httpNumber(item.grandparent_id, 0),
        positionMs: position,
        durationMs: duration
    }
end function

' The picture of a tile, width pixels wide (0: the tile's own size): for
' wide tiles an episode's still or a backdrop, else the poster. Seasons
' and episodes without a poster of their own ask for theirs anyway: the
' server answers with the show's.
function contentTileImage(item as object, server as string, wide as boolean, width as integer) as string
    kind = httpString(item.kind)
    if wide
        if width = 0 then width = contentWideWidth()
        for each key in ["thumb_url", "backdrop_url", "poster_url"]
            url = urlImage(server, item[key], width)
            if url <> "" then return url
        end for
        return ""
    end if
    if width = 0
        width = contentPosterWidth()
        if contentMusic(kind) then width = contentSquareWidth()
    end if
    url = urlImage(server, item.poster_url, width)
    if url = "" and (kind = "season" or kind = "episode" or kind = "album" or kind = "track")
        url = urlImage(server, "/api/items/" + urlValue(item.id) + "/images/poster", width)
    end if
    return url
end function

' The libraries, in the profile's order: [{ id, name, kind, category,
' itemCount }].
' (A key named count would hide the array's Count().)
function contentLibraries(libraries as dynamic) as object
    out = []
    for each library in httpArray(libraries)
        kind = httpString(library.kind)
        if kind = "movies" or kind = "shows" or kind = "music"
            out.Push({ id: httpNumber(library.id, 0), name: httpSentence(library.name), kind: kind, category: contentCategory(library), itemCount: httpNumber(library.item_count, 0) })
        end if
    end for
    return out
end function

' What a library holds, for its icon, its Library tab's name and its
' counts' words: its kind, or "mixed" for one of both movies and shows,
' whose kind says only which sorts it offers. An older server has no mixed
' libraries.
function contentCategory(library as object) as string
    if httpTrue(library.mixed) then return "mixed"
    return httpString(library.kind)
end function

' Home's rows from GET /api/hubs/home (a library's Recommended rows too):
' [{ key, title, wide, square, tiles }]. Titles of kinds this version
' doesn't show are left out, and rows left empty with them. A row of
' collections ends with See all, which opens them (the collection, or the
' merged page of several, as the web's row title and See all do); a music
' library's newest, which isn't one, its library's Library tab.
function contentHomeRows(hubs as dynamic, server as string) as object
    rows = []
    for each hub in httpArray(hubs)
        key = httpString(hub.key)
        wide = contentContinueWatching(key)
        square = contentRowSquare(hub)
        items = []
        for each item in httpArray(hub.items)
            if GetInterface(item, "ifAssociativeArray") <> invalid and contentShown(httpString(item.kind)) then items.Push(contentTile(item, server, wide))
        end for
        sort = contentSeeAllSort(key)
        libraryId = httpNumber(hub.library_id, 0)
        collections = contentCollectionIds(hub.collection_ids)
        if items.Count() > 0 and collections.Count() > 0
            items.Push(contentSeeCollectionsTile(collections, httpSentence(hub.title), wide, square))
        else if items.Count() > 0 and sort <> "" and libraryId > 0
            items.Push(contentSeeAllTile(libraryId, sort, wide, square))
        end if
        if items.Count() > 0 then rows.Push({ key: key, title: httpSentence(hub.title), wide: wide, square: square, tiles: items })
    end for
    return rows
end function

' The Library tab's sort a row's See all shows its library in, as the row
' lists it (newest or best first, the web's and Android's): "" for rows
' without one.
function contentSeeAllSort(key as string) as string
    if Left(key, 14) = "recently_added" then return "added"
    if Left(key, 17) = "recently_released" then return "release"
    if Left(key, 9) = "top_rated" then return "rating"
    return ""
end function

' See all at a row's end, in the row's shape: its library's Library tab in
' sort's order.
function contentSeeAllTile(libraryId as dynamic, sort as string, wide as boolean, square as boolean) as object
    return { title: t("common.actions.seeAll"), subtitle: "", image: "", wide: wide, square: square, progress: 0.0, watched: false, itemId: 0, kind: "more", list: "", query: "", libraryId: libraryId, sort: sort }
end function

' See all at the end of a row of collections: { kind "more", collections
' (their ids), rowTitle }, without the sort a library's See all has.
function contentSeeCollectionsTile(ids as object, rowTitle as string, wide as boolean, square as boolean) as object
    return { title: t("common.actions.seeAll"), subtitle: "", image: "", wide: wide, square: square, progress: 0.0, watched: false, itemId: 0, kind: "more", list: "", query: "", collections: ids, rowTitle: rowTitle }
end function

' A hub's collection_ids, the valid ones.
function contentCollectionIds(value as dynamic) as object
    ids = []
    for each id in httpArray(value)
        if httpNumber(id, 0) > 0 then ids.Push(httpNumber(id, 0))
    end for
    return ids
end function

' Whether a row is Continue Watching: Home's ("continue_watching"), or a
' library's, whose key names it ("continue_watching:5").
function contentContinueWatching(key as string) as boolean
    return key = "continue_watching" or Left(key, 18) = "continue_watching:"
end function

' Whether a hub's row is of square tiles: a music library's, by its first
' title.
function contentRowSquare(hub as object) as boolean
    if contentContinueWatching(httpString(hub.key)) then return false
    items = httpArray(hub.items)
    if items.Count() = 0 or GetInterface(items[0], "ifAssociativeArray") = invalid then return false
    return contentMusic(httpString(items[0].kind))
end function

' The size of a row's tiles, and the row's height, for its shape, as the
' Android TV app's (TileKind, doubled): a 16:9 picture 396 wide (Android
' TV's 408 would leave a fourth cut by a few pixels at the row's end;
' four whole fit, the fifth showing as the next), a square 264 or a
' poster 216, two lines of text 28 px under it, 24 px at its left and 30
' over it for the focused tile's growth and ring (Tile), and the row's
' header.
' A row of people, circles 192 px across, as Android TV's (TileKind.Person).
function contentPersonRowSize() as object
    return { size: [216, 320], height: 384 }
end function

function contentRowSize(wide as boolean, square as boolean) as object
    if wide then return { size: [420, 349], height: 413 }
    if square then return { size: [288, 390], height: 454 }
    return { size: [240, 450], height: 514 }
end function

' A short fingerprint of a hub as the server sent it.
function contentSignature(value as object) as string
    bytes = CreateObject("roByteArray")
    bytes.FromAsciiString(FormatJson(value))
    return bytes.GetCRC32().ToStr() + ":" + bytes.Count().ToStr()
end function

' Whether Home asks for its rows again as it shows: after something played
' here, or when they are a minute old, for what the person's other devices
' played or marked meanwhile. Roku's HTTP can't read the server's event
' stream as it comes; rows that didn't change cost
' the server's answer only.
function contentHomeStale(played as integer, playedSeen as integer, seconds as integer) as boolean
    return played <> playedSeen or seconds >= 60
end function

' Home's rows from GET /api/hubs/home (as contentHomeRows), made again only
' where they changed: known holds the fingerprint of each row Home shows
' ({ key: signature }), taken from the server's JSON, so a hub sent as
' before isn't even read. { summary: [{ key, wide, square, sig, built }]
' for every row in order, changed: the rows to build, in order }.
function contentRowChanges(hubs as dynamic, server as string, known as dynamic) as object
    shown = httpObject(known)
    summary = []
    changed = []
    for each hub in httpArray(hubs)
        if GetInterface(hub, "ifAssociativeArray") <> invalid
            key = httpString(hub.key)
            sig = contentSignature(hub)
            if shown <> invalid and shown.DoesExist(key) and shown[key] = sig
                summary.Push({ key: key, wide: contentContinueWatching(key), square: contentRowSquare(hub), sig: sig, built: false })
            else
                for each row in contentHomeRows([hub], server)
                    summary.Push({ key: row.key, wide: row.wide, square: row.square, sig: sig, built: true })
                    changed.Push(row)
                end for
            end if
        end if
    end for
    return { summary: summary, changed: changed }
end function

' Tiles of the titles in a listing (a library page, search) this version
' shows. A library's listing carries each title's media (MediaSummary):
' with badges its posters carry their quality badges (qualityBadges), and
' with bitrate their bitrate and size take the year's place under them.
function contentTiles(items as dynamic, server as string, badges = false as boolean, bitrate = false as boolean) as object
    tiles = []
    ' Looked up once for the page, not once a tile.
    unknown = ""
    if bitrate then unknown = t("browse.title.bitrateUnknown")
    for each item in httpArray(items)
        if GetInterface(item, "ifAssociativeArray") <> invalid and contentShown(httpString(item.kind))
            tile = contentTile(item, server, false)
            if badges then tile.qualityBadges = contentQualityBadges(item.media)
            if bitrate then tile.subtitle = contentMediaLine(item.media, unknown)
            tiles.Push(tile)
        end if
    end for
    return tiles
end function

' What sets a title's best file apart, as the other apps badge a library's
' posters: "4K", then its dynamic range ("DV", "HDR+", "HDR", "HLG": HDR10+
' and HDR10 read as plain HDR there, as in the filters).
' No other resolution and no codec: "1080p" or "H.264" on most posters
' says nothing worth the room.
function contentQualityBadges(media as dynamic) as object
    summary = httpObject(media)
    if summary = invalid then return []
    badges = []
    if httpNumber(summary.width, 0) >= 3800 or httpNumber(summary.height, 0) >= 2100 then badges.Push("4K")
    ranges = { dolby_vision: "DV", hdr10plus: "HDR+", hdr10: "HDR", hlg: "HLG" }
    range = httpString(summary.dynamic_range)
    if range <> "" and ranges.DoesExist(range) then badges.Push(ranges[range])
    return badges
end function

' The line under a poster sorted by bitrate: "42 Mbps · 23.4 GB", or
' "Bitrate unknown" (unknown: those words, when the caller has them).
function contentMediaLine(media as dynamic, unknown = "" as string) as string
    summary = httpObject(media)
    parts = []
    if summary <> invalid
        ' A size of 0 is one not known yet (a .strm file's media before it is
        ' found): left out, and with no bitrate either, nothing is said.
        size = httpNumber(summary.size, -1)
        if size = 0 and httpNumber(summary.bitrate, 0) <= 0 then return ""
        sizeText = ""
        if size > 0 then sizeText = fmtBytes(summary.size)
        for each part in [fmtBitrate(summary.bitrate), sizeText]
            if part <> "" then parts.Push(part)
        end for
    end if
    if parts.Count() > 0 then return parts.Join(" · ")
    if unknown = "" then unknown = t("browse.title.bitrateUnknown")
    return unknown
end function

' A show's seasons: [{ itemId, title, index, episodes, watchedEpisodes }].
function contentSeasons(children as dynamic) as object
    seasons = []
    for each item in httpArray(children)
        if GetInterface(item, "ifAssociativeArray") <> invalid and httpString(item.kind) = "season"
            title = httpSentence(item.title)
            index = httpNumber(item.index, -1)
            if title = ""
                if index = 0
                    title = t("browse.title.specials")
                else
                    title = t("browse.title.season", { number: urlValue(index) })
                end if
            end if
            seasons.Push({ itemId: httpNumber(item.id, 0), title: title, index: index, episodes: httpNumber(item.leaf_count, 0), watchedEpisodes: httpNumber(item.viewed_leaf_count, 0) })
        end if
    end for
    return seasons
end function

' A season's episodes, as rows: { itemId, kind, title ("1. Pilot"),
' subtitle, summary, image, progress, watched, positionMs, durationMs,
' parentId, grandparentId }.
function contentEpisodes(children as dynamic, server as string) as object
    episodes = []
    ' Looked up once for the season, not once an episode.
    watchedWord = t("browse.title.watched")
    day = CreateObject("roRegex", "^([0-9]{4})-([0-9]{2})-([0-9]{2})", "")
    for each item in httpArray(children)
        if GetInterface(item, "ifAssociativeArray") <> invalid and httpString(item.kind) = "episode"
            tile = contentTile(item, server, true)
            tile.image = contentTileImage(item, server, true, contentEpisodeWidth())
            title = httpSentence(item.title)
            index = httpNumber(item.index, -1)
            if index >= 0 then title = urlValue(index) + ". " + title
            tile.title = title
            parts = []
            duration = fmtDuration(tile.durationMs)
            if tile.progress > 0
                parts.Push(fmtLeft(tile.positionMs, tile.durationMs))
            else if duration <> ""
                parts.Push(duration)
            end if
            if tile.watched and tile.progress <= 0 then parts.Push(watchedWord)
            tile.subtitle = parts.Join(" · ")
            tile.summary = httpClean(item.summary, 300, false)
            ' For the info block's line, in place of the page's: when it
            ' aired, as the Date format writes it with its year, and its
            ' rating. Its time is the note beside its name.
            tile.aired = ""
            groups = day.Match(httpString(item.release_date))
            if groups.Count() = 4
                month = groups[2].ToInt()
                date = groups[3].ToInt()
                if month >= 1 and month <= 12 and date >= 1 and date <= 31 then tile.aired = fmtWriteDate(groups[1].ToInt(), month, date, "full")
            end if
            tile.score = ""
            score = httpNumber(item.rating, 0)
            if score > 0 then tile.score = fmtOneDecimal(score)
            episodes.Push(tile)
        end if
    end for
    return episodes
end function

' A page's buttons as a ChipRow's, as Android TV's: the first a pill with
' its icon, the rest round icons named while focused. actions name the
' icons (Play's, Shuffle's, a person for Go to artist, the rail's audio
' lines for Now playing, a pencil for Rename or a reason, a trash can for
' Delete, a cross for Decline, a plus to ask for a title, a check to
' approve one).
function contentActionChips(labels as object, actions as object) as object
    icons = { play: "play", shuffle: "shuffle", artist: "user-round", nowPlaying: "audio-lines", rename: "pencil", delete: "trash-2", collection: "layers", open: "play", request: "plus", pick: "plus", follow: "bookmark-plus", unfollow: "bookmark-check", approve: "check", decline: "x", declineReason: "pencil", retry: "rotate-ccw", withdraw: "x", cancel: "x", signIn: "user-round", create: "plus" }
    chips = []
    for i = 0 to labels.Count() - 1
        icon = invalid
        if i < actions.Count() then icon = icons[actions[i]]
        if icon = invalid then icon = "info"
        if i = 0
            chips.Push({ label: labels[i], icon: icon, width: 0 })
        else
            chips.Push({ label: "", icon: icon, name: labels[i], width: 0 })
        end if
    end for
    return chips
end function

' Keeps the focus on the chip it was on, once a ChipRow's chips change.
sub contentKeepChip(row as object, at as integer, hadFocus as boolean)
    count = row.chips.Count()
    if count = 0 then return
    if at < 0 then at = 0
    if at > count - 1 then at = count - 1
    row.focusIndex = at
    if hadFocus then row.setFocus(true)
end sub

' Where a season's episodes ([{ progress, watched }], contentEpisodes')
' start, as on Android TV: the first one begun and not finished (a rewatch
' too), else the first not watched, else the first.
function contentEpisodeToWatch(episodes as object) as integer
    for i = 0 to episodes.Count() - 1
        episode = episodes[i]
        if episode.progress > 0 and episode.progress < 1 then return i
    end for
    for i = 0 to episodes.Count() - 1
        if episodes[i].watched <> true then return i
    end for
    return 0
end function

' A title's details screen (a movie, an episode, a show or an extra): what
' it shows and which buttons it has. An episode's heading is its show's,
' its context "S1 E2 · Pilot" under it, as on Home's hero and Android TV's
' page; a title to resume says its time left ("40 min left") under its
' line. actions match buttons: "resume",
' "start", "playNext" (a show's next episode, onDeck), "episodes",
' "watched", "unwatched", "tracks" (Audio and subtitles), "listAdd",
' "listRemove", "trailer" (trailerId's) and "more". More holds what is
' used less, as on the other TVs ([{ label, action }]): "rate", "show" and
' "season" (an episode's), "info" (Media info) and "playlist". onDeck is
' a show's episode to play next (ItemSummary), invalid until the server
' said or when there is none.
function contentDetail(detail as object, server as string, onDeck = invalid as dynamic) as object
    kind = httpString(detail.kind)
    title = httpSentence(detail.title)
    heading = title
    context = ""
    line = fmtMeta(detail)
    if kind = "show"
        parts = []
        year = httpNumber(detail.year, 0)
        if year > 0 then parts.Push(urlValue(year))
        seasons = Int(httpNumber(detail.child_count, 0))
        if seasons > 0 then parts.Push(t("browse.counts.seasons", { count: seasons }))
        rating = httpSentence(detail.content_rating)
        if rating <> "" then parts.Push(rating)
        score = httpNumber(detail.rating, 0)
        if score > 0 then parts.Push("★ " + fmtOneDecimal(score))
        line = parts.Join(" · ")
    else if kind = "episode"
        showTitle = httpSentence(detail.grandparent_title)
        parts = []
        code = fmtEpisode(detail.parent_index, detail.index)
        if code <> "" then parts.Push(code)
        if showTitle <> ""
            if title <> "" then parts.Push(title)
            heading = showTitle
        end if
        context = parts.Join(" · ")
    end if
    tagline = httpSentence(detail.tagline)
    state = httpObject(detail.user_state)
    position = 0
    if state <> invalid then position = httpNumber(state.position_ms, 0)
    duration = httpNumber(detail.duration_ms, 0)
    watched = false
    if state <> invalid then watched = httpTrue(state.watched)
    inList = httpTrue(detail.in_watchlist)
    files = httpArray(detail.files)
    buttons = []
    actions = []
    note = ""
    timeLeft = ""
    if kind = "show"
        upcoming = httpObject(onDeck)
        if upcoming <> invalid
            code = fmtEpisode(upcoming.parent_index, upcoming.index)
            upcomingState = httpObject(upcoming.user_state)
            if upcomingState <> invalid and fmtResumable(upcomingState.position_ms, upcoming.duration_ms)
                buttons.Push(t("browse.title.resumeEpisode", { episode: code }))
            else
                buttons.Push(t("browse.title.playEpisode", { episode: code }))
            end if
            actions.Push("playNext")
        end if
        buttons.Push(t("browse.title.episodes"))
        actions.Push("episodes")
    else if not contentPlayable(kind)
        note = t("browse.title.cantPlayKind")
    else if files.Count() = 0
        note = t("browse.title.noFile")
    else if fmtResumable(position, duration)
        buttons = [t("common.actions.resume"), t("browse.title.playFromStart")]
        actions = ["resume", "start"]
        timeLeft = fmtLeft(position, duration)
    else
        buttons = [t("common.actions.play")]
        actions = ["start"]
    end if
    if kind = "movie" or kind = "episode" or kind = "show"
        if watched
            buttons.Push(t("browse.title.markUnwatched"))
            actions.Push("unwatched")
        else
            buttons.Push(t("browse.title.markWatched"))
            actions.Push("watched")
        end if
    end if
    if (kind = "movie" or kind = "episode") and contentHasTracks(detail)
        buttons.Push(t("browse.title.tracks"))
        actions.Push("tracks")
    end if
    if kind = "movie" or kind = "show"
        if inList
            buttons.Push(t("browse.title.removeFromMyList"))
            actions.Push("listRemove")
        else
            buttons.Push(t("browse.title.addToMyList"))
            actions.Push("listAdd")
        end if
    end if
    trailerId = 0
    if kind = "movie" or kind = "show" or kind = "episode" then trailerId = contentTrailer(detail)
    if trailerId > 0
        buttons.Push(t("browse.title.trailer"))
        actions.Push("trailer")
    end if
    stars = 0
    if state <> invalid then stars = contentStars(state.rating)
    more = []
    rateable = kind = "movie" or kind = "episode" or kind = "show"
    if rateable then more.Push({ label: contentRatingLabel(stars), action: "rate" })
    if kind = "episode" and httpNumber(detail.grandparent_id, 0) > 0
        more.Push({ label: t("browse.title.goToShow"), action: "show" })
        if httpNumber(detail.parent_id, 0) > 0 then more.Push({ label: t("browse.title.goToSeason"), action: "season" })
    end if
    if (kind = "movie" or kind = "episode") and files.Count() > 0 then more.Push({ label: t("browse.title.mediaInfo"), action: "info" })
    if contentAbout(detail, 0, 0) <> "" then more.Push({ label: t("browse.title.details"), action: "about" })
    if rateable then more.Push({ label: t("browse.title.addToPlaylist"), action: "playlist" })
    if more.Count() > 0
        buttons.Push(t("browse.title.more"))
        actions.Push("more")
    end if
    backdrop = urlImage(server, detail.backdrop_url, contentBackdropWidth())
    if backdrop = "" then backdrop = urlImage(server, detail.thumb_url, contentBackdropWidth())
    genres = []
    for each genre in httpArray(detail.genres)
        name = httpSentence(genre)
        if name <> "" and genres.Count() < 3 then genres.Push(name)
    end for
    ' Who made it and who is in it, unless Cast & crew is the row right
    ' under the buttons (a movie's or an episode's without extras), which
    ' names them, as on Android TV.
    credits = ""
    if kind = "show" or httpArray(detail.extras).Count() > 0 then credits = contentCredits(detail)
    return {
        itemId: httpNumber(detail.id, 0),
        kind: kind,
        heading: heading,
        context: context,
        line: line,
        timeLeft: timeLeft,
        tagline: tagline,
        genres: genres.Join(" · "),
        credits: credits,
        summary: httpClean(detail.summary, 1200, true),
        backdrop: backdrop,
        poster: contentTileImage(detail, server, false, contentDetailPosterWidth()),
        positionMs: position,
        durationMs: duration,
        watched: watched,
        inList: inList,
        stars: stars,
        showId: httpNumber(detail.grandparent_id, 0),
        seasonId: httpNumber(detail.parent_id, 0),
        trailerId: trailerId,
        buttons: buttons,
        actions: actions,
        more: more,
        note: note
    }
end function

' Who made a title and who is in it, as Android TV's title page says it:
' "Directed by Grace Hopper · Starring Ada Lovelace, Alan Turing" (a
' show's creators: "Created by"), two of the makers and three of the cast.
function contentCredits(detail as object) as string
    parts = []
    makers = contentCrew(detail, "director")
    if makers.Count() > 0
        parts.Push(t("browse.title.directedBy", { names: contentFirstNames(makers, 2) }))
    else
        makers = contentCrew(detail, "creator")
        if makers.Count() > 0 then parts.Push(t("browse.title.createdBy", { names: contentFirstNames(makers, 2) }))
    end if
    stars = []
    for each credit in httpArray(detail.cast)
        name = ""
        if GetInterface(credit, "ifAssociativeArray") <> invalid then name = httpSentence(credit.name)
        if name <> "" and stars.Count() < 3 then stars.Push(name)
    end for
    if stars.Count() > 0 then parts.Push(t("browse.title.starring", { names: stars.Join(", ") }))
    return parts.Join(" · ")
end function

' The first `most` of names, joined: "Grace Hopper, Alan Turing".
function contentFirstNames(names as object, most as integer) as string
    shown = []
    for each name in names
        if shown.Count() < most then shown.Push(name)
    end for
    return shown.Join(", ")
end function

' The names of a title's crew in role, each once, in the server's order.
function contentCrew(detail as object, role as string) as object
    names = []
    seen = {}
    for each credit in httpArray(detail.crew)
        if GetInterface(credit, "ifAssociativeArray") <> invalid and httpString(credit.role) = role
            name = httpSentence(credit.name)
            key = urlValue(credit.id) + ":" + name
            if name <> "" and not seen.DoesExist(key)
                seen[key] = true
                names.Push(name)
            end if
        end if
    end for
    return names
end function

' Four of names, then how many more: "A, B, C, D and 2 more".
function contentNamesAndMore(names as object) as string
    shown = contentFirstNames(names, 4)
    if names.Count() <= 4 then return shown
    return t("browse.about.andMore", { names: shown, count: names.Count() - 4 })
end function

' A title's Details, its More's panel, as Android TV's Details section
' says them: the whole summary (the page cuts it), then who created,
' directed and wrote it (four names a role, then "and 2 more"), the
' original title, when it came out, the studio (a show's or an episode's
' network) and how many times the profile played it. "" when there is
' nothing to say beyond the page. now and zone write the day (0 for none:
' whether there is anything only).
function contentAbout(detail as object, now as integer, zone as integer) as string
    lines = []
    facts = []
    kind = httpString(detail.kind)
    creators = contentCrew(detail, "creator")
    if creators.Count() > 0 then facts.Push(t("browse.about.createdBy", { names: contentNamesAndMore(creators) }))
    directors = contentCrew(detail, "director")
    if directors.Count() > 0 then facts.Push(t("browse.about.directors", { count: directors.Count(), names: contentNamesAndMore(directors) }))
    writers = contentCrew(detail, "writer")
    if writers.Count() > 0 then facts.Push(t("browse.about.writers", { count: writers.Count(), names: contentNamesAndMore(writers) }))
    original = httpSentence(detail.original_title)
    if original <> "" and original <> httpSentence(detail.title) then facts.Push(t("browse.about.originalTitle", { title: original }))
    released = httpString(detail.release_date)
    if kind <> "episode" and released <> ""
        day = fmtDateText(released, now, zone)
        if day = "" then day = released
        facts.Push(t("browse.about.released", { date: day }))
    end if
    studio = httpSentence(detail.studio)
    if studio <> ""
        if kind = "show" or kind = "episode"
            facts.Push(t("browse.about.network", { name: studio }))
        else
            facts.Push(t("browse.about.studio", { name: studio }))
        end if
    end if
    state = httpObject(detail.user_state)
    plays = 0
    if state <> invalid then plays = Int(httpNumber(state.play_count, 0))
    if plays > 0 then facts.Push(t("browse.about.plays", { n: plays }))
    summary = httpClean(detail.summary, 4000, true)
    ' The page shows two lines of the summary at the least (seven buttons
    ' and the credits line): anything longer may be cut there.
    if facts.Count() = 0 and Len(summary) <= 140 then return ""
    if summary <> "" then lines.Push(summary)
    if facts.Count() > 0
        if lines.Count() > 0 then lines.Push("")
        for each fact in facts
            lines.Push(fact)
        end for
    end if
    return lines.Join(Chr(10))
end function

' The title's first trailer among its extras (extra_type "trailer"), which
' the server lists first: its id, 0 for none.
function contentTrailer(detail as object) as dynamic
    for each extra in httpArray(detail.extras)
        if GetInterface(extra, "ifAssociativeArray") <> invalid and LCase(httpString(extra.extra_type)) = "trailer" then return httpNumber(extra.id, 0)
    end for
    return 0
end function

' Whether a title's page offers Audio and subtitles before playing: it has
' versions to choose from, or its file has two audio tracks or more, or
' subtitles.
function contentHasTracks(detail as object) as boolean
    if httpArray(detail.files).Count() > 1 then return true
    file = httpObject(contentFile(detail, invalid))
    if file = invalid then return false
    audio = 0
    for each stream in httpArray(file.streams)
        if GetInterface(stream, "ifAssociativeArray") <> invalid
            kind = httpString(stream.kind)
            if kind = "subtitle" then return true
            if kind = "audio" then audio = audio + 1
        end if
    end for
    return audio > 1
end function

' The stars of the profile's own rating (user_state.rating, 0 to 10 in
' half stars), rounded up as the other apps show it: 0 for none.
function contentStars(rating as dynamic) as integer
    value = httpNumber(rating, 0)
    if value <= 0 then return 0
    stars = -Int(-value / 2)
    if stars > 5 then stars = 5
    return stars
end function

' "1 star", "4 stars"; "No rating" for none.
function contentStarsLabel(stars as integer) as string
    if stars = 0 then return t("browse.title.noRating")
    return t("browse.title.stars", { count: stars })
end function

' A title page's rating button: Rate, or the stars given.
function contentRatingLabel(stars as integer) as string
    if stars = 0 then return t("browse.title.rate")
    return t("browse.title.yourRating", { stars: contentStarsLabel(stars) })
end function

' The file a playback plays: the one with fileId, else the version the
' person picked last (picked_file_id, which another app may have saved),
' else the first, which is the movie's default: as the server plays it.
function contentFile(detail as object, fileId as dynamic) as dynamic
    files = httpArray(detail.files)
    for each wanted in [httpNumber(fileId, -1), httpNumber(detail.picked_file_id, -1)]
        for each file in files
            if GetInterface(file, "ifAssociativeArray") <> invalid and httpNumber(file.id, -2) = wanted then return file
        end for
    end for
    if files.Count() > 0 then return files[0]
    return invalid
end function

' The Video node's streamFormat for a PlaybackInfo: HLS for remuxes and
' transcodes, else the original file's container.
function contentStreamFormat(info as object, detail as object) as string
    if httpTrue(info.hls) then return "hls"
    file = contentFile(detail, info.file_id)
    container = ""
    if file <> invalid then container = LCase(httpString(file.container))
    if container = "mkv" or container = "webm" then return "mkv"
    if container = "mp3" then return "mp3"
    return "mp4"
end function

' What the Video node opens for a PlaybackInfo: { url, streamFormat,
' title, playStart, subtitleTracks, subtitle, previews }. subtitle is the
' TrackName of the subtitles the person's choices pick ("" for none); the
' server sends text tracks as WebVTT. previews: the seek previews as a BIF
' file beside a keyed session's media, which Roku's trick play shows ("" for
' an address without a key).
function contentStream(info as object, detail as object, server as string, startMs as dynamic) as object
    url = httpString(info.url)
    if Left(url, 1) = "/" then url = server + url
    previews = ""
    keyed = CreateObject("roRegex", "^(.*/api/media/pley_mk_[A-Za-z0-9_-]+/)[^/]+$", "")
    match = keyed.Match(url)
    if match.Count() = 2 then previews = match[1] + "previews.bif"
    file = contentFile(detail, info.file_id)
    selected = -1
    if file <> invalid then selected = httpNumber(file.selected_subtitle, -1)
    tracks = []
    subtitle = ""
    for each track in httpArray(info.subtitles)
        trackUrl = httpString(track.url)
        if trackUrl <> ""
            if Left(trackUrl, 1) = "/" then trackUrl = server + trackUrl
            language = httpString(track.language)
            if language = "" then language = "und"
            tracks.Push({ Language: language, TrackName: trackUrl, Description: contentSubtitleName(track, language) })
            if httpNumber(track.index, -2) = selected then subtitle = trackUrl
        end if
    end for
    return {
        url: url,
        streamFormat: contentStreamFormat(info, detail),
        title: contentPlayerTitle(detail),
        playStart: Int(httpNumber(startMs, 0) / 1000),
        subtitleTracks: tracks,
        subtitle: subtitle,
        previews: previews
    }
end function

' What Roku's subtitle menu calls a track: its title, else its language's
' name (its code for one not among the 34); "Unknown" for neither, "Forced"
' for forced ones of no language. A title that says forced isn't said twice.
function contentSubtitleName(track as object, language as string) as string
    name = httpSentence(track.title)
    if name = "" and language <> "und" then name = fmtLanguageName(language, language)
    forced = httpTrue(track.forced)
    if name = ""
        if forced then return t("browse.subtitles.forced")
        return t("browse.subtitles.unknown")
    end if
    if forced and not contentSaysForced(name) then return t("browse.subtitles.namedForced", { name: name })
    return name
end function

' Whether a track's name says it is forced, in English, French, Spanish,
' German, Polish, Turkish, Chinese, Japanese or Korean ("Forced", "English
' (Forced)", "Français (forcés)", "Forzados", "Deutsch (erzwungen)", "Polski
' (wymuszone)", "Türkçe (Zorunlu)", "中文（强制）", "日本語（強制）",
' "한국어(강제)"), as the catalogs write it.
function contentSaysForced(name as string) as boolean
    re = CreateObject("roRegex", "(^|[^a-z0-9])(forced|forcée?s?|forzad[oa]s?|wymuszon[aey]|erzwungene?|zorunlu|強制|强制|강제)($|[^a-z0-9])", "i")
    return re.IsMatch(name)
end function

' "Show · S1 E2 · Pilot" for an episode, the title for a movie.
function contentPlayerTitle(detail as object) as string
    title = httpSentence(detail.title)
    if httpString(detail.kind) <> "episode" then return title
    parts = []
    showTitle = httpSentence(detail.grandparent_title)
    if showTitle <> "" then parts.Push(showTitle)
    code = fmtEpisode(detail.parent_index, detail.index)
    if code <> "" then parts.Push(code)
    if title <> "" then parts.Push(title)
    return parts.Join(" · ")
end function

' Up Next's card for the next episode: { itemId, title, line,
' startMs }.
function contentUpNext(item as object, server as string) as object
    tile = contentTile(item, server, true)
    ' A movie (a playlist's next): its year.
    line = tile.place
    if tile.kind = "episode"
        line = fmtEpisode(item.parent_index, item.index)
        title = httpSentence(item.title)
        if title <> ""
            if line <> "" then line = line + " · "
            line = line + title
        end if
    end if
    return { itemId: tile.itemId, title: tile.title, line: line, startMs: playerStartOf(tile.positionMs, tile.durationMs) }
end function

' A title's quality badges ("4K", "DV"): its media's, else its first file's.
function contentItemBadges(item as object) as object
    media = httpObject(item.media)
    if media <> invalid then return contentQualityBadges(media)
    files = httpArray(item.files)
    if files.Count() = 0 then return []
    file = httpObject(files[0])
    if file = invalid then return []
    range = invalid
    for each stream in httpArray(file.streams)
        if GetInterface(stream, "ifAssociativeArray") <> invalid and httpString(stream.kind) = "video" and range = invalid then range = stream.dynamic_range
    end for
    return contentQualityBadges({ width: file.width, height: file.height, dynamic_range: range })
end function

' The title page's line as MetaRow draws it, as Android TV's: [{ text,
' boxed, star }], the content rating and the quality boxed, the score
' after a star. An episode's "S1 E2 · Pilot" is the line over it
' (contentDetail's context).
function contentDetailParts(detail as object) as object
    kind = httpString(detail.kind)
    parts = []
    year = httpNumber(detail.year, 0)
    if year > 0 and kind <> "episode" then parts.Push({ text: urlValue(year) })
    if kind = "show"
        seasons = Int(httpNumber(detail.child_count, 0))
        if seasons > 0 then parts.Push({ text: t("browse.counts.seasons", { count: seasons }) })
    else
        duration = fmtDuration(detail.duration_ms)
        if duration <> "" then parts.Push({ text: duration })
    end if
    rating = httpSentence(detail.content_rating)
    if rating <> "" then parts.Push({ text: rating, boxed: true })
    score = httpNumber(detail.rating, 0)
    if score > 0 then parts.Push({ text: fmtOneDecimal(score), star: true })
    for each badge in contentItemBadges(detail)
        parts.Push({ text: badge, boxed: true })
    end for
    return parts
end function

' The title page's buttons as chips (ChipRow), as Android TV's: the first,
' what plays, a pill with its icon and words; the rest round icons, named
' under them while focused.
function contentDetailChips(labels as object, actions as object) as object
    icons = {
        resume: "play", start: "rotate-ccw", playNext: "play", episodes: "list-video", watched: "circle-check",
        unwatched: "eye-off", tracks: "captions", listAdd: "bookmark-plus", listRemove: "bookmark-check",
        trailer: "film", more: "ellipsis"
    }
    chips = []
    for i = 0 to actions.Count() - 1
        icon = icons[actions[i]]
        if icon = invalid then icon = "ellipsis"
        if i = 0 and (actions[i] = "resume" or actions[i] = "start" or actions[i] = "playNext")
            chips.Push({ label: labels[i], icon: "play", width: 0 })
        else
            chips.Push({ label: "", icon: icon, name: labels[i], width: 0 })
        end if
    end for
    return chips
end function
