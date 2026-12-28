' Title pages' rows, people's and collections' pages, and the Options key.

sub test_pages_credits_cast_then_crew_once_each()
    detail = {
        cast: [
            { id: 7, name: "Amy Adams", role: "actor", character: "Louise Banks", photo_url: "/api/people/7/photo?v=1" },
            { id: 8, name: "Jeremy Renner", role: "actor", character: "Ian Donnelly" },
            { id: 7, name: "Amy Adams", role: "actor", character: "Louise (young)" }
        ],
        crew: [
            { id: 9, name: "Denis Villeneuve", role: "director" },
            { id: 9, name: "Denis Villeneuve", role: "writer" },
            { id: 10, name: "Eric Heisserer", role: "writer" },
            { id: 11, name: "Someone", role: "editor" },
            { id: 8, name: "Jeremy Renner", role: "producer" }
        ]
    }
    tiles = pageCredits(detail, "http://nas:7539")
    names = []
    for each tile in tiles
        names.Push(tile.title + ": " + tile.subtitle)
    end for
    tkEqual(names, ["Amy Adams: Louise Banks", "Jeremy Renner: Ian Donnelly, Producer", "Denis Villeneuve: Director, Writer", "Eric Heisserer: Writer"])
    tkEqual(tiles[0].image, "http://nas:7539/api/people/7/photo?v=1&w=220")
    tkEqual(tiles[0].kind, "person")
    tkEqual(tiles[0].itemId, 7)
    tkEqual(tiles[1].image, "", "no photo: the name shows")
end sub

sub test_pages_extras_say_what_they_are()
    detail = { extras: [{ id: 40, kind: "extra", title: "Official Trailer", extra_type: "trailer", duration_ms: 150000, thumb_url: "/api/items/40/images/thumb?v=1", user_state: { position_ms: 0, watched: false } }, { id: 41, kind: "extra", title: "Making of", extra_type: "odd" }] }
    tiles = pageExtras(detail, "http://nas:7539")
    tkEqual(tiles[0].title, "Official Trailer")
    tkEqual(tiles[0].subtitle, "Trailer · 3 min")
    tkEqual(tiles[0].kind, "extra")
    tkTrue(tiles[0].wide)
    tkEqual(tiles[1].subtitle, "Extra")
    rows = pageDetailRows(detail, "http://nas:7539")
    tkEqual(rows.Count(), 1, "no cast: no row for it")
    tkEqual(rows[0].key, "extras")
end sub

sub test_pages_person_has_a_row_per_role()
    person = { id: 7, name: "Amy Adams", photo_url: "/api/people/7/photo?v=1", credits: [
        { item: { id: 99, kind: "show", title: "Sharp Objects", year: 2018 }, roles: [{ role: "actor", character: "Camille", episodes: 8 }, { role: "producer" }] },
        { item: { id: 12, kind: "movie", title: "Arrival", year: 2016, user_state: { position_ms: 0, watched: true } }, roles: [{ role: "actor", character: "Louise Banks" }] },
        { item: { id: 13, kind: "movie", title: "Untitled" }, roles: [{ role: "director" }, { role: "writer" }] },
        { item: { id: 12, kind: "movie", title: "Arrival", year: 2016 }, roles: [{ role: "actor", character: "Louise Banks" }] },
        { item: { id: 5, kind: "collection", title: "Odd" }, roles: [{ role: "actor" }] }
    ] }
    page = pagePerson(person, "http://nas:7539")
    tkEqual(page.name, "Amy Adams")
    tkEqual(page.photo, "http://nas:7539/api/people/7/photo?v=1&w=320", "as wide as it shows, Android TV's 160 dp")
    tkEqual(page.initials, "AA")
    tkEqual(page.line, "2 movies · 1 show in your libraries", "each title once, movies and shows only")
    rows = []
    for each row in page.rows
        captions = []
        for each tile in row.tiles
            captions.Push(tile.title + ": " + tile.subtitle)
        end for
        rows.Push(row.title + " — " + captions.Join(" | "))
    end for
    tkEqual(rows, [
        "Acting — Sharp Objects: 2018 · as Camille (8 episodes) | Arrival: 2016 · as Louise Banks",
        "Directing — Untitled: Director",
        "Writing — Untitled: Writer",
        "Producing — Sharp Objects: 2018 · Producer"
    ])
    tkTrue(page.rows[0].tiles[1].watched)
    tkEqual(page.rows[1].key, "director")
    nobody = pagePerson({ id: 8, name: "Nobody", credits: [] }, "http://nas:7539")
    tkEqual(nobody.line, "")
    tkEqual(nobody.rows, [])
    tkEqual(nobody.photo, "", "no photo: the initials show")
