' Items as docs/API.md's types describe them.

function contentTestServer() as string
    return "http://nas:7539"
end function

function contentTestMovie() as object
    return ParseJson("{""id"":12,""library_id"":1,""kind"":""movie"",""title"":""Arrival"",""sort_title"":""Arrival"",""year"":2016,""duration_ms"":6960000,""added_at"":1700000000,""poster_url"":""/api/items/12/images/poster?v=1729600000"",""backdrop_url"":""/api/items/12/images/backdrop?v=1729600000"",""user_state"":{""position_ms"":600000,""watched"":false,""play_count"":0}}")
end function

function contentTestEpisode() as object
    return ParseJson("{""id"":101,""library_id"":2,""kind"":""episode"",""title"":""Good News About Hell"",""sort_title"":""Good News About Hell"",""index"":1,""parent_id"":100,""parent_title"":""Season 1"",""parent_index"":1,""grandparent_id"":99,""grandparent_title"":""Severance"",""duration_ms"":3300000,""added_at"":1700000000,""thumb_url"":""/api/items/101/images/thumb?v=2"",""summary"":""Mark leads a team."",""user_state"":{""position_ms"":0,""watched"":true,""play_count"":1}}")
end function

function contentTestDetail() as object
    detail = contentTestMovie()
    detail.original_title = invalid
    detail.tagline = "Why are they here?"
    detail.genres = ["Drama", "Science Fiction", "Mystery", "Thriller"]
    detail.content_rating = "PG-13"
    detail.summary = "A linguist works with the military."
    detail.files = ParseJson("[{""id"":7,""path"":""Arrival (2016).mkv"",""size"":1,""container"":""mkv"",""duration_ms"":6960000,""bitrate"":null,""width"":3840,""height"":2160,""video_codec"":""hevc"",""audio_codec"":""eac3"",""streams"":[],""edition"":null,""selected_audio"":1,""selected_subtitle"":3,""chapters"":[]}]")
    detail.markers = []
    return detail
end function

sub test_content_movie_tiles_show_poster_year_and_progress()
    tile = contentTile(contentTestMovie(), contentTestServer(), false)
    tkEqual(tile.title, "Arrival")
    tkEqual(tile.subtitle, "1 h 46 min left", "started: what is left, as on Android TV")
    tkEqual(tile.place, "2016", "the line without it, for lists that add their own")
    fresh = contentTestMovie()
    fresh.user_state.position_ms = 0
    tkEqual(contentTile(fresh, contentTestServer(), false).subtitle, "2016", "not started: the year")
    episode = contentTestEpisode()
    episode.user_state = { position_ms: 300000, watched: false }
    tkEqual(contentTile(episode, contentTestServer(), true).subtitle, "S1 E1 · 50 min left", "an episode keeps its number")
    episode.user_state = { position_ms: 300000, watched: true }
    rewatch = contentTile(episode, contentTestServer(), true)
    tkEqual(rewatch.subtitle, "S1 E1 · 50 min left", "a rewatch stopped part way says what is left")
    tkTrue(rewatch.progress > 0, "and shows its bar")
    tkEqual(tile.image, "http://nas:7539/api/items/12/images/poster?v=1729600000&w=220")
    tkEqual(tile.itemId, 12)
    tkEqual(tile.kind, "movie")
    tkFalse(tile.watched)
    tkTrue(tile.progress > 0.086 and tile.progress < 0.087, "600000 of 6960000")
    tkEqual(tile.positionMs, 600000)
end sub

sub test_content_library_posters_show_their_files_only_when_asked()
    movie = contentTestMovie()
    ' Not started, so its line is the year.
    movie.user_state.position_ms = 0
    movie.media = { bitrate: 42000000, size: 25125558681&, width: 3840, height: 1600, video_codec: "hevc", dynamic_range: "dolby_vision" }
    plain = contentTiles([movie, "not an item"], contentTestServer())
    tkEqual(plain.Count(), 1)
    tkFalse(plain[0].DoesExist("qualityBadges"), "no badges unless asked")
    tkEqual(plain[0].subtitle, "2016")
    badged = contentTiles([movie], contentTestServer(), true)
    tkEqual(badged[0].qualityBadges, ["4K", "DV"])
    tkEqual(badged[0].subtitle, "2016", "the year, unless sorted by bitrate")
    sorted = contentTiles([movie], contentTestServer(), true, true)
    tkEqual(sorted[0].qualityBadges, ["4K", "DV"])
    tkEqual(sorted[0].subtitle, "42 Mbps · 23.4 GB")
    movie.Delete("media")
    tkEqual(contentTiles([movie], contentTestServer(), true, true)[0].qualityBadges, [], "an older server's listing")
    tkEqual(contentTiles([movie], contentTestServer(), true, true)[0].subtitle, "Bitrate unknown")
end sub

sub test_content_quality_badges_say_4k_and_the_dynamic_range()
    tkEqual(contentQualityBadges({ width: 3840, height: 2160, dynamic_range: "hdr10" }), ["4K", "HDR"])
    tkEqual(contentQualityBadges({ width: 3996, height: 1716, dynamic_range: "hlg" }), ["4K", "HLG"], "a wide 4K film")
    tkEqual(contentQualityBadges({ width: 1920, height: 1080, dynamic_range: "hdr10plus" }), ["HDR+"], "no other resolution")
    tkEqual(contentQualityBadges({ width: 1920, height: 1080, dynamic_range: "sdr", video_codec: "h264" }), [], "1080p, SDR and a codec say nothing worth the room")
    tkEqual(contentQualityBadges({ width: invalid, height: invalid, dynamic_range: invalid }), [])
    tkEqual(contentQualityBadges(invalid), [])
    tkEqual(contentMediaLine({ bitrate: 8200000, size: 6979321856& }), "8.2 Mbps · 6.5 GB")
    tkEqual(contentMediaLine({ bitrate: invalid, size: 1048576 }), "1.0 MB")
    tkEqual(contentMediaLine({ bitrate: invalid, size: invalid }), "Bitrate unknown")
    tkEqual(contentMediaLine({ bitrate: invalid, size: 0 }), "", "a .strm file's media before it is found: no 0 B")
    tkEqual(contentMediaLine({ bitrate: 8200000, size: 0 }), "8.2 Mbps")
    tkEqual(contentMediaLine(invalid), "Bitrate unknown")
