' Live TV's recordings (docs/API.md, "Recordings"): when Live TV shows,
' its views, and the Recordings view's rows, as every app has them
' (packages/tv/test/fixtures/recordings.json). Recording, keeping and
' deleting are the web app's: here recordings are listed and played.
' Kept apart from Live.brs so that Home, which reads the summary, loads
' only this.

' --- Live TV ---

' GET /api/live: { available (channels this profile may watch), hasRecordings
' (recordings it sees, recording on or not) }. An older server, or none,
' says neither.
function recSummary(answer as dynamic) as object
    data = httpObject(answer)
    if data = invalid then data = {}
    return { available: httpTrue(data.available), hasRecordings: httpTrue(data.has_recordings) }
end function

' Whether Live TV shows (its menu entry), its views in their order, and the
' one it opens on: "kept" for the view kept before (Guide or Channels), or
' "recordings" when there are recordings and no channels, which leaves
' Guide and Channels out. With channels, Recordings shows only while there
' are some.
function recLiveViews(available as boolean, hasRecordings as boolean) as object
    if available
        views = ["guide", "channels"]
        if hasRecordings then views.Push("recordings")
        return { shown: true, views: views, opens: "kept" }
    end if
    if hasRecordings then return { shown: true, views: ["recordings"], opens: "recordings" }
    return { shown: false, views: [], opens: invalid }
end function

' The views of Live TV open, as the server says what it has. With neither
' channels nor recordings (they went while it is open), Guide and Channels,
' which say there are no channels.
function recViewsNow(available as boolean, hasRecordings as boolean) as object
    found = recLiveViews(available, hasRecordings)
    if not found.shown then return ["guide", "channels"]
    return found.views
end function

' --- The Recordings view ---

' Recently recorded's most.
function recRecentLimit() as integer
    return 20
end function

' A LiveRecording as the view uses it, read leniently: invalid for one
' that isn't an object.
function recRecording(raw as dynamic) as dynamic
    r = httpObject(raw)
    if r = invalid then return invalid
    return {
        id: httpNumber(r.id, 0),
        state: httpString(r.state),
        itemId: httpNumber(r.item_id, 0),
        title: httpSentence(r.title),
        subtitle: httpSentence(r.subtitle),
        season: httpNumber(r.season, -1),
        episode: httpNumber(r.episode, -1),
        start: httpNumber(r.start, 0),
        channelName: httpSentence(r.channel_name),
        film: httpTrue(r.film),
        group: httpString(r.group),
        positionMs: httpNumber(r.position_ms, 0),
        watched: httpTrue(r.watched),
        durationMs: httpNumber(r.duration_ms, 0)
    }
end function

' Where a recording plays from: its start once watched, else where it was
' stopped.
function recStartMs(recording as object) as integer
    if recording.watched then return 0
    position = httpNumber(recording.positionMs, 0)
    if position < 0 then return 0
    return Int(position)
end function

' Whether a comes before b: the later start first, the later id first on
' the same start.
function recNewer(a as object, b as object) as boolean
    if a.start <> b.start then return a.start > b.start
    return a.id > b.id
end function

' recordings newest first (recNewer), a merge sort: a server keeps
' hundreds.
function recNewestFirst(recordings as object) as object
    if recordings.Count() <= 1 then return recordings
    half = recordings.Count() \ 2
    first = []
    second = []
    for i = 0 to recordings.Count() - 1
        if i < half
            first.Push(recordings[i])
        else
            second.Push(recordings[i])
        end if
    end for
    first = recNewestFirst(first)
    second = recNewestFirst(second)
    out = []
    a = 0
    b = 0
    while a < first.Count() or b < second.Count()
        if b >= second.Count() or (a < first.Count() and recNewer(first[a], second[b]))
            out.Push(first[a])
            a = a + 1
        else
            out.Push(second[b])
            b = b + 1
        end if
    end while
    return out
end function