end sub

sub test_pages_roles_in_words()
    tkEqual(pageRoleText([{ role: "actor", character: "Neo" }]), "as Neo")
    tkEqual(pageRoleText([{ role: "actor", episodes: 3 }]), "Guest star (3 episodes)")
    tkEqual(pageRoleText([{ role: "actor", character: "Herself", episodes: 1 }]), "as Herself (1 episode)")
    tkEqual(pageRoleText([{ role: "actor" }]), "Actor")
    tkEqual(pageRoleText([{ role: "creator" }, { role: "editor" }]), "Creator, Crew")
    tkEqual(pageInitials("Idris Vale"), "IV")
    tkEqual(pageInitials("Cher"), "C")
    tkEqual(pageInitials("  ana   de armas "), "AD")
    tkEqual(pageInitials(""), "")
end sub

sub test_pages_collections_and_seasons_as_tiles()
    tile = pageCollectionTile({ id: 3, title: "Dune Collection", item_count: 2 }, "http://nas:7539")
    tkEqual(tile.image, "http://nas:7539/api/collections/3/images/poster?w=220", "the server's picture of it")
    tkEqual(tile.subtitle, "2 titles")
    tkEqual(tile.kind, "collection")
    tkEqual(pageCollectionTile({ id: 4, title: "One", item_count: 1, poster_url: "/api/collections/4/images/poster?v=2" }, "http://nas:7539").image, "http://nas:7539/api/collections/4/images/poster?v=2&w=220")
    seasons = pageSeasonTiles([{ id: 100, kind: "season", index: 1, parent_id: 99, leaf_count: 9 }, { id: 101, kind: "season", index: 0, title: "", leaf_count: 1 }, { id: 5, kind: "episode" }], "http://nas:7539")
    tkEqual(seasons.Count(), 2)
    tkEqual(seasons[0].title, "Season 1")
    tkEqual(seasons[0].subtitle, "9 episodes")
    tkEqual(seasons[0].parentId, 99)
    tkEqual(seasons[1].title, "Specials")
    tkEqual(seasons[1].subtitle, "1 episode")
end sub