end sub

sub test_content_episode_tiles_name_the_show()
    tile = contentTile(contentTestEpisode(), contentTestServer(), true)
    tkEqual(tile.title, "Severance")
    tkEqual(tile.subtitle, "S1 E1 · Good News About Hell")
    tkEqual(tile.image, "http://nas:7539/api/items/101/images/thumb?v=2&w=400")
    tkTrue(tile.watched)
    tkEqual(tile.progress, 0, "watched shows no progress")
    tkEqual(tile.grandparentId, 99)
    poster = contentTile(contentTestEpisode(), contentTestServer(), false)
    tkEqual(poster.image, "http://nas:7539/api/items/101/images/poster?w=220", "the server falls back to the show's")
end sub

sub test_content_home_rows_of_every_kind()
    libraries = ParseJson("[{""id"":1,""name"":""Movies"",""kind"":""movies"",""paths"":[],""item_count"":245},{""id"":2,""name"":""TV Shows"",""kind"":""shows"",""paths"":[],""item_count"":31},{""id"":3,""name"":""Music"",""kind"":""music"",""paths"":[],""item_count"":120}]")
    hubs = [
        { key: "continue_watching", title: "Continue Watching", library_id: invalid, items: [contentTestEpisode(), contentTestMovie()] },
        { key: "my_list", title: "My List", library_id: invalid, items: [] },
        { key: "recently_added:1", title: "Recently Added in Movies", library_id: 1, items: [contentTestMovie()] },
        { key: "recently_added:3", title: "Recently Added in Music", library_id: 3, items: [{ id: 5, kind: "album", title: "Blue" }] },
        { key: "odd", title: "Odd", library_id: invalid, items: [{ id: 6, kind: "person", title: "Someone" }] }
    ]
    rows = contentHomeRows(hubs, contentTestServer())
    tkEqual(rows.Count(), 3, "an empty hub, and one of kinds this version doesn't show, are left out")
    tkEqual(rows[0].title, "Continue Watching")
    tkTrue(rows[0].wide)
    tkEqual(rows[0].tiles.Count(), 2)
    tkEqual(rows[0].tiles[1].image, "http://nas:7539/api/items/12/images/backdrop?v=1729600000&w=400", "a movie's backdrop in a wide tile")
    tkEqual(rows[1].title, "Recently Added in Movies")
    tkFalse(rows[1].wide)
    tkFalse(rows[1].square)
    tkEqual(rows[0].tiles.Count(), 2, "Continue Watching has no See all")
    tkEqual(rows[1].tiles.Count(), 2, "the movie, then See all")
    tkEqual(rows[1].tiles[1], contentSeeAllTile(1, "added", false, false))
    tkTrue(rows[2].square, "a music library's albums")
    tkTrue(rows[2].tiles[0].square)
    tkTrue(rows[2].tiles[1].square, "See all in the row's shape")
    tkEqual(rows[2].tiles[0].image, "http://nas:7539/api/items/5/images/poster?w=260", "an album's cover, asked for square")
    tkEqual(contentRowSize(false, true), { size: [288, 390], height: 454 })
    tkEqual(contentRowSize(true, false), { size: [420, 349], height: 413 }, "four wide tiles whole")
    tkEqual(contentPersonRowSize(), { size: [216, 320], height: 384 }, "people, circles")
    tkEqual(contentLibraries(libraries), [{ id: 1, name: "Movies", kind: "movies", category: "movies", itemCount: 245 }, { id: 2, name: "TV Shows", kind: "shows", category: "shows", itemCount: 31 }, { id: 3, name: "Music", kind: "music", category: "music", itemCount: 120 }])
end sub

sub test_content_a_mixed_library()
    tkEqual(contentLibraries([{ id: 4, name: "Documentaries", kind: "shows", mixed: true, item_count: 264 }]), [{ id: 4, name: "Documentaries", kind: "shows", category: "mixed", itemCount: 264 }])
    tkEqual(contentCategory({ kind: "shows", mixed: false }), "shows")
    tkEqual(contentCategory({ kind: "movies" }), "movies", "a server without mixed libraries")
end sub

sub test_content_see_all_by_row()
    tkEqual(contentSeeAllSort("recently_added:3"), "added")
    tkEqual(contentSeeAllSort("recently_added"), "added", "a library's own rows")
    tkEqual(contentSeeAllSort("recently_released:1"), "release")
    tkEqual(contentSeeAllSort("top_rated:1"), "rating")
    tkEqual(contentSeeAllSort("continue_watching:1"), "")
    tkEqual(contentSeeAllSort("my_list"), "")
    hubs = [
        { key: "top_rated:1", title: "Top Rated", library_id: 1, items: [contentTestMovie()] },
        { key: "recently_added", title: "Recently Added", library_id: invalid, items: [contentTestMovie()] }
    ]
    rows = contentHomeRows(hubs, contentTestServer())
    tkEqual(rows[0].tiles[1].sort, "rating")
    tkEqual(rows[0].tiles[1].libraryId, 1)
    tkEqual(rows[1].tiles.Count(), 1, "without its library: no See all")
end sub

