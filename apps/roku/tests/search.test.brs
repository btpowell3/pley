' Search's rows by kind and its recent searches.

sub test_search_rows_by_kind_in_order()
    data = {
        items: [
            contentTestEpisode(),
            contentTestMovie(),
            { id: 5, kind: "album", title: "Blue", parent_title: "The Fixtures" },
            { id: 6, kind: "extra", title: "Trailer" },
            { id: 7, kind: "show", title: "Severance", year: 2022 },
            "not an item"
        ],
        people: [{ id: 9, name: "Ada Lovelace", photo_url: "/api/people/9/photo?v=1" }, { id: 0, name: "No id" }],
        channels: [liveSample()[0]]
    }
    rows = searchRows(data, contentTestServer(), 1500, true)
    keys = []
    for each row in rows
        keys.Push(row.key)
    end for
    tkEqual(keys, ["episode", "movie", "album", "show", "channel", "person"], "the server's order; extras left out")
    tkEqual(rows[1].tiles[0].title, "Arrival")
    tkFalse(rows[1].wide)
    tkTrue(rows[0].wide, "episodes are wide")
    tkTrue(rows[0].tiles[0].wide)
    tkEqual(rows[0].tiles[0].subtitle, "S1 E1 · Good News About Hell")
    tkTrue(rows[2].square, "music is square")
    tkEqual(rows[4].title, "Live TV")
    tkEqual(rows[4].tiles[0].liveId, 1, "liveId: Roku OS 16's ContentNode has a channelId of its own")
    tkEqual(rows[4].tiles[0].line, "Morning Briefing", "what's on")
    tkEqual(rows[5].title, "People")
    tkEqual(rows[5].tiles.Count(), 1)
    tkEqual(rows[5].tiles[0].kind, "person")
    tkEqual(searchRows(invalid, contentTestServer(), 0, true), [])
end sub

sub test_search_rows_come_in_the_servers_order()
    data = {
        items: [
            { id: 1, kind: "episode", title: "Doctor Who" },
            { id: 2, kind: "show", title: "Doctor Who" },
            { id: 3, kind: "movie", title: "Doctor Who" },
            { id: 4, kind: "show", title: "Doctor Who" }
        ],
        people: [{ id: 9, name: "Ada Lovelace" }],
        channels: []
    }
    rows = searchRows(data, contentTestServer(), 0, true)
    keys = []
    for each row in rows
        keys.Push(row.key)
    end for
    tkEqual(keys, ["episode", "show", "movie", "person"], "each kind where the server first lists it; people after")
    tkEqual(rows[1].title, "Shows")
    tkEqual(rows[1].tiles.Count(), 2)
    tkEqual(rows[1].tiles[0].itemId, 2, "within a row, the server's order")
    tkEqual(rows[1].tiles[1].itemId, 4)
end sub

sub test_search_rows_in_french_and_spanish()
    i18nUse("fr")
    titles = []
    for each group in searchGroups()
        titles.Push(group.title)
    end for
    tkEqual(titles, ["Films", "Séries", "Saisons", "Épisodes", "Artistes", "Albums", "Titres", "TV en direct", "Personnes"])
    i18nUse("es")
    rows = searchRows({ items: [contentTestMovie(), contentTestEpisode()], people: [], channels: [] }, contentTestServer(), 0, false)
    tkEqual(rows[0].title, "Películas")
    tkEqual(rows[1].title, "Episodios")
    tkEqual(rows[1].tiles[0].subtitle, "T1 E1 · Good News About Hell")
end sub

sub test_search_asks_for_and_keeps_every_result()
    tkEqual(searchPath("star wars"), "/api/search?limit=200&q=star%20wars", "the most the server gives of each kind")
    items = []
    people = []
    for i = 1 to 150
        items.Push({ id: i, kind: "movie", title: "Movie " + i.ToStr() })
        people.Push({ id: i, name: "Person " + i.ToStr() })
    end for
    rows = searchRows({ items: items, people: people, channels: [] }, contentTestServer(), 0, true)
    tkEqual(rows.Count(), 2)
    tkEqual(rows[0].tiles.Count(), 150, "every title")
    tkEqual(rows[1].tiles.Count(), 150, "every person, where the server stopped at 12")
end sub

sub test_search_row_sizes()
    tkEqual(searchRowSize("movie"), { size: [196, 370], height: 430 })
    tkEqual(searchRowSize("person"), { size: [196, 300], height: 360 }, "people, circles")
    tkEqual(searchRowSize("channel"), { size: [244, 270], height: 330 }, "a card and a Tile's room around it")
    tkEqual(searchRowSize("episode"), { size: [300, 250], height: 310 })
    tkEqual(searchRowSize("track"), { size: [196, 280], height: 340 })
end sub

sub test_search_remembers_the_last_ten()
    recent = searchRemember([], "  dune ")
    tkEqual(recent, ["dune"])
    recent = searchRemember(recent, "Arrival")
    tkEqual(recent, ["Arrival", "dune"], "newest first")
    recent = searchRemember(recent, "Dune")
    tkEqual(recent, ["Dune", "Arrival"], "again: to the top, once, as last typed")
    tkEqual(searchRemember(recent, "   "), recent, "nothing typed")
    for i = 1 to 12
        recent = searchRemember(recent, "query " + i.ToStr())
    end for
    tkEqual(recent.Count(), 10)
    tkEqual(recent[0], "query 12")
    tkEqual(recent[9], "query 3")
end sub

sub test_search_recent_kept_per_server_and_profile()
    section = CreateObject("roRegistrySection", "searchesTest")
    key = searchRecentKey("http://nas:7539", 4)
    tkEqual(key, "http://nas:7539|4")
    section.Delete(key)
    tkEqual(searchRecentLoad(section, key), [])
    searchRecentSave(section, key, ["Dune", "Arrival"])
    tkEqual(searchRecentLoad(section, key), ["Dune", "Arrival"])
    section.Write(key, "[""ok"", 3, """", ""fine""]")
    tkEqual(searchRecentLoad(section, key), ["ok", "fine"], "only words")
    section.Write(key, "not json")
    tkEqual(searchRecentLoad(section, key), [])
    searchRecentSave(section, key, [])
    tkFalse(section.Exists(key), "cleared")
end sub