' The Collections tab's groups and its Category filter, as the web's
' groupByCategory: by the category the server gives each, Other one of
' them, in the categories' order.
sub test_pages_collections_by_category()
    server = "http://nas:7539"
    collections = [
        { id: 1, title: "Recently Added", item_count: 30, smart_filter: "sort=addedAt:desc", automatic: false, category: { id: 1, key: "highlights", title: "Highlights" } },
        { id: 2, title: "Dune Collection", item_count: 2, smart_filter: invalid, automatic: true, category: { id: 2, key: "box_sets", title: "Box sets" } },
        { id: 3, title: "Favorites", item_count: 5, smart_filter: invalid, automatic: false, category: { id: 3, key: "other", title: "Other" } },
        { id: 6, title: "Kids", item_count: 4, smart_filter: invalid, automatic: false, category: { id: 3, key: "other", title: "Other" } },
        { id: 4, title: "Christmas", item_count: 9, smart_filter: invalid, automatic: false, category: { id: 5, key: invalid, title: "Seasonal" } },
        { id: 5, title: "New one", item_count: 1, smart_filter: invalid, automatic: false, category: { id: 9, key: invalid, title: "Made since" } }
    ]
    tiles = pageCollectionTiles(collections, server)
    tkEqual(tiles[2].categoryId, 3, "Other, as the server sends it")
    tkEqual(pageCollectionTile({ id: 7, title: "Old", category: invalid }, server).categoryId, 0, "none, from a server from before categories")
    tkEqual(tiles[4].categoryTitle, "Seasonal")
    categories = pageCategories({ categories: [{ id: 5, key: invalid, title: "Seasonal", position: 0 }, { id: 1, key: "highlights", title: "Highlights" }, { id: 3, key: "other", title: "Other" }, { id: 2, key: "box_sets", title: "Box sets" }, { id: 6, title: "Unused" }, { id: 0, title: "Odd" }] })
    tkEqual(categories, [{ id: 5, title: "Seasonal" }, { id: 1, title: "Highlights" }, { id: 3, title: "Other" }, { id: 2, title: "Box sets" }, { id: 6, title: "Unused" }])
    tkEqual(pageCategories(invalid), [])
    groups = pageCollectionGroups(tiles, categories, "")
    keys = []
    for each group in groups
        keys.Push(group.key + ":" + group.title + ":" + group.tiles.Count().ToStr())
    end for
    tkEqual(keys, ["5:Seasonal:1", "1:Highlights:1", "3:Other:2", "2:Box sets:1", "9:Made since:1"], "in the categories' order, Other where the list puts it, empty ones left out, one not listed after the rest")
    tkEqual(pageCollectionGroups(tiles, categories, "3")[0].tiles.Count(), 2, "Other alone")
    tkEqual(pageCollectionGroups(tiles, categories, "1")[0].title, "Highlights")
    tkEqual(pageCollectionGroups(tiles, categories, "6"), [], "an empty category")
    tkEqual(pageCollectionGroups([], categories, ""), [])
    keys = []
    for each group in pageCollectionGroups(tiles, [], "")
        keys.Push(group.key)
    end for
    tkEqual(keys, ["1", "2", "3", "5", "9"], "without the list: the collections' own, in the order they come")
    ' A server from before categories: GET /api/collection-categories
    ' answers 404 and collections have none, so they're one group, the
    ' plain grid as before.
    older = pageCollectionTiles([{ id: 1, title: "Dune Collection", item_count: 2 }, { id: 2, title: "Favorites", item_count: 5 }], server)
    groups = pageCollectionGroups(older, [], "")
    tkEqual(groups.Count(), 1, "one group: the grid, no Category chip")
    tkEqual(groups[0].tiles.Count(), 2, "every collection in it")
    tkEqual(pageCollection({ id: 2, title: "Dune", category: { id: 2, key: "box_sets", title: "Box sets" }, items: [] }, server).category, "Box sets")
    tkEqual(pageCollection({ id: 3, title: "Mine", category: { id: 3, key: "other", title: "Other" }, items: [] }, server).category, "", "Other only says it has none: no badge")
    tkEqual(pageCollection({ id: 4, title: "Christmas", category: { id: 5, key: invalid, title: "Seasonal" }, items: [] }, server).category, "Seasonal", "an administrator's category")
    tkEqual(pageCollection({ id: 3, title: "Old", category: invalid, items: [] }, server).category, "", "none from a server from before categories")
end sub

' A Home row of several collections, opened together.
sub test_pages_merged_collection()
    data = {
        title: "Christmas",
        collections: [{ id: 8, library_id: 1 }, { id: 9, library_id: 2 }, { id: 10, library_id: 7 }],
        items: [contentTestMovie(), { id: 99, kind: "show", title: "Holiday Show" }, { id: 98, kind: "show", title: "Another" }]
    }
    page = pageMergedCollection(data, "http://nas:7539")
    tkEqual(page.title, "Christmas")
    tkEqual(page.shown, 3)
    tkEqual(page.movieCount, 1)
    tkEqual(page.showCount, 2)
    tkTrue(page.movies, "its movies play")
    tkEqual(page.category, "")
    tkEqual(page.collections, [{ id: 8, libraryId: 1 }, { id: 9, libraryId: 2 }, { id: 10, libraryId: 7 }])
    libraries = [{ id: 1, name: "Movies", kind: "movies" }, { id: 2, name: "TV Shows", kind: "shows" }]
    tkEqual(pageMergedFacts(page, libraries), "1 movie · 2 shows · Movies · TV Shows", "a library it can't see is left out")
    tkEqual(pageMergedFacts(page, invalid), "1 movie · 2 shows", "the libraries not known yet")
    tkEqual(pageMergedLibraries(page, libraries), [{ id: 8, name: "Movies" }, { id: 9, name: "TV Shows" }])
    tkEqual(pageMergedButtons(page, libraries), [{ id: 8, name: "Movies" }, { id: 9, name: "TV Shows" }], "a button for each library's own")
    tkEqual(pageMergedButtons(page, invalid), [], "none until the libraries are known")
    ' The other library's collection had nothing this profile may see: the
    ' one left is the page itself.
    alone = pageMergedCollection({ title: "Christmas", collections: [{ id: 8, library_id: 1 }], items: [contentTestMovie()] }, "http://nas:7539")
    tkEqual(pageMergedFacts(alone, libraries), "1 movie · Movies", "its library is still said")
    tkEqual(pageMergedButtons(alone, libraries), [], "no Movies only")