' A row of collections: See all opens them, whatever its key.
sub test_content_rows_of_collections_open_them()
    hubs = [
        { key: "recently_added:1", title: "Recently Added in Movies", library_id: 1, collection_ids: [7], items: [contentTestMovie()] },
        { key: "collections:8,9", title: "Christmas", library_id: invalid, collection_ids: [8, 9], items: [contentTestMovie()] },
        { key: "recently_added:3", title: "Recently Added in Music", library_id: 3, collection_ids: [], items: [{ id: 5, kind: "album", title: "Blue" }] },
        { key: "collection:10", title: "Empty", library_id: 1, collection_ids: [10], items: [] }
    ]
    rows = contentHomeRows(hubs, contentTestServer())
    tkEqual(rows.Count(), 3, "an empty row is left out")
    tkEqual(rows[0].tiles[1], contentSeeCollectionsTile([7], "Recently Added in Movies", false, false), "a library's newest: its collection")
    tkFalse(rows[0].tiles[1].DoesExist("sort"), "not the library's Library tab")
    tkEqual(rows[1].tiles[1].collections, [8, 9])
    tkEqual(rows[1].tiles[1].rowTitle, "Christmas")
    tkEqual(rows[2].tiles[1].sort, "added", "a music library's newest, not a collection: its library")
    tkEqual(contentCollectionIds([3, "x", 0, invalid, 4]), [3, 4])
    tkEqual(contentCollectionIds(invalid), [])
end sub

sub test_content_continue_watching_on_home_and_in_a_library()
    tkTrue(contentContinueWatching("continue_watching"))
    tkTrue(contentContinueWatching("continue_watching:5"), "a library's")
    tkFalse(contentContinueWatching("continue_watching_more"))
    tkFalse(contentContinueWatching("recently_added:5"))
    rows = contentHomeRows([{ key: "continue_watching:5", title: "Continue Watching", library_id: 5, items: [contentTestEpisode()] }], contentTestServer())
    tkTrue(rows[0].wide, "a library's Continue Watching is wide, as Home's")
end sub

sub test_content_seasons_and_episodes()
    seasons = contentSeasons([
        { id: 98, kind: "season", title: "", index: 0, leaf_count: 2 },
        { id: 100, kind: "season", title: "Season 1", index: 1, leaf_count: 9, viewed_leaf_count: 3 },
        { id: 1, kind: "episode", title: "stray" }
    ])
    tkEqual(seasons, [{ itemId: 98, title: "Specials", index: 0, episodes: 2, watchedEpisodes: 0 }, { itemId: 100, title: "Season 1", index: 1, episodes: 9, watchedEpisodes: 3 }])

    started = contentTestEpisode()
    started.user_state = { position_ms: 900000, watched: false, play_count: 0 }
    episodes = contentEpisodes([contentTestEpisode(), started], contentTestServer())
    tkEqual(episodes[0].title, "1. Good News About Hell")
    tkEqual(episodes[0].image, "http://nas:7539/api/items/101/images/thumb?v=2&w=300", "sized to the list's stills")
    tkEqual(episodes[0].subtitle, "55 min · Watched")
    tkEqual(episodes[0].summary, "Mark leads a team.")
    tkEqual(episodes[1].subtitle, "40 min left")
    tkEqual([episodes[0].aired, episodes[0].score], ["", ""], "nothing known, nothing said")

    rated = contentTestEpisode()
    rated.release_date = "2024-03-12"
    rated.rating = 8.1
    tile = contentEpisodes([rated], contentTestServer())[0]
    tkEqual([tile.aired, tile.score], ["Mar 12, 2024", "8.1"], "the info block's line along the episodes")
end sub

sub test_content_details_offer_resume_and_start()
    detail = contentDetail(contentTestDetail(), contentTestServer())
    tkEqual(detail.heading, "Arrival")
    tkEqual(detail.line, "2016 · 1 h 56 min · PG-13")
    tkEqual(detail.genres, "Drama · Science Fiction · Mystery", "as Android TV's page and the artists' line")
    tkEqual(detail.buttons, ["Resume", "Play from start", "Mark as watched", "Add to My List", "More…"], "as Home's hero says it")
    tkEqual(detail.timeLeft, "1 h 46 min left", "under the line, as on Home and Android TV")
    tkEqual(detail.context, "", "a movie has no episode's line")
    tkEqual(detail.actions, ["resume", "start", "watched", "listAdd", "more"])
    tkEqual(detail.more, [{ label: "Rate", action: "rate" }, { label: "Media info", action: "info" }, { label: "Add to playlist", action: "playlist" }])
    tkEqual(detail.backdrop, "http://nas:7539/api/items/12/images/backdrop?v=1729600000&w=640", "faint behind text: small")
    tkEqual(detail.poster, "http://nas:7539/api/items/12/images/poster?v=1729600000&w=420")

    fresh = contentTestDetail()
    fresh.user_state.position_ms = 0
    fresh.user_state.watched = true
    fresh.in_watchlist = true
    fresh.user_state.rating = 7
    tkEqual(contentDetail(fresh, contentTestServer()).buttons, ["Play", "Mark as unwatched", "Remove from My List", "More…"])
    tkEqual(contentDetail(fresh, contentTestServer()).timeLeft, "", "nothing to resume")
    tkEqual(contentDetail(fresh, contentTestServer()).more[0].label, "Your rating: 4 stars", "3.5 stars shown as 4, as the other apps do")

    long = contentTestDetail()
    long.summary = String(60, "A long summary. ")
    tkEqual(Len(contentDetail(long, contentTestServer()).summary), 959, "the whole summary, trimmed")

    empty = contentTestDetail()
    empty.files = []
    tkEqual(contentDetail(empty, contentTestServer()).note, "This item has no file to play.")
    tkEqual(contentDetail(empty, contentTestServer()).buttons, ["Mark as watched", "Add to My List", "More…"], "what doesn't need a file")
    tkEqual(contentDetail(empty, contentTestServer()).more.Count(), 2, "no media info without a file")
