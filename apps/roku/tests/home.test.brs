function homeTestEpisode() as object
    return { id: 103, kind: "episode", title: "The Long Night", grandparent_title: "Fixture Show", grandparent_id: 90, parent_id: 100, parent_index: 2, index: 5, duration_ms: 3600000, year: 2019, added_at: 10, user_state: { position_ms: 2040000, watched: false } }
end function

sub test_home_hero_is_the_first_of_continue_watching()
    hubs = [
        { key: "my_list", items: [{ id: 1, kind: "movie", title: "Newest", added_at: 99 }] },
        { key: "continue_watching", items: [homeTestEpisode(), { id: 2, kind: "movie", title: "Second", added_at: 50 }] }
    ]
    tkEqual(homeHeroItem(hubs).id, 103)
end sub

sub test_home_hero_without_continue_watching_is_the_newest_video()
    hubs = [
        { key: "recently_added:3", items: [{ id: 7, kind: "album", title: "An album", added_at: 900 }] },
        { key: "recently_added:1", items: [{ id: 1, kind: "movie", title: "Older", added_at: 100 }, { id: 2, kind: "movie", title: "Newer", added_at: 200 }] },
        { key: "continue_watching", items: [] }
    ]
    tkEqual(homeHeroItem(hubs).id, 2)
    tkEqual(homeHeroItem([{ key: "recently_added:3", items: [{ id: 7, kind: "album", title: "An album", added_at: 900 }] }]).id, 7, "music when there is nothing else")
    tkEqual(homeHeroItem([]), invalid)
    tkEqual(homeHeroItem(invalid), invalid)
end sub

sub test_home_info_names_the_show_over_the_episode()
    info = homeInfo(homeTestEpisode(), "http://s", false)
    tkEqual(info.title, "Fixture Show")
    tkEqual(info.context, "S2 E5 · The Long Night")
    tkEqual(info.meta, "2019 · 1 h")
    tkEqual(info.timeLeft, "26 min left")
    tkTrue(info.progress > 0.56 and info.progress < 0.57)
    tkTrue(info.video)
    tkFalse(info.complete)
    tkEqual(info.backdrop, "http://s/api/items/90/images/backdrop?w=960", "the show's, without one of its own")
end sub

sub test_home_info_from_details_has_the_rating_and_badges()
    detail = { id: 5, kind: "movie", title: "Dune", year: 2021, duration_ms: 9300000, content_rating: "PG-13", rating: 7.9, summary: "Paul goes to Arrakis.", backdrop_url: "/api/items/5/images/backdrop?v=1", user_state: { position_ms: 0, watched: true }, files: [{ width: 3840, height: 2160, streams: [{ kind: "video", dynamic_range: "dolby_vision" }] }] }
    info = homeInfo(detail, "http://s", true)
    tkEqual(info.title, "Dune")
    tkEqual(info.context, "")
    tkEqual(info.meta, "2021 · 2 h 35 min · PG-13 · ★ 7.9 · 4K · DV")
    tkEqual(info.metaParts, [{ text: "2021" }, { text: "2 h 35 min" }, { text: "PG-13", boxed: true }, { text: "7.9", star: true }, { text: "4K", boxed: true }, { text: "DV", boxed: true }], "boxed and starred, as Android TV draws them")
    tkEqual(info.summary, "Paul goes to Arrakis.")
    tkEqual(info.timeLeft, "", "watched: not in progress")
    tkTrue(info.watched)
    detail.user_state = { position_ms: 4650000, watched: true }
    tkEqual(homeInfo(detail, "http://s", true).timeLeft, "1 h 18 min left", "a rewatch stopped part way is in progress")
    track = { id: 6, kind: "track", title: "A track", duration_ms: 240000, user_state: { position_ms: 120000, watched: true } }
    tkEqual(homeInfo(track, "http://s", true).timeLeft, "", "a track heard to its end starts again")
    tkEqual(info.backdrop, "http://s/api/items/5/images/backdrop?v=1&w=960")
end sub

sub test_home_info_counts_a_shows_seasons()
    info = homeInfo({ id: 9, kind: "show", title: "A show", year: 2008, child_count: 5, user_state: {} }, "http://s", false)
    tkEqual(info.meta, "2008 · 5 seasons")
    tkFalse(info.video)
    tkEqual(homeInfo({ id: 9, kind: "season", title: "Season 1", leaf_count: 1, user_state: {} }, "http://s", false).meta, "1 episode")
end sub

sub test_home_hero_buttons()
    inProgress = homeInfo(homeTestEpisode(), "http://s", false)
    tkEqual(homeHeroButtons(inProgress), { labels: ["Resume", "From start", "Info", "Mark as watched"], actions: ["resume", "start", "info", "watched"] })
    watched = homeInfo({ id: 5, kind: "movie", title: "Dune", user_state: { watched: true } }, "http://s", false)
    tkEqual(homeHeroButtons(watched), { labels: ["Play", "Info", "Mark as unwatched"], actions: ["start", "info", "unwatched"] })
    show = homeInfo({ id: 9, kind: "show", title: "A show", user_state: {} }, "http://s", false)
    tkEqual(homeHeroButtons(show), { labels: ["Open", "Mark as watched"], actions: ["info", "watched"] })
    album = homeInfo({ id: 7, kind: "album", title: "An album", user_state: {} }, "http://s", false)
    tkEqual(homeHeroButtons(album), { labels: ["Open"], actions: ["info"] })