end sub

sub test_pages_collection_of_movies_plays_them_in_order()
    detail = {
        id: 3, library_id: 1, title: "Dune Collection", summary: "Both parts.", automatic: true, sort: "release", smart_filter: invalid, item_count: 2,
        poster_url: "/api/collections/3/images/poster?v=1", backdrop_url: "",
        items: [
            { id: 12, kind: "movie", title: "Dune", year: 2021, duration_ms: 9000000, user_state: { position_ms: 600000, watched: false } },
            { id: 13, kind: "movie", title: "Dune: Part Two", year: 2024, duration_ms: 9900000, backdrop_url: "/api/items/13/images/backdrop?v=1" },
            { id: 5, kind: "collection", title: "Odd" }
        ]
    }
    page = pageCollection(detail, "http://nas:7539")
    tkEqual(page.title, "Dune Collection")
    tkEqual(page.summary, "Both parts.")
    tkTrue(page.automatic, "from TMDB")
    tkFalse(page.smart)
    tkEqual(page.count, 2)
    tkEqual(page.libraryId, 1)
    tkEqual(page.notes, ["By release date"])
    tkEqual(page.backdrop, "http://nas:7539/api/collections/3/images/backdrop?w=640", "the server's picture of it")
    tkTrue(page.movies)
    tkEqual(page.shown, 2, "titles this version shows")
    tkEqual(page.tiles[1].title, "Dune: Part Two")
    tkEqual(page.queue.Count(), 2)
    tkEqual(page.queue[0].itemId, 12)
    tkEqual(page.queue[0].startMs, 600000, "from where it was left")
    tkEqual(page.queue[1].itemId, 13)
    tkEqual(page.shows, [])
    tkEqual(pageCollectionFacts(page, { name: "Movies", category: "movies" }), "2 movies · Movies · By release date")
    tkEqual(pageCollectionFacts(page, { name: "Documentaries", category: "mixed" }), "2 titles · Documentaries · By release date", "of a mixed library")
    tkEqual(pageCollectionFacts(page, invalid), "2 titles · By release date", "the libraries not known yet")
end sub

sub test_pages_collection_of_shows_plays_their_next_episodes()
    detail = {
        id: 4, library_id: 2, title: "Prestige drama", summary: invalid, automatic: false, sort: "custom", smart_filter: "type=2&genre=Drama&unwatched=1&sort=year%3Adesc", item_count: 2,
        backdrop_url: "/api/collections/4/images/backdrop?v=7",
        items: [{ id: 99, kind: "show", title: "Severance" }, { id: 98, kind: "show", title: "Succession" }]
    }
    page = pageCollection(detail, "http://nas:7539")
    tkFalse(page.movies)
    tkTrue(page.smart)
    tkEqual(page.summary, "")
    tkEqual(page.queue, [], "shows play their next episode")
    tkEqual(page.shows, [99, 98])
    tkEqual(page.notes, ["Genre: Drama", "Unwatched", "Newest first"], "what its filter keeps, not its order")
    tkEqual(page.backdrop, "http://nas:7539/api/collections/4/images/backdrop?v=7&w=640")
    tkEqual(pageCollectionFacts(page, { name: "TV Shows", category: "shows" }), "2 shows · TV Shows · Genre: Drama · Unwatched · Newest first")
    empty = pageCollection({ id: 6, title: "Empty", sort: "title", item_count: 0, items: [] }, "http://nas:7539")
    tkEqual(empty.shown, 0)
    tkEqual(pageCollectionFacts(empty, { name: "Movies", category: "movies" }), "0 movies · Movies · By title")