end sub

sub test_content_details_offer_audio_and_subtitles()
    detail = contentTestDetail()
    tkFalse(contentHasTracks(detail), "no streams")
    detail.files[0].streams = [{ index: 1, kind: "audio" }, { index: 2, kind: "audio" }]
    tkTrue(contentHasTracks(detail), "two audio tracks")
    tkEqual(contentDetail(detail, contentTestServer()).buttons, ["Resume", "Play from start", "Mark as watched", "Audio and subtitles", "Add to My List", "More…"])
    tkEqual(contentDetail(detail, contentTestServer()).actions[3], "tracks")
    detail.files[0].streams = [{ index: 1, kind: "audio" }]
    tkFalse(contentHasTracks(detail), "one audio track: nothing to choose")
    detail.files[0].streams.Push({ index: 3, kind: "subtitle" })
    tkTrue(contentHasTracks(detail), "subtitles")
    detail.files = []
    tkFalse(contentHasTracks(detail), "no file")
    detail.files = [{ id: 7, streams: [] }, { id: 8, streams: [] }]
    tkTrue(contentHasTracks(detail), "versions to choose from")
end sub

sub test_content_details_offer_the_trailer()
    detail = contentTestDetail()
    detail.extras = [{ id: 40, kind: "extra", extra_type: "behind_the_scenes" }, { id: 41, kind: "extra", extra_type: "Trailer" }]
    shown = contentDetail(detail, contentTestServer())
    tkEqual(shown.buttons, ["Resume", "Play from start", "Mark as watched", "Add to My List", "Trailer", "More…"])
    tkEqual(shown.actions[4], "trailer")
    tkEqual(shown.trailerId, 41)
    detail.extras = [{ id: 40, kind: "extra", extra_type: "featurette" }]
    tkEqual(contentDetail(detail, contentTestServer()).trailerId, 0, "no trailer among the extras")
    tkEqual(contentTrailer({ extras: invalid }), 0)
end sub

sub test_content_show_details_offer_its_next_episode_and_episodes()
    show = ParseJson("{""id"":99,""kind"":""show"",""title"":""Severance"",""year"":2022,""child_count"":2,""content_rating"":""TV-MA"",""user_state"":{""position_ms"":0,""watched"":false,""play_count"":0},""files"":[],""in_watchlist"":true}")
    detail = contentDetail(show, contentTestServer())
    tkEqual(detail.line, "2022 · 2 seasons · TV-MA")
    tkEqual(detail.buttons, ["Episodes", "Mark as watched", "Remove from My List", "More…"], "before the next episode is known")
    tkEqual(detail.note, "")
    onDeck = contentTestEpisode()
    onDeck.user_state.position_ms = 600000
    detail = contentDetail(show, contentTestServer(), onDeck)
    tkEqual(detail.buttons, ["Resume S1 E1", "Episodes", "Mark as watched", "Remove from My List", "More…"])
    tkEqual(detail.actions, ["playNext", "episodes", "watched", "listRemove", "more"])
    tkEqual(detail.more, [{ label: "Rate", action: "rate" }, { label: "Add to playlist", action: "playlist" }])
end sub

sub test_content_episode_details_name_show_and_episode()
    episode = contentTestEpisode()
    episode.files = [{ id: 8, container: "mp4" }]
    detail = contentDetail(episode, contentTestServer())
    tkEqual(detail.buttons, ["Play", "Mark as unwatched", "More…"], "watched; no My List for an episode")
    tkEqual(detail.more, [{ label: "Rate", action: "rate" }, { label: "Go to show", action: "show" }, { label: "Go to season", action: "season" }, { label: "Media info", action: "info" }, { label: "Details", action: "about" }, { label: "Add to playlist", action: "playlist" }], "Details: played once")
    episode.parent_id = invalid
    tkEqual(contentDetail(episode, contentTestServer()).more[2].action, "info", "no season to go to")
    tkEqual(detail.showId, 99)
    tkEqual(detail.seasonId, 100)
    tkEqual(detail.heading, "Severance")
    tkEqual(detail.context, "S1 E1 · Good News About Hell", "under the show's name, as on Home's hero")
    tkEqual(detail.line, "55 min")
    tkEqual(contentPlayerTitle(episode), "Severance · S1 E1 · Good News About Hell")
    tkEqual(contentPlayerTitle(contentTestMovie()), "Arrival")
end sub

sub test_content_stars_round_up_as_the_other_apps()
    tkEqual(contentStars(invalid), 0)
    tkEqual(contentStars(0), 0)
    tkEqual(contentStars(1), 1, "half a star")
    tkEqual(contentStars(8), 4)
    tkEqual(contentStars(7.3), 4)
    tkEqual(contentStars(10), 5)
    tkEqual(contentStars(12), 5, "never more than 5")
    tkEqual(contentStarsLabel(0), "No rating")
    tkEqual(contentStarsLabel(1), "1 star")
    tkEqual(contentRatingLabel(0), "Rate")
    tkEqual(contentRatingLabel(5), "Your rating: 5 stars")
end sub

sub test_content_stream_formats()
    detail = contentTestDetail()
    tkEqual(contentStreamFormat({ hls: true, file_id: 7 }, detail), "hls")
    tkEqual(contentStreamFormat({ hls: false, file_id: 7 }, detail), "mkv")
    detail.files[0].container = "mov"
    tkEqual(contentStreamFormat({ hls: false, file_id: 7 }, detail), "mp4")
    tkEqual(contentStreamFormat({ hls: false, file_id: 99 }, detail), "mp4", "the first file when the id is unknown")
end sub