end sub

sub test_home_says_why_it_is_empty()
    tkEqual(homeEmpty([]).title, "No libraries yet")
    tkEqual(homeEmpty([{ id: 1, scanning: true }]).title, "Scanning your libraries…")
    tkEqual(homeEmpty([{ id: 1, scanning: false }]).title, "Nothing here yet")
    tkEqual(homeEmpty(invalid).title, "Nothing here yet", "the libraries not known yet")
end sub

sub test_home_in_french_and_spanish()
    i18nUse("fr")
    tkEqual(homeInfo({ id: 9, kind: "show", title: "A show", year: 2008, child_count: 5, user_state: {} }, "http://s", false).meta, "2008 · 5 saisons")
    tkEqual(homeInfo({ id: 9, kind: "season", title: "Saison 1", leaf_count: 1, user_state: {} }, "http://s", false).meta, "1 épisode")
    tkEqual(homeHeroButtons(homeInfo(homeTestEpisode(), "http://s", false)).labels, ["Reprendre", "Depuis le début", "Infos", "Marquer comme vu"])
    tkEqual(homeEmpty([]), { title: "Aucune bibliothèque pour l’instant", text: "Demandez au propriétaire du serveur d’ajouter une bibliothèque." })
    titles = []
    for each entry in homeMenu([{ id: 1, name: "Movies", kind: "movies" }], true, false, true)
        titles.Push(entry.title)
    end for
    tkEqual(titles, ["Recherche", "Accueil", "TV en direct", "Movies", "Playlists", "Collections", "En lecture", "Paramètres"], "a library keeps the server's name")
    i18nUse("es")
    titles = []
    for each entry in homeMenu([{ id: 1, name: "Movies", kind: "movies" }], false, false, false)
        titles.Push(entry.title)
    end for
    tkEqual(titles, ["Buscar", "Inicio", "Movies", "Listas", "Colecciones", "Ajustes"])
    tkEqual(homeEmpty([{ id: 1, scanning: true }]).title, "Analizando tus bibliotecas…")
    tkEqual(homeInfo({ id: 9, kind: "show", title: "A show", child_count: 1, user_state: {} }, "http://s", false).meta, "1 temporada")
end sub

sub test_home_menu_follows_the_other_tvs_rail()
    movies = { id: 1, name: "Movies", kind: "movies" }
    music = { id: 3, name: "Music", kind: "music" }
    actions = []
    for each entry in homeMenu([movies, music], true, true, true)
        actions.Push(entry.action)
    end for
    tkEqual(actions, ["search", "home", "discover", "live", "library", "library", "playlists", "collections", "nowPlaying", "settings"])
    actions = []
    for each entry in homeMenu([music], false, false, false)
        actions.Push(entry.action)
    end for
    tkEqual(actions, ["search", "home", "library", "playlists", "settings"], "no Collections without movies or shows")
end sub

sub test_home_menu_icons_as_android_tv()
    tkEqual(homeMenuIcon({ action: "search" }), "search")
    tkEqual(homeMenuIcon({ action: "home" }), "house")
    tkEqual(homeMenuIcon({ action: "live" }), "tv-minimal")
    tkEqual(homeMenuIcon({ action: "library", library: { category: "movies" } }), "clapperboard")
    tkEqual(homeMenuIcon({ action: "library", library: { category: "shows" } }), "tv")
    tkEqual(homeMenuIcon({ action: "library", library: { category: "mixed" } }), "library-big")
    tkEqual(homeMenuIcon({ action: "library", library: { category: "music" } }), "music")
    tkEqual(homeMenuIcon({ action: "library", library: { category: "photos" } }), "film")
    tkEqual(homeMenuIcon({ action: "nowPlaying" }), "audio-lines")
end sub

sub test_home_hero_chips_as_android_tv()
    chips = homeHeroChips({ labels: ["Resume", "From start", "Info", "Mark as watched"], actions: ["resume", "start", "info", "watched"] })
    tkEqual(chips[0], { label: "Resume", icon: "play", width: 0 }, "a pill with its words")
    tkEqual(chips[1], { label: "", icon: "rotate-ccw", name: "From start", width: 0 }, "round, named while focused")
    tkEqual(chips[3].icon, "circle-check")
    tkEqual(homeHeroChips({ labels: ["Play"], actions: ["start"] })[0].icon, "play")
    tkEqual(homeHeroChips({ labels: ["Open"], actions: ["info"] })[0].icon, "arrow-right")
end sub

sub test_home_meta_parts_with_the_context()
    info = { context: "S1 E2 · Pilot", metaParts: [{ text: "2021" }] }
    tkEqual(homeMetaParts(info, true), [{ text: "S1 E2 · Pilot" }, { text: "2021" }])
    tkEqual(homeMetaParts(info, false), [{ text: "2021" }])
    tkEqual(homeMetaParts({ context: "", meta: "2019 · 2 h" }, true), [{ text: "2019 · 2 h" }], "a tile's words until its details come")
end sub