end sub

sub test_pages_smart_filters_in_words()
    tkEqual(pageFilterNotes("type=1&genre=Comedy&unwatched=1&sort=year%3Adesc"), ["Genre: Comedy", "Unwatched", "Newest first"])
    tkEqual(pageFilterNotes("year%3E%3E=2019&sort=movie.addedAt:desc&includeGuids=1&limit=20"), ["After 2019", "Recently added first", "At most 20"])
    tkEqual(pageFilterNotes("genre=Drama&year=1999&resolution=4k&dynamicRange=dolby_vision&unwatched=1"), ["Genre: Drama", "From 1999", "4K", "Dolby Vision", "Unwatched"], "a library's quality filters by their labels")
    tkEqual(pageFilterNotes("dynamicRange=hdr&resolution=sd"), ["Any HDR", "SD"])
    tkEqual(pageFilterNotes("resolution=8k&mediaHeight=2160"), ["resolution: 8k", "mediaHeight: 2160"], "what this version can't name, as it is")
    tkEqual(pageFilterNotes("genre=Science+Fiction&year%3C%3C=2000&decade=1980&unwatched=0&inProgress=1&contentRating=PG-13&studio=A24&label=Kids"), ["Genre: Science Fiction", "Before 2000", "The 1980s", "Watched", "In progress", "Rated PG-13", "Studio: A24", "Label: Kids"])
    tkEqual(pageFilterNotes("&&sort=titleSort"), ["By title"], "empty parts left out")
    tkEqual(pageFilterOrder("titleSort:desc,year"), "By title, Z to A", "the first field counts")
    tkEqual(pageFilterOrder("lastViewedAt"), "Least recently played first")
    tkEqual(pageFilterOrder("mediaHeight:desc"), "Sorted by mediaHeight")
    tkEqual(pageCollectionOrder("title"), "By title")
    tkEqual(pageCollectionOrder("custom"), "Custom order")
    tkEqual(pageCollectionOrder(invalid), "")
end sub

sub test_pages_tile_options_by_kind()
    labels = function(options as object) as object
        out = []
        for each option in options
            out.Push(option.label)
        end for
        return out
    end function
    tkEqual(labels(pageTileOptions({ kind: "movie", itemId: 12, watched: false }, false, false)), ["Mark as watched", "Add to My List", "Add to playlist"])
    tkEqual(labels(pageTileOptions({ kind: "movie", itemId: 12, watched: true }, true, true)), ["Mark as unwatched", "Remove from My List", "Add to playlist", "Remove from Continue Watching"])
    tkEqual(labels(pageTileOptions({ kind: "show", itemId: 99 }, false, invalid)), ["Mark as watched", "Add to playlist"], "My List not known")
    tkEqual(labels(pageTileOptions({ kind: "episode", itemId: 101, grandparentId: 99 }, true, false)), ["Mark as watched", "Add to playlist", "Remove from Continue Watching", "Go to show"])
    tkEqual(labels(pageTileOptions({ kind: "episode", itemId: 101, parentId: 100, grandparentId: 99 }, false, invalid)), ["Mark as watched", "Add to playlist", "Go to show", "Go to season"])
    tkEqual(pageTileOptions({ kind: "person", itemId: 7 }, false, false).Count(), 0)
    tkEqual(labels(pageTileOptions({ kind: "album", itemId: 5 }, false, false)), ["Add to playlist"], "music: playlists only")
end sub

