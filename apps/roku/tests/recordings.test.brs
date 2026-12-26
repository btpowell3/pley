' Live TV's Recordings view: what plays, in which rows, from where, and
' when Live TV shows at all, as every app has it
' (packages/tv/test/fixtures/recordings.json, which the runner gives as
' pkg:/fixtures/recordings.json); then what this app makes of them.

function recordingsTestFixture() as object
    data = ParseJson(ReadAsciiFile("pkg:/fixtures/recordings.json"))
    if data = invalid or httpArray(data.cases).Count() = 0 or httpArray(data.live).Count() = 0
        tkFail("the fixture packages/tv/test/fixtures/recordings.json didn't load")
        return invalid
    end if
    return data
end function

function recordingsTestIds(recordings as object) as object
    ids = []
    for each recording in recordings
        ids.Push(recording.id)
    end for
    return ids
end function

sub test_recordings_rows_are_the_fixtures()
    fixture = recordingsTestFixture()
    if fixture = invalid then return
    tkEqual(recRecentLimit(), fixture.recent_limit)
    for each c in fixture.cases
        rows = recRows(c.recordings)
        out = c.out
        tkEqual(recordingsTestIds(rows.recent), out.recent, c.name + ": recently recorded")
        tkEqual(recordingsTestIds(rows.films), out.films, c.name + ": films")
        tkEqual(rows.empty, out.empty, c.name + ": empty")
        tkEqual(rows.shows.Count(), out.shows.Count(), c.name + ": shows")
        for i = 0 to out.shows.Count() - 1
            if i < rows.shows.Count()
                show = rows.shows[i]
                expected = out.shows[i]
                what = c.name + ": show " + expected.group
                tkEqual(show.group, expected.group, what)
                tkEqual(show.title, expected.title, what + "'s title")
                tkEqual(show.episodeCount, expected.count, what + "'s count")
                tkEqual(show.unwatched, expected.unwatched, what + "'s unwatched")
                tkEqual(show.latest.id, expected.latest, what + "'s newest")
                tkEqual(recordingsTestIds(show.episodes), expected.episodes, what + "'s episodes")
            end if
        end for
        ' Where each recording that plays starts.
        starts = {}
        for each raw in c.recordings
            recording = recRecording(raw)
            if recording.state = "done" and recording.itemId > 0 then starts[recording.id.ToStr()] = recStartMs(recording)
        end for
        tkEqual(starts.Count(), out.start_ms.Count(), c.name + ": recordings that play")
        for each id in out.start_ms
            tkEqual(starts[id], out.start_ms[id], c.name + ": recording " + id + " starts")
        end for
    end for
end sub

sub test_recordings_live_views_are_the_fixtures()
    fixture = recordingsTestFixture()
    if fixture = invalid then return
    for each c in fixture.live
        views = recLiveViews(c.available, c.has_recordings)
        tkEqual(views.shown, c.out.shown, c.name + ": shown")
        tkEqual(views.views, c.out.views, c.name + ": views")
        if c.out.opens = invalid
            tkInvalid(views.opens, c.name + ": opens on nothing")
        else
            tkEqual(views.opens, c.out.opens, c.name + ": opens")
        end if
    end for
end sub

' Live TV open as its summary comes again.
sub test_recordings_views_follow_the_summary()
    tkEqual(recViewsNow(true, true), ["guide", "channels", "recordings"], "the first recording")
    tkEqual(recViewsNow(true, false), ["guide", "channels"], "the last one gone")
    tkEqual(recViewsNow(false, true), ["recordings"], "the channels gone: the recordings alone")
    tkEqual(recViewsNow(false, false), ["guide", "channels"], "neither: the channels' views, which say there are none")
end sub