sub test_content_file_follows_the_version_picked_last()
    detail = { files: [{ id: 7 }, { id: 8 }, { id: 9 }] }
    tkEqual(contentFile(detail, invalid).id, 7, "the first, the default, without a pick")
    detail.picked_file_id = 9
    tkEqual(contentFile(detail, invalid).id, 9, "the version picked last, in this app or another")
    tkEqual(contentFile(detail, 8).id, 8, "the version chosen on the page comes first")
    tkEqual(contentFile(detail, 99).id, 9, "an unknown id: the version picked last")
    detail.picked_file_id = 42
    tkEqual(contentFile(detail, invalid).id, 7, "a pick that isn't among the files: the first")
    tkEqual(contentFile({ files: [] }, invalid), invalid)
end sub

sub test_content_stream_carries_text_subtitles()
    info = ParseJson("{""session_id"":""s1"",""method"":""remux"",""url"":""/api/playback/s1/master.m3u8"",""hls"":true,""file_id"":7,""duration_ms"":6960000,""audio_index"":1,""subtitle_index"":null,""burn_subtitles"":false,""audio_converted"":false,""subtitles"":[{""index"":3,""codec"":""subrip"",""language"":""eng"",""title"":""English"",""default"":false,""forced"":false,""external"":false,""text_based"":true,""url"":""/api/files/7/subtitles/3.vtt""},{""index"":4,""codec"":""subrip"",""language"":null,""title"":null,""default"":false,""forced"":true,""external"":false,""text_based"":true,""url"":""/api/files/7/subtitles/4.vtt""},{""index"":5,""codec"":""hdmv_pgs_subtitle"",""language"":""fre"",""title"":null,""default"":false,""forced"":false,""external"":false,""text_based"":false,""url"":null}],""reasons"":[],""reason"":null,""auto_quality"":null}")
    stream = contentStream(info, contentTestDetail(), contentTestServer(), 600000)
    tkEqual(stream.url, "http://nas:7539/api/playback/s1/master.m3u8")
    tkEqual(stream.streamFormat, "hls")
    tkEqual(stream.title, "Arrival")
    tkEqual(stream.playStart, 600)
    tkEqual(stream.subtitleTracks, [
        { Language: "eng", TrackName: "http://nas:7539/api/files/7/subtitles/3.vtt", Description: "English" },
        { Language: "und", TrackName: "http://nas:7539/api/files/7/subtitles/4.vtt", Description: "Forced" }
    ])
    tkEqual(stream.subtitle, "http://nas:7539/api/files/7/subtitles/3.vtt", "the file's selected_subtitle")
    tkEqual(stream.previews, "", "no key, no previews: the Video node sends no token for them")
end sub

sub test_content_stream_names_a_keyed_sessions_previews()
    key = "pley_mk_" + String(43, "a")
    stream = contentStream({ url: "/api/media/" + key + "/master.m3u8", hls: true, file_id: 7 }, contentTestDetail(), contentTestServer(), 0)
    tkEqual(stream.url, "http://nas:7539/api/media/" + key + "/master.m3u8")
    tkEqual(stream.previews, "http://nas:7539/api/media/" + key + "/previews.bif")
    direct = contentStream({ url: "/api/media/" + key + "/file.mkv", hls: false, file_id: 7 }, contentTestDetail(), contentTestServer(), 0)
    tkEqual(direct.previews, "http://nas:7539/api/media/" + key + "/previews.bif", "a direct play's too")
end sub

sub test_content_names_subtitles()
    tkEqual(contentSubtitleName({ title: "SDH" }, "eng"), "SDH")
    tkEqual(contentSubtitleName({ title: invalid }, "fre"), "French", "a file without titles: the language's name, not its code")
    tkEqual(contentSubtitleName({ title: invalid }, "fra"), "French", "the ISO 639-2/T code")
    tkEqual(contentSubtitleName({ title: invalid }, "kur"), "kur", "a language not among the 34: its code")
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "fre"), "French (Forced)")
    tkEqual(contentSubtitleName({ title: "English (Forced)", forced: true }, "eng"), "English (Forced)", "said once")
    tkEqual(contentSubtitleName({ title: "FORCED", forced: true }, "eng"), "FORCED")
    tkEqual(contentSubtitleName({ title: "Forcedly", forced: true }, "eng"), "Forcedly (Forced)")
    tkEqual(contentSubtitleName({ title: "日本語（強制）", forced: true }, "jpn"), "日本語（強制）", "Japanese's word, said once")
    tkEqual(contentSubtitleName({ title: "中文（强制）", forced: true }, "chi"), "中文（强制）", "Simplified Chinese's")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "Unknown")
    tkEqual(contentSubtitleName({ forced: true }, "und"), "Forced")
end sub

sub test_content_knows_every_languages_word_for_forced()
    tkTrue(contentSaysForced("日本語（強制）"), "Japanese's")
    tkTrue(contentSaysForced("中文（强制）"), "Simplified Chinese's")
    tkTrue(contentSaysForced("繁體中文（強制）"), "Traditional Chinese's")
    tkTrue(contentSaysForced("한국어(강제)"), "Korean's")
    tkTrue(contentSaysForced("한국어 강제 자막"), "Korean's, among other words")
    tkFalse(contentSaysForced("日本語"))
    tkFalse(contentSaysForced("한국어"))
    ' A track named in another language than the one shown says it once too.
    i18nUse("ko")
    tkEqual(contentSubtitleName({ title: "日本語（強制）", forced: true }, "jpn"), "日本語（強制）")
    tkEqual(contentSubtitleName({ title: "中文（强制）", forced: true }, "chi"), "中文（强制）")
    i18nUse("ja")
    tkEqual(contentSubtitleName({ title: "한국어(강제)", forced: true }, "kor"), "한국어(강제)")
    i18nUse("en")