' The view's rows from GET /api/live/recordings: only recordings done with
' an item play. { recent: the newest 20, shows: [{ group, title,
' episodeCount, unwatched, latest, episodes }], films, empty }, each newest
' first. Shows are what isn't a film, by group: titled as their newest
' recording, which gives them their picture, and in the order of their
' newest. (An object's key named count would hide its Count().)
function recRows(list as dynamic) as object
    plays = []
    for each raw in httpArray(list)
        recording = recRecording(raw)
        if recording <> invalid and recording.state = "done" and recording.itemId > 0 then plays.Push(recording)
    end for
    plays = recNewestFirst(plays)
    recent = []
    shows = []
    films = []
    ' By group, its case kept: "News" and "news" are two.
    byGroup = {}
    byGroup.SetModeCaseSensitive()
    for each recording in plays
        if recent.Count() < recRecentLimit() then recent.Push(recording)
        if recording.film
            films.Push(recording)
        else
            key = recording.group
            if key = "" then key = "title:" + LCase(recording.title)
            show = byGroup[key]
            if show = invalid
                show = { group: recording.group, title: recording.title, episodeCount: 0, unwatched: 0, latest: recording, episodes: [] }
                byGroup[key] = show
                shows.Push(show)
            end if
            show.episodes.Push(recording)
            show.episodeCount = show.episodeCount + 1
            if not recording.watched then show.unwatched = show.unwatched + 1
        end if
    end for
    return { recent: recent, shows: shows, films: films, empty: plays.Count() = 0 }
end function

' Pictures asked of the server at about their tiles' and rows' widths
' (contentWideWidth, contentEpisodeWidth).
function recTileWidth() as integer
    return 400
end function

function recRowWidth() as integer
    return 300
end function

' A recording's picture: its item's, the guide's when it had one.
function recImage(recording as object, server as string, width as integer) as string
    return urlImage(server, "/api/items/" + urlValue(recording.itemId) + "/images/thumb", width)
end function

' The line under a recording's title: an episode's number and its
' subtitle ("S1 E2 · Pilot"), else its subtitle, else "" (recLine adds the
' channel, the day and the time).
function recEpisodeLine(recording as object) as string
    parts = []
    code = fmtEpisode(recording.season, recording.episode)
    if code <> "" then parts.Push(code)
    if recording.subtitle <> "" then parts.Push(recording.subtitle)
    return parts.Join(" · ")
end function

' The channel and the day it was recorded, as the Date format writes it
' (["Pley News", "Nov 4"]); with neither an episode's number nor a
' subtitle, the time too, or two of one day would read the same.
function recAired(recording as object, now as integer, zone as integer) as object
    parts = []
    if recording.channelName <> "" then parts.Push(recording.channelName)
    if recording.start > 0
        parts.Push(fmtDay(recording.start, now, zone))
        if recEpisodeLine(recording) = "" then parts.Push(fmtTimeOfDay(recording.start, zone))
    end if
    return parts
end function

' The line under a tile's title: recEpisodeLine, else recAired with the
' channel last ("Nov 4 · 1:19 PM · Pley News"): a long line is cut at its
' end, and the time tells two of one day apart.
function recLine(recording as object, now as integer, zone as integer) as string
    line = recEpisodeLine(recording)
    if line <> "" then return line
    parts = recAired(recording, now, zone)
    if recording.channelName <> "" then parts.Push(parts.Shift())
    return parts.Join(" · ")
end function

' How far along a recording started and not watched is, from 0 to 1.
function recProgress(recording as object) as float
    if recording.watched or recording.positionMs <= 0 then return 0
    return fmtProgress(recording.positionMs, recording.durationMs)
end function

' A recording as a wide tile (Tile): key names it in its row.
function recTile(recording as object, server as string, now as integer, zone as integer) as object
    return {
        title: recording.title,
        subtitle: recLine(recording, now, zone),
        image: recImage(recording, server, recTileWidth()),
        wide: true,
        progress: recProgress(recording),
        watched: recording.watched,
        kind: "recording",
        itemId: recording.itemId,
        recordingId: recording.id,
        startMs: recStartMs(recording),
        badge: "",
        key: "recording:" + urlValue(recording.id)
    }
end function

' A show as a wide tile: its newest recording's picture, its title, "3
' episodes", and how many aren't watched in its badge, in the accent
' (once every one is, the watched mark in its place).
function recShowTile(show as object, server as string) as object
    badge = ""
    if show.unwatched > 0 then badge = i18nNumber(show.unwatched)
    return {
        title: show.title,
        subtitle: t("livetv.recordings.episodes", { count: show.episodeCount }),
        image: recImage(show.latest, server, recTileWidth()),
        wide: true,
        progress: 0.0,
        watched: show.unwatched = 0,
        kind: "recordingShow",
        itemId: 0,
        group: show.group,
        badge: badge,
        badgeColor: "0x38BDF8FF",
        key: "show:" + show.group
    }