sub test_recordings_summary_says_whether_live_tv_shows()
    summary = recSummary({ available: false, allowed: true, channels: 0, sources: 0, recent: [], can_record: false, has_recordings: true, why_not_record: "off", later: "a field to come" })
    tkEqual(summary, { available: false, hasRecordings: true }, "fields it doesn't know are passed over")
    tkTrue(recLiveViews(summary.available, summary.hasRecordings).shown, "recordings without channels: Live TV in the menu")
    tkEqual(recLiveViews(summary.available, summary.hasRecordings).views, ["recordings"], "nothing of the guide or the channels")
    tkEqual(recSummary({ available: true }), { available: true, hasRecordings: false }, "a server before recordings")
    tkEqual(recSummary(invalid), { available: false, hasRecordings: false }, "a server without Live TV (404)")
    tkEqual(recSummary({ available: "yes", has_recordings: 1 }), { available: false, hasRecordings: false }, "only booleans count")
end sub

sub test_recordings_kept_view_is_never_recordings()
    section = tkRegistrySection()
    key = liveViewKey("http://tv:7539", 2)
    liveSaveView(section, key, { tab: "channels", category: "all" })
    tkEqual(liveLoadView(section, key).tab, "channels")
    section.Write(key, "{""tab"":""recordings"",""category"":""all""}")
    tkEqual(liveLoadView(section, key).tab, "guide", "Recordings kept somehow opens the Guide")
    tkEqual(recLiveViews(true, true).opens, "kept", "with channels, Live TV opens on the view kept")
end sub

sub test_recordings_read_leniently()
    tkInvalid(recRecording("not one"))
    recording = recRecording({ id: 9, state: "done", item_id: 90, title: "Quiz Night", subtitle: invalid, season: invalid, episode: invalid, start: 1000, channel_name: "Pley One", film: false, group: "quiznight", position_ms: 5000, watched: false, duration_ms: invalid, owners: ["someone"], keep: true })
    tkEqual(recording.itemId, 90)
    tkEqual(recording.subtitle, "")
    tkEqual(recording.season, -1)
    tkEqual(recording.durationMs, 0)
    tkEqual(recStartMs(recording), 5000)
    rows = recRows([{ id: 1, state: "done", item_id: 10, title: "A", start: 5, film: false, group: "a" }, { id: 2, state: "done", title: "No item", start: 6, group: "b" }, "not one", invalid])
    tkEqual(recordingsTestIds(rows.recent), [1], "without an item nothing plays")
    tkEqual(rows.shows[0].episodeCount, 1)
end sub