end sub

sub test_content_rebuilds_only_the_home_rows_that_changed()
    hubs = [
        { key: "continue_watching", title: "Continue Watching", library_id: invalid, items: [contentTestEpisode(), contentTestMovie()] },
        { key: "recently_added:1", title: "Recently Added in Movies", library_id: 1, items: [contentTestMovie()] }
    ]
    server = contentTestServer()
    first = contentRowChanges(hubs, server, invalid)
    tkEqual(first.changed.Count(), 2, "nothing shown yet: every row")
    tkEqual(first.changed, contentHomeRows(hubs, server), "the same rows as built in one go")
    tkEqual(first.summary[0].key, "continue_watching")
    tkTrue(first.summary[0].wide)
    tkTrue(first.summary[1].built)
    known = {}
    for each row in first.summary
        known[row.key] = row.sig
    end for
    tkEqual(contentRowChanges(hubs, server, known).changed.Count(), 0, "the same answer: nothing to build")

    hubs[0].items[1].user_state.position_ms = 1200000
    hubs.Push({ key: "my_list", title: "My List", library_id: invalid, items: [contentTestMovie()] })
    hubs.Push({ key: "people", title: "People", library_id: invalid, items: [{ id: 5, kind: "person", title: "Someone" }] })
    again = contentRowChanges(hubs, server, known)
    tkEqual(again.summary.Count(), 3, "a hub with nothing this version shows is left out")
    tkEqual(again.changed.Count(), 2, "a title further along, and a new row")
    tkTrue(again.summary[0].built)
    tkFalse(again.summary[1].built)
    tkTrue(again.summary[1].sig = known["recently_added:1"])
    tkEqual(again.changed[1].key, "my_list")
end sub

sub test_content_home_asks_again_after_playing_or_a_minute()
    tkFalse(contentHomeStale(3, 3, 0), "back from a title at once")
    tkFalse(contentHomeStale(3, 3, 59))
    tkTrue(contentHomeStale(4, 3, 5), "something played")
    tkTrue(contentHomeStale(3, 3, 60), "other devices may have changed it")
end sub

sub test_content_up_next_card()
    nextEpisode = contentTestEpisode()
    nextEpisode.index = 2
    nextEpisode.title = "Half Loop"
    nextEpisode.user_state = { position_ms: 0, watched: false, play_count: 0 }
    card = contentUpNext(nextEpisode, contentTestServer())
    tkEqual(card.title, "Severance")
    tkEqual(card.line, "S1 E2 · Half Loop")
    tkEqual(card.startMs, 0)
    nextEpisode.user_state.position_ms = 120000
    tkEqual(contentUpNext(nextEpisode, contentTestServer()).startMs, 120000, "its own place")
end sub

sub test_content_credits_name_the_makers_and_the_cast()
    movie = { kind: "movie", title: "Dune", crew: [{ id: 9, name: "Grace Hopper", role: "director" }, { id: 9, name: "Grace Hopper", role: "director" }, { id: 10, name: "Ada", role: "writer" }], cast: [{ id: 1, name: "A" }, { id: 2, name: "B" }, { id: 3, name: "C" }, { id: 4, name: "D" }] }
    tkEqual(contentCredits(movie), "Directed by Grace Hopper · Starring A, B, C")
    show = { kind: "show", crew: [{ id: 5, name: "Vince", role: "creator" }], cast: [] }
    tkEqual(contentCredits(show), "Created by Vince")
    tkEqual(contentCredits({ kind: "movie" }), "")
end sub

sub test_content_details_leave_the_credits_to_cast_and_crew()
    detail = contentTestDetail()
    detail.crew = [{ id: 9, name: "Grace Hopper", role: "director" }]
    detail.cast = [{ id: 1, name: "Ada Lovelace" }]
    tkEqual(contentDetail(detail, contentTestServer()).credits, "", "Cast & crew is the row under the buttons, as on Android TV")
    detail.extras = [{ id: 41, kind: "extra", extra_type: "trailer" }]
    tkEqual(contentDetail(detail, contentTestServer()).credits, "Directed by Grace Hopper · Starring Ada Lovelace", "Extras come first")
end sub

sub test_content_about_has_the_whole_summary_and_the_facts()
    now = 1767225600 ' 2026-01-01
    movie = { kind: "movie", title: "Dune", original_title: "Dune: Part One", release_date: "2021-10-22", studio: "Legendary", summary: "Paul goes to Arrakis.", user_state: { play_count: 2 }, crew: [{ id: 1, name: "A", role: "writer" }, { id: 2, name: "B", role: "writer" }, { id: 3, name: "C", role: "writer" }, { id: 4, name: "D", role: "writer" }, { id: 5, name: "E", role: "writer" }, { id: 6, name: "F", role: "director" }] }
    lines = contentAbout(movie, now, 0).Split(Chr(10))
    tkEqual(lines[0], "Paul goes to Arrakis.")
    tkEqual(lines[1], "")
    tkEqual(lines[2], "Director: F")
    tkEqual(lines[3], "Writers: A, B, C, D and 1 more")
    tkEqual(lines[4], "Original title: Dune: Part One")
    tkEqual(lines[5], "Released: Oct 22, 2021")
    tkEqual(lines[6], "Studio: Legendary")
    tkEqual(lines[7], "Plays: 2")
    tkEqual(contentAbout({ kind: "show", studio: "HBO", summary: "" }, now, 0), "Network: HBO")
    tkEqual(contentAbout({ kind: "movie", title: "Dune", original_title: "Dune", summary: "Short." }, now, 0), "", "nothing beyond the page")
end sub