sub test_pages_playlists()
    road = { id: 1, title: "Road trip", kind: "video", item_count: 12, duration_ms: 12000000, artwork: ["/api/items/12/images/poster?v=1"], smart_filter: invalid }
    songs = { id: 2, title: "Songs", kind: "audio", item_count: 1, duration_ms: 200000, artwork: [], smart_filter: invalid }
    smart = { id: 3, title: "Unwatched dramas", kind: "video", item_count: 40, duration_ms: 0, artwork: [], smart_filter: "genre=Drama&unwatched=1" }
    tile = pagePlaylistTile(road, "http://nas:7539")
    tkEqual(tile.subtitle, "12 titles · 3 h 20 min")
    tkEqual(tile.image, "http://nas:7539/api/items/12/images/poster?v=1&w=260", "its first entry's picture, at a square cover's width")
    tkEqual(tile.square, true, "a square cover, as the other apps draw a playlist")
    tkEqual(tile.kind, "playlist")
    tkEqual(pagePlaylistLine(songs), "1 track · 3 min")
    tkEqual(pagePlaylistLine(smart), "Smart · 40 titles")
    tkEqual(pagePlaylistChoices([road, songs, smart], "video"), [{ id: 1, title: "Road trip" }], "the kind's own, not smart ones")
    tkEqual(pagePlaylistKind("album"), "audio")
    tkEqual(pagePlaylistKind("show"), "video")
    entries = [{ entry_id: 5, item: contentTestMovie() }, { entry_id: 6, item: contentTestEpisode() }]
    rows = pagePlaylistEntries(entries, "http://nas:7539")
    tkEqual(rows[0].entryId, 5)
    tkEqual(rows[0].subtitle, "2016 · 1 h 46 min left")
    tkEqual(rows[1].subtitle, "S1 E1 · Good News About Hell · 55 min · Watched")
    queue = pagePlaylistQueue(entries, "http://nas:7539")
    tkEqual(queue[0].title, "Arrival")
    tkEqual(queue[0].line, "2016", "a movie's year")
    tkEqual(queue[0].startMs, 600000)
    tkEqual(queue[1].line, "S1 E1 · Good News About Hell")
    tkEqual(pageQueueFrom(queue, 1, false).Count(), 1, "from the entry chosen")
    shuffled = pageQueueFrom(queue, 1, true)
    tkEqual(shuffled.Count(), 2, "shuffled: every entry")
    moved = pagePlaylistReordered(queue, rows, [rows[1], rows[0]])
    tkEqual(moved[0].title, queue[1].title, "Play from an entry moved plays it")
    tkEqual(moved[1].title, "Arrival")
    tkEqual(pagePlaylistReordered(queue, rows, [rows[1]]), queue, "rows that don't match: as it was")
    tkEqual(pagePlaylistRefusal({ status: 403, message: "not allowed" }), "This sign-in can't change playlists: sign out in Settings and sign in again to allow it.")
end sub

sub test_pages_watch_history()
    now = 1800000000
    tkEqual(pageRelativeTime(now - 30, now), "now")
    tkEqual(pageRelativeTime(now - 720, now), "12 min ago")
    tkEqual(pageRelativeTime(now - 3600, now), "1 hour ago")
    tkEqual(pageRelativeTime(now - 7300, now), "2 hours ago")
    tkEqual(pageRelativeTime(now - 90000, now), "yesterday")
    tkEqual(pageRelativeTime(now - 86400 * 5, now), "5 days ago")
    tkEqual(pageRelativeTime(1772582400, now), "Mar 4, 2026")
    rows = pageHistoryRows([{ id: 9, viewed_at: now - 7300, device: "Roku Ultra", item: contentTestEpisode() }, { id: 10, viewed_at: now, item: { id: 7, kind: "person" } }], "http://nas:7539", now)
    tkEqual(rows.Count(), 1, "kinds this version shows")
    tkEqual(rows[0].title, "Severance")
    tkEqual(rows[0].subtitle, "S1 E1 · Good News About Hell · 2 hours ago · Roku Ultra")
    tkEqual(rows[0].historyId, 9)
end sub