end function

' The view's rows as rows of tiles (nodesRows): Recently recorded, Shows,
' Films, in that order, those with nothing in them left out. [{ key,
' title, tiles }].
function recTileRows(list as dynamic, server as string, now as integer, zone as integer) as object
    rows = recRows(list)
    out = []
    recent = []
    for each recording in rows.recent
        recent.Push(recTile(recording, server, now, zone))
    end for
    if recent.Count() > 0 then out.Push({ key: "recent", title: t("livetv.recordings.recent"), tiles: recent })
    shows = []
    for each show in rows.shows
        shows.Push(recShowTile(show, server))
    end for
    if shows.Count() > 0 then out.Push({ key: "shows", title: t("livetv.recordings.shows"), tiles: shows })
    films = []
    for each recording in rows.films
        films.Push(recTile(recording, server, now, zone))
    end for
    if films.Count() > 0 then out.Push({ key: "films", title: t("livetv.recordings.films"), tiles: films })
    return out
end function

' A show's page (group): its title, as its newest recording's, and its
' episodes newest first as rows (EpisodeRow): what each is ("S1 E2 ·
' Pilot", its subtitle, else the show's title), then recAired's parts,
' how long it runs or has left, and Watched. { title, episodeCount, rows };
' no rows once the show has none left.
function recShowPage(list as dynamic, group as string, server as string, now as integer, zone as integer) as object
    page = { title: "", episodeCount: 0, rows: [] }
    shown = invalid
    for each show in recRows(list).shows
        if show.group = group then shown = show
    end for
    if shown = invalid then return page
    page.title = shown.title
    page.episodeCount = shown.episodeCount
    ' Looked up once for the show, not once an episode.
    watchedWord = t("browse.title.watched")
    for each recording in shown.episodes
        title = recEpisodeLine(recording)
        if title = "" then title = recording.title
        parts = recAired(recording, now, zone)
        progress = recProgress(recording)
        if progress > 0
            left = fmtLeft(recording.positionMs, recording.durationMs)
            if left <> "" then parts.Push(left)
        else
            duration = fmtDuration(recording.durationMs)
            if duration <> "" then parts.Push(duration)
        end if
        if recording.watched then parts.Push(watchedWord)
        page.rows.Push({
            title: title,
            subtitle: parts.Join(" · "),
            summary: "",
            image: recImage(recording, server, recRowWidth()),
            progress: progress,
            watched: recording.watched,
            kind: "recording",
            itemId: recording.itemId,
            recordingId: recording.id,
            startMs: recStartMs(recording)
        })
    end for
    return page
end function

' The row the focus goes to as a show's episodes come again: its
' recording's, or, deleted, the one now in its place (at), else the last.
function recFocusRow(rows as object, recordingId as dynamic, at as integer) as integer
    for i = 0 to rows.Count() - 1
        if recordingId <> invalid and rows[i].recordingId = recordingId then return i
    end for
    if at >= rows.Count() then at = rows.Count() - 1
    if at < 0 then return 0
    return at
end function

' Where a tile of the view goes: a recording plays at once, from where
' recStartMs says, never through its item's page (whose actions don't
' apply to a recording); a show opens its page. invalid for anything else.
function recNav(tile as dynamic) as dynamic
    if tile = invalid then return invalid
    kind = httpString(tile.kind)
    if kind = "recording"
        itemId = httpNumber(tile.itemId, 0)
        if itemId <= 0 then return invalid
        return { to: "player", params: { itemId: itemId, startMs: Int(httpNumber(tile.startMs, 0)) } }
    end if
    if kind = "recordingShow" then return { to: "recordingShow", params: { group: httpString(tile.group), title: httpString(tile.title) } }
    return invalid
end function

' What the view says in place of its rows: nothing plays yet, or the list
' didn't load (with the server's words, when it has some, and Try again).
' { text, retry }.
function recMessage(failed as boolean, message = "" as string) as object
    if failed
        text = t("livetv.recordings.didntLoad")
        if message <> "" then text = text + Chr(10) + message
        return { text: text, retry: true }
    end if
    return { text: t("livetv.recordings.emptyTitle") + Chr(10) + t("livetv.recordings.emptyHint"), retry: false }
end function

' What it says when the server refused the list (its answer): it didn't
' load, unless the server is from before recordings (404), which has none.
function recRefused(answer as object) as object
    return recMessage(answer.status <> 404, answer.message)
end function