sub test_content_titles_in_french()
    i18nUse("fr")
    nbsp = Chr(160)
    tkEqual(contentDetail(contentTestDetail(), contentTestServer()).buttons, ["Reprendre", "Lire depuis le début", "Marquer comme vu", "Ajouter à Ma liste", "Plus…"])
    tkEqual(contentRatingLabel(4), "Votre note" + nbsp + ": 4 étoiles")
    tkEqual(contentStarsLabel(1), "1 étoile")
    tkEqual(contentMediaLine(invalid), "Débit inconnu")
    tkEqual(contentTiles([contentTestMovie()], contentTestServer(), true, true)[0].subtitle, "Débit inconnu", "looked up once for the page")
    tkEqual(contentEpisodes([contentTestEpisode()], contentTestServer())[0].subtitle, "55 min · Vu")
    seasons = contentSeasons([{ id: 98, kind: "season", title: "", index: 0 }, { id: 99, kind: "season", title: "", index: 2 }])
    tkEqual(seasons[0].title, "Épisodes spéciaux")
    tkEqual(seasons[1].title, "Saison 2")
    movie = { kind: "movie", title: "Dune", crew: [{ id: 9, name: "Grace Hopper", role: "director" }], cast: [{ id: 1, name: "A" }, { id: 2, name: "B" }] }
    tkEqual(contentCredits(movie), "Réalisation" + nbsp + ": Grace Hopper · Avec A, B")
    writers = []
    for i = 1 to 5
        writers.Push({ id: i, name: Chr(64 + i), role: "writer" })
    end for
    lines = contentAbout({ kind: "movie", summary: "", crew: writers, user_state: { play_count: 2 } }, 0, 0).Split(Chr(10))
    tkEqual(lines, ["Scénario" + nbsp + ": A, B, C, D et 1 autre", "Lectures" + nbsp + ": 2"])
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "eng"), "Anglais (forcés)")
    tkEqual(contentSubtitleName({ title: "Français (forcés)", forced: true }, "fre"), "Français (forcés)", "said once, in French too")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "Inconnu")
end sub

sub test_content_titles_in_polish()
    i18nUse("pl")
    tkEqual(contentDetail(contentTestDetail(), contentTestServer()).buttons, ["Wznów", "Odtwórz od początku", "Oznacz jako obejrzane", "Dodaj do Mojej listy", "Więcej…"])
    tkEqual(contentRatingLabel(4), "Twoja ocena: 4 gwiazdki")
    tkEqual(contentStarsLabel(1), "1 gwiazdka")
    tkEqual(contentStarsLabel(5), "5 gwiazdek")
    tkEqual(contentMediaLine(invalid), "Nieznana przepływność")
    tkEqual(contentEpisodes([contentTestEpisode()], contentTestServer())[0].subtitle, "55 min · Obejrzane")
    seasons = contentSeasons([{ id: 98, kind: "season", title: "", index: 0 }, { id: 99, kind: "season", title: "", index: 2 }])
    tkEqual(seasons[0].title, "Odcinki specjalne")
    tkEqual(seasons[1].title, "Sezon 2")
    movie = { kind: "movie", title: "Dune", crew: [{ id: 9, name: "Grace Hopper", role: "director" }], cast: [{ id: 1, name: "A" }, { id: 2, name: "B" }] }
    tkEqual(contentCredits(movie), "Reżyseria: Grace Hopper · Obsada: A, B")
    writers = []
    for i = 1 to 5
        writers.Push({ id: i, name: Chr(64 + i), role: "writer" })
    end for
    lines = contentAbout({ kind: "movie", summary: "", crew: writers, user_state: { play_count: 2 } }, 0, 0).Split(Chr(10))
    tkEqual(lines, ["Scenariusz: A, B, C, D i jeszcze 1 osoba", "Odtworzenia: 2"])
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "eng"), "Angielski (wymuszone)")
    tkEqual(contentSubtitleName({ title: "Polski (wymuszone)", forced: true }, "pol"), "Polski (wymuszone)", "said once, in Polish too")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "Nieznane")
end sub

sub test_content_titles_in_german()
    i18nUse("de")
    tkEqual(contentStarsLabel(1), "1 Stern")
    tkEqual(contentStarsLabel(5), "5 Sterne")
    tkEqual(contentMediaLine(invalid), "Bitrate unbekannt")
    seasons = contentSeasons([{ id: 98, kind: "season", title: "", index: 0 }, { id: 99, kind: "season", title: "", index: 2 }])
    tkEqual(seasons[0].title, "Specials")
    tkEqual(seasons[1].title, "Staffel 2")
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "eng"), "Englisch (erzwungen)")
    tkEqual(contentSubtitleName({ title: "Deutsch (erzwungen)", forced: true }, "ger"), "Deutsch (erzwungen)", "said once, in German too")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "Unbekannt")
end sub

sub test_content_titles_in_turkish()
    i18nUse("tr")
    tkEqual(contentStarsLabel(1), "1 yıldız")
    tkEqual(contentStarsLabel(5), "5 yıldız")
    tkEqual(contentMediaLine(invalid), "Bit hızı bilinmiyor")
    seasons = contentSeasons([{ id: 98, kind: "season", title: "", index: 0 }, { id: 99, kind: "season", title: "", index: 2 }])
    tkEqual(seasons[0].title, "Özel bölümler")
    tkEqual(seasons[1].title, "2. Sezon")
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "eng"), "İngilizce (Zorunlu)")
    tkEqual(contentSubtitleName({ title: "Türkçe (Zorunlu)", forced: true }, "tur"), "Türkçe (Zorunlu)", "said once, in Turkish too")
    tkEqual(contentSubtitleName({ title: "TÜRKÇE ZORUNLU", forced: true }, "tur"), "TÜRKÇE ZORUNLU", "in capitals too")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "Bilinmiyor")
    i18nUse("en")
end sub