sub test_pages_in_french()
    i18nUse("fr")
    detail = { cast: [{ id: 8, name: "Jeremy Renner", role: "actor", character: "Ian Donnelly" }], crew: [{ id: 9, name: "Denis Villeneuve", role: "director" }, { id: 9, name: "Denis Villeneuve", role: "writer" }, { id: 9, name: "Denis Villeneuve", role: "writer" }, { id: 8, name: "Jeremy Renner", role: "producer" }] }
    names = []
    for each tile in pageCredits(detail, "http://nas:7539")
        names.Push(tile.title + ": " + tile.subtitle)
    end for
    tkEqual(names, ["Jeremy Renner: Ian Donnelly, Production", "Denis Villeneuve: Réalisation, Scénario"], "a role credited twice said once")
    tkEqual(pageDetailRows(detail, "http://nas:7539")[0].title, "Distribution et équipe")
    person = { id: 7, name: "Amy Adams", credits: [
        { item: { id: 99, kind: "show", title: "Sharp Objects", year: 2018 }, roles: [{ role: "actor", character: "Camille", episodes: 8 }, { role: "producer" }] },
        { item: { id: 12, kind: "movie", title: "Arrival", year: 2016 }, roles: [{ role: "actor", episodes: 1 }] },
        { item: { id: 13, kind: "movie", title: "Untitled" }, roles: [{ role: "director" }] }
    ] }
    page = pagePerson(person, "http://nas:7539")
    tkEqual(page.line, "2 films · 1 série dans vos bibliothèques")
    rows = []
    for each row in page.rows
        captions = []
        for each tile in row.tiles
            captions.Push(tile.subtitle)
        end for
        rows.Push(row.title + " — " + captions.Join(" | "))
    end for
    tkEqual(rows, ["Interprétation — 2018 · Camille (8 épisodes) | 2016 · Apparition (1 épisode)", "Réalisation — Réalisation", "Production — 2018 · Production"])
    seasons = pageSeasonTiles([{ id: 100, kind: "season", index: 1, leaf_count: 9 }, { id: 101, kind: "season", index: 2, leaf_count: 1 }], "http://nas:7539")
    tkEqual(seasons[0].subtitle, "9 épisodes")
    tkEqual(seasons[1].subtitle, "1 épisode")
    collection = pageCollection({ id: 3, title: "Dune", sort: "release", item_count: 2, items: [] }, "http://nas:7539")
    tkEqual(pageCollectionFacts(collection, { name: "Films", category: "movies" }), "2 films · Films · Par date de sortie")
    tkEqual(t("browse.collections.allCategories"), "Toutes les catégories")
    tkEqual(t("titles.collection.onlyLibrary", { library: "Films" }), "Films uniquement")
    nb = Chr(160)
    tkEqual(pageFilterNotes("type=1&genre=Drame&unwatched=1&sort=year%3Adesc&limit=20"), ["Genre" + nb + ": Drame", "Non vu", "Les plus récents d’abord", "20 au maximum"])
    tkEqual(pageFilterNotes("year%3E%3E=2019&decade=1980&contentRating=PG-13&inProgress=0&mediaHeight=2160"), ["Après 2019", "Années 1980", "Classification" + nb + ": PG-13", "Pas en cours", "mediaHeight" + nb + ": 2160"])
    tkEqual(pageFilterOrder("mediaHeight:desc"), "Trié par mediaHeight")
    tkEqual(pageRelativeTime(1800000000 - 720, 1800000000), "il y a 12 min")
    tkEqual(pageRelativeTime(1772582400, 1800000000), "4 mars 2026")
    tkEqual(pagePlaylistRefusal({ status: 403, message: "not allowed" }), "Cette connexion ne permet pas de modifier les playlists" + nb + ": déconnectez-vous dans Paramètres et reconnectez-vous pour l’autoriser.")
end sub