' A day in the Roku's time zone (recLine writes the channel's day in it).
function recordingsTestLocal(year as integer, month as integer, day as integer) as integer
    date = CreateObject("roDateTime")
    date.FromISO8601String(year.ToStr() + "-" + fmtTwo(month) + "-" + fmtTwo(day) + "T12:00:00Z")
    return date.AsSeconds() - fmtZoneSeconds()
end function

sub test_recordings_tiles_and_their_lines()
    fixture = recordingsTestFixture()
    if fixture = invalid then return
    rows = recTileRows(fixture.cases[0].recordings, "http://tv:7539", 10000, 0)
    keys = []
    titles = []
    for each row in rows
        keys.Push(row.key)
        titles.Push(row.title)
    end for
    tkEqual(keys, ["recent", "shows", "films"])
    tkEqual(titles, ["Recently recorded", "Shows", "Films"])
    newest = rows[0].tiles[0]
    tkEqual(newest.title, "Quiz Night")
    tkEqual(newest.subtitle, "S1 E2", "an episode: its number, no subtitle")
    tkEqual(newest.image, "http://tv:7539/api/items/1002/images/thumb?w=400")
    tkTrue(newest.wide)
    tkEqual(newest.kind, "recording")
    tkEqual(newest.itemId, 1002)
    tkEqual(newest.startMs, 600000)
    tkTrue(Abs(newest.progress - 1 / 3) < 0.001, "stopped a third of the way")
    tkFalse(newest.watched)
    pilot = rows[0].tiles[3]
    tkEqual(pilot.subtitle, "S1 E1 · Pilot", "an episode: its number and its subtitle")
    tkTrue(pilot.watched)
    tkEqual(pilot.progress, 0, "watched: the mark, not the line")
    tkEqual(pilot.startMs, 0)
    quiz = rows[1].tiles[0]
    tkEqual(quiz.title, "Quiz Night")
    tkEqual(quiz.subtitle, "2 episodes")
    tkEqual(quiz.badge, "1", "the unwatched in the badge")
    tkFalse(quiz.watched)
    tkEqual(quiz.image, "http://tv:7539/api/items/1002/images/thumb?w=400", "the newest recording's picture")
    tkEqual(quiz.kind, "recordingShow")
    tkEqual(rows[1].tiles[1].subtitle, "1 episode")
    watched = recShowTile({ group: "g", title: "Seen", episodeCount: 3, unwatched: 0, latest: recRecording({ id: 1, item_id: 5 }) }, "")
    tkEqual(watched.badge, "", "every one watched: no badge")
    tkTrue(watched.watched, "but the mark")
    ' Neither an episode nor a subtitle: the channel, the day and the time,
    ' as the app's clock tells it.
    at = recordingsTestLocal(2026, 11, 4)
    fmtUse("auto", "12")
    tkEqual(recLine({ season: -1, episode: -1, subtitle: "", channelName: "Pley One", start: at }, at, fmtZoneSeconds()), "Nov 4 · 12:00 PM · Pley One")
    tkEqual(recLine({ season: -1, episode: -1, subtitle: "", channelName: "Pley One", start: at + 4740 }, at, fmtZoneSeconds()), "Nov 4 · 1:19 PM · Pley One", "another of that day")
    fmtUse("auto", "24")
    tkEqual(recLine({ season: -1, episode: -1, subtitle: "Final", channelName: "Pley One", start: at }, at, fmtZoneSeconds()), "Final", "a subtitle")
    tkEqual(recLine({ season: -1, episode: 3, subtitle: "", channelName: "Pley One", start: at }, at, fmtZoneSeconds()), "E3")
    tkEqual(recLine({ season: 2, episode: -1, subtitle: "", channelName: "Pley One", start: at }, at, fmtZoneSeconds()), "Nov 4 · 12:00 · Pley One", "a season without an episode numbers nothing")
    fmtUse("dmy-dots", "24")
    tkEqual(recLine({ season: -1, episode: -1, subtitle: "", channelName: "Pley One", start: at }, at, fmtZoneSeconds()), "04.11. · 12:00 · Pley One", "the Date format chosen")
    tkEqual(recTileRows([], "", 0, 0), [], "nothing recorded: no rows")
end sub

sub test_recordings_episodes_in_other_languages()
    i18nUse("pl")
    GetGlobalAA().i18nCache = invalid
    show = { group: "g", title: "Teleturniej", episodeCount: 5, unwatched: 1200, latest: recRecording({ id: 1, item_id: 5 }) }
    tile = recShowTile(show, "")
    tkEqual(tile.subtitle, "5 odcinków")
    tkEqual(tile.badge, "1200", "Polish groups thousands only from five digits")
    i18nUse("ja")
    GetGlobalAA().i18nCache = invalid
    tkEqual(recShowTile(show, "").subtitle, "5話")
    i18nUse("fr")
    GetGlobalAA().i18nCache = invalid
    tkEqual(recMessage(false).text, "Rien n’est encore enregistré" + Chr(10) + "Les programmes enregistrés depuis le guide de l’app web de Pley s’affichent ici.")
end sub

sub test_recordings_play_and_never_open_the_item_page()
    tile = { kind: "recording", itemId: 1002, startMs: 600000 }
    tkEqual(recNav(tile), { to: "player", params: { itemId: 1002, startMs: 600000 } }, "the player, where it stopped")
    tkEqual(recNav({ kind: "recording", itemId: 1001, startMs: 0 }).to, "player", "never the item's details")
    tkEqual(recNav({ kind: "recordingShow", group: "quiznight", title: "Quiz Night" }), { to: "recordingShow", params: { group: "quiznight", title: "Quiz Night" } })
    tkInvalid(recNav({ kind: "recording", itemId: 0, startMs: 0 }), "nothing to play")
    tkInvalid(recNav({ kind: "movie", itemId: 7 }))
    tkInvalid(recNav(invalid))
end sub

sub test_recordings_show_page()
    fixture = recordingsTestFixture()
    if fixture = invalid then return
    page = recShowPage(fixture.cases[0].recordings, "quiznight", "http://tv:7539", 10000, 0)
    tkEqual(page.title, "Quiz Night")
    tkEqual(page.episodeCount, 2)
    tkEqual(page.rows.Count(), 2, "what plays, not what records")
    tkEqual(page.rows[0].title, "S1 E2", "newest first")
    tkEqual(page.rows[1].title, "S1 E1 · Pilot")
    tkEqual(page.rows[0].image, "http://tv:7539/api/items/1002/images/thumb?w=300")
    tkEqual(page.rows[0].startMs, 600000)
    tkEqual(page.rows[0].subtitle, "Jan 1 · 20 min left", "no channel: the day, and what's left")
    tkEqual(page.rows[1].subtitle, "Jan 1 · 30 min · Watched")
    tkEqual(recNav(page.rows[0]), { to: "player", params: { itemId: 1002, startMs: 600000 } })
    news = recShowPage(fixture.cases[0].recordings, "eveningnews", "", 10000, 0)
    tkEqual(news.rows[0].title, "Evening News", "neither episode nor subtitle: the show's title")
    at = recordingsTestLocal(2026, 11, 4)
    fmtUse("auto", "24")
    twice = []
    for each start in [at, at + 4740]
        twice.Push({ id: start, state: "done", item_id: 9, title: "Evening News", start: start, channel_name: "Pley One", group: "eveningnews", duration_ms: 1800000 })
    end for
    news = recShowPage(twice, "eveningnews", "", at, fmtZoneSeconds())
    tkEqual(news.rows[0].subtitle, "Pley One · Nov 4 · 13:19 · 30 min", "and the time, which tells two of a day apart")
    tkEqual(news.rows[1].subtitle, "Pley One · Nov 4 · 12:00 · 30 min")
    gone = recShowPage(fixture.cases[0].recordings, "morningshow", "", 10000, 0)
    tkEqual(gone.rows.Count(), 0, "a show with nothing that plays has no page")
    films = recShowPage(fixture.cases[0].recordings, "thelongfilm", "", 10000, 0)
    tkEqual(films.rows.Count(), 0, "a film isn't a show")
end sub

sub test_recordings_show_page_keeps_its_place()
    rows = [{ recordingId: 9 }, { recordingId: 7 }, { recordingId: 5 }]
    tkEqual(recFocusRow(rows, 7, 0), 1, "its recording, moved by a new one before it")
    tkEqual(recFocusRow(rows, 6, 1), 1, "deleted: the one that took its place")
    tkEqual(recFocusRow(rows, 4, 3), 2, "the last deleted: the one now last")
    tkEqual(recFocusRow(rows, invalid, 0), 0, "the page's first list")
end sub

sub test_recordings_empty_and_failed()
    fixture = recordingsTestFixture()
    if fixture = invalid then return
    tkTrue(recRows(fixture.cases[1].recordings).empty)
    tkEqual(recTileRows(fixture.cases[1].recordings, "", 0, 0), [], "nothing plays yet: no rows")
    empty = recMessage(false)
    tkEqual(empty.text, "Nothing recorded yet" + Chr(10) + "Programs recorded from the guide in Pley's web app show here.")
    tkFalse(empty.retry)
    failed = recMessage(true, "The server stopped.")
    tkEqual(failed.text, "The recordings didn't load" + Chr(10) + "The server stopped.")
    tkTrue(failed.retry, "Try again")
    tkEqual(recMessage(true).text, "The recordings didn't load")
    refused = recRefused({ ok: false, status: 500, message: "The server stopped." })
    tkEqual(refused, failed, "a refusal is a list that didn't load")
    tkEqual(recRefused({ ok: false, status: 404, message: "Not found." }), empty, "a server from before recordings has none")
end sub