sub test_content_titles_in_korean()
    i18nUse("ko")
    tkEqual(contentStarsLabel(1), "별 1개")
    tkEqual(contentStarsLabel(5), "별 5개")
    tkEqual(contentMediaLine(invalid), "비트레이트 알 수 없음")
    seasons = contentSeasons([{ id: 98, kind: "season", title: "", index: 0 }, { id: 99, kind: "season", title: "", index: 2 }])
    tkEqual(seasons[0].title, "스페셜")
    tkEqual(seasons[1].title, "시즌 2")
    tkEqual(contentSubtitleName({ title: invalid, forced: true }, "eng"), "영어(강제)")
    tkEqual(contentSubtitleName({ title: "한국어(강제)", forced: true }, "kor"), "한국어(강제)", "said once, in Korean too")
    tkEqual(contentSubtitleName({ title: "한국어 강제 자막", forced: true }, "kor"), "한국어 강제 자막")
    tkEqual(contentSubtitleName({ title: "" }, "und"), "알 수 없음")
    i18nUse("en")
end sub

sub test_content_titles_in_spanish()
    i18nUse("es")
    show = ParseJson("{""id"":99,""kind"":""show"",""title"":""Severance"",""year"":2022,""child_count"":2,""user_state"":{""position_ms"":0,""watched"":false},""files"":[]}")
    onDeck = contentTestEpisode()
    onDeck.user_state.position_ms = 600000
    detail = contentDetail(show, contentTestServer(), onDeck)
    tkEqual(detail.line, "2022 · 2 temporadas")
    tkEqual(detail.buttons, ["Reanudar T1 E1", "Episodios", "Marcar como visto", "Añadir a Mi lista", "Más…"])
    tkEqual(detail.more[0].label, "Valorar")
    artist = contentTile({ id: 3, kind: "artist", title: "Someone", child_count: 1 }, contentTestServer(), false)
    tkEqual(artist.subtitle, "1 álbum")
    artist = contentTile({ id: 3, kind: "artist", title: "Someone", child_count: 12345 }, contentTestServer(), false)
    tkEqual(artist.subtitle, "12.345 álbumes", "a count is written the language's way")
    tkEqual(contentHomeRows([{ key: "top_rated:1", title: "Mejor valoradas", library_id: 1, items: [contentTestMovie()] }], contentTestServer())[0].tiles[1].title, "Ver todo")
    tkEqual(contentSubtitleName({ title: "Español", forced: true }, "spa"), "Español (forzados)")
    tkEqual(contentSubtitleName({ title: "Forzados", forced: true }, "spa"), "Forzados")
end sub

sub test_content_details_offers_details_in_more()
    movie = { id: 5, kind: "movie", title: "Dune", studio: "Legendary", files: [{ id: 1 }], user_state: {} }
    actions = []
    for each entry in contentDetail(movie, contentTestServer()).more
        actions.Push(entry.action)
    end for
    tkEqual(actions, ["rate", "info", "about", "playlist"])
end sub

sub test_content_detail_parts_and_chips()
    movie = { kind: "movie", year: 2021, duration_ms: 9300000, content_rating: "PG-13", rating: 7.9, files: [{ width: 3840, height: 2160, streams: [{ kind: "video", dynamic_range: "hdr10" }] }] }
    tkEqual(contentDetailParts(movie), [{ text: "2021" }, { text: "2 h 35 min" }, { text: "PG-13", boxed: true }, { text: "7.9", star: true }, { text: "4K", boxed: true }, { text: "HDR", boxed: true }])
    episode = { kind: "episode", grandparent_title: "Show", title: "Pilot", parent_index: 1, index: 2, duration_ms: 2700000 }
    tkEqual(contentDetailParts(episode), [{ text: "45 min" }], "S1 E2 and its title are the line over it")
    chips = contentDetailChips(["Resume from 1:02", "Play from start", "More…"], ["resume", "start", "more"])
    tkEqual(chips[0], { label: "Resume from 1:02", icon: "play", width: 0 })
    tkEqual(chips[1], { label: "", icon: "rotate-ccw", name: "Play from start", width: 0 })
    tkEqual(chips[2].icon, "ellipsis")
end sub

sub test_content_episode_to_watch()
    tkEqual(contentEpisodeToWatch([{ progress: 0, watched: true }, { progress: 0.4, watched: false }, { progress: 0, watched: false }]), 1, "the one begun")
    tkEqual(contentEpisodeToWatch([{ progress: 0, watched: true }, { progress: 0, watched: false }]), 1, "else the first not watched")
    tkEqual(contentEpisodeToWatch([{ progress: 0, watched: true }, { progress: 0.5, watched: true }]), 1, "a rewatch begun")
    tkEqual(contentEpisodeToWatch([{ progress: 0, watched: true }, { progress: 0, watched: true }]), 0, "all watched: the first")
    tkEqual(contentEpisodeToWatch([]), 0)
end sub

sub test_content_action_chips()
    chips = contentActionChips(["Play", "Shuffle", "Go to artist"], ["play", "shuffle", "artist"])
    tkEqual(chips[0], { label: "Play", icon: "play", width: 0 }, "the first a pill")
    tkEqual(chips[1], { label: "", icon: "shuffle", name: "Shuffle", width: 0 }, "the rest round, named")
    tkEqual(chips[2].icon, "user-round")
    tkEqual(contentActionChips(["Play", "Delete"], ["play", "delete"])[1].icon, "trash-2", "a playlist's Delete a trash can, as on Android TV")
    tkEqual(contentActionChips(["Play", "Now playing"], ["play", "nowPlaying"])[1].icon, "audio-lines", "the rail's Now Playing icon")
    tkEqual(contentActionChips(["Rename"], ["unknown"])[0].icon, "info")
end sub