sub test_pages_in_spanish()
    i18nUse("es")
    labels = []
    for each option in pageTileOptions({ kind: "episode", itemId: 101, parentId: 100, grandparentId: 99, watched: true }, true, invalid)
        labels.Push(option.label)
    end for
    tkEqual(labels, ["Marcar como no visto", "Añadir a una lista", "Quitar de Seguir viendo", "Ir a la serie", "Ir a la temporada"])
    tkEqual(pageTileOptions({ kind: "movie", itemId: 12, watched: false }, false, true)[1].label, "Quitar de Mi lista")
    extras = pageExtras({ extras: [{ id: 40, kind: "extra", title: "Official Trailer", extra_type: "trailer", duration_ms: 150000 }, { id: 41, kind: "extra", title: "Making of", extra_type: "behind_the_scenes" }] }, "http://nas:7539")
    tkEqual(extras[0].subtitle, "Tráiler · 3 min")
    tkEqual(extras[1].subtitle, "Detrás de cámaras")
    tkEqual(pageCollectionTile({ id: 3, title: "Dune", item_count: 2 }, "http://nas:7539").subtitle, "2 títulos")
    tkEqual(t("browse.collections.category"), "Categoría")
    tkEqual(t("titles.collection.onlyLibrary", { library: "Películas" }), "Solo Películas")
    tkEqual(pagePlaylistLine({ kind: "video", item_count: 12, duration_ms: 12000000, smart_filter: invalid }), "12 títulos · 3 h 20 min")
    tkEqual(pagePlaylistLine({ kind: "audio", item_count: 1, duration_ms: 200000, smart_filter: invalid }), "1 pista · 3 min")
    tkEqual(pagePlaylistLine({ kind: "video", item_count: 40, duration_ms: 0, smart_filter: "genre=Drama" }), "Inteligente · 40 títulos")
    ' Under its cover, short.
    tkEqual(pagePlaylistLine({ kind: "video", item_count: 3, duration_ms: 9300000, smart_filter: invalid }, true), "3 títulos · 2 h 35")
    rows = pagePlaylistEntries([{ entry_id: 6, item: contentTestEpisode() }], "http://nas:7539")
    tkEqual(rows[0].subtitle, "T1 E1 · Good News About Hell · 55 min · Visto")
    tkEqual(pageRoleText([{ role: "actor", character: "Neo" }, { role: "editor", episodes: 2 }]), "como Neo, Equipo técnico (2 episodios)")
    tkEqual(pageFilterNotes("unwatched=0&year=1999&sort=titleSort:desc"), ["Visto", "Año: 1999", "Por título, de la Z a la A"])
end sub

' The words a kind or a field picks: each language has every one.
sub test_pages_words_picked_by_kind_are_in_every_language()
    for each language in i18nLanguages()
        i18nUse(language)
        words = []
        for each kind in ["trailer", "featurette", "behind_the_scenes", "deleted_scene", "interview", "scene", "short", "odd"]
            words.Push(pageExtraLabel(kind))
        end for
        for each role in ["creator", "director", "writer", "producer"]
            words.Push(pageRoleLabel(role))
        end for
        for each sort in ["release", "title", "custom"]
            words.Push(pageCollectionOrder(sort))
        end for
        for each field in ["titleSort", "year", "originallyAvailableAt", "addedAt", "rating", "audienceRating", "userRating", "lastViewedAt", "duration", "viewCount"]
            words.Push(pageFilterOrder(field))
            words.Push(pageFilterOrder(field + ":desc"))
        end for
        words.Append(pageFilterNotes("genre=a&label=b&studio=c&contentRating=d&year=1&year%3E%3E=2&year%3C%3C=3&decade=1980&limit=4&unwatched=1&unwatched=0&inProgress=1&inProgress=0&odd=5"))
        roles = []
        for each role in ["actor", "director", "creator", "writer", "producer"]
            roles.Push({ role: role })
        end for
        for each row in pagePerson({ id: 1, name: "A", credits: [{ item: { id: 2, kind: "movie", title: "B" }, roles: roles }] }, "http://nas:7539").rows
            words.Push(row.title)
        end for
        tkEqual(words.Count(), 54, language)
        for each word in words
            tkTrue(word <> "" and Left(word, 7) <> "titles.", language + ": " + word)
        end for
    end for
end sub

sub test_pages_actions_ask_the_server()
    tkEqual(pageActionRequest("watched", 12), { method: "POST", path: "/api/items/12/watched" })
    tkEqual(pageActionRequest("unwatched", 12), { method: "POST", path: "/api/items/12/unwatched" })
    tkEqual(pageActionRequest("listAdd", 12), { method: "PUT", path: "/api/watchlist/12" })
    tkEqual(pageActionRequest("listRemove", 12), { method: "DELETE", path: "/api/watchlist/12" })
    tkEqual(pageActionRequest("hide", 101), { method: "DELETE", path: "/api/continue-watching/101" })
    tkInvalid(pageActionRequest("show", 101))
end sub

sub test_pages_my_list_as_home_saw_it()
    tkInvalid(pageInList(invalid, 12), "not known yet")
    tkTrue(pageInList([5, 12], 12))
    tkFalse(pageInList([5], 12))
    tkEqual(pageListWith([5, 12], 12, false), [5])
    tkEqual(pageListWith([5], 12, true), [12, 5], "added first, as the server lists it")
end sub
