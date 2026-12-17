' A library's tabs, sort and filters, and how they are kept.

sub test_library_tabs_by_kind()
    tkEqual(libTabs("movies"), ["recommended", "library", "collections"])
    tkEqual(libTabs("music"), ["recommended", "library"], "music has no collections")
    tkEqual(libTabLabel("recommended"), "Recommended")
    tkEqual(libTabLabel("library"), "Library")
end sub

sub test_library_sorts_by_kind()
    ids = function(sorts as object) as object
        out = []
        for each sort in sorts
            out.Push(sort.id)
        end for
        return out
    end function
    tkEqual(ids(libSorts("movies")), ["title", "year", "added", "rating", "user_rating", "release", "duration", "last_played", "bitrate"])
    tkEqual(ids(libSorts("shows")), ["title", "year", "added", "rating", "user_rating", "release", "last_played", "bitrate"], "shows: no duration")
    tkEqual(ids(libSorts("music")), ["title", "added", "user_rating", "last_played"])
    tkEqual(ids(libSorts("music", "")), ["title", "added", "user_rating", "last_played"], "a music library's artists")
    tkEqual(ids(libSorts("music", "albums")), ["title", "year", "added", "user_rating", "last_played"], "its albums, by year too")
    tkEqual(ids(libSorts("movies", "albums")), ids(libSorts("movies")), "only music lists albums")
    tkEqual(libDefaultOrder("title"), "asc")
    tkEqual(libDefaultOrder("added"), "desc")
    tkEqual(libSortChip("title", "asc"), { label: "Title", icon: "arrow-up-narrow-wide", iconAfter: true, width: 0 })
    tkEqual(libSortChip("year", "desc").icon, "arrow-down-wide-narrow")
end sub

sub test_library_music_lists_artists_or_albums()
    tkEqual(libLists("music"), ["", "albums"])
    tkEqual(libLists("movies"), [], "the rest list their own titles")
    tkEqual(libLists("shows"), [])
    tkEqual(libListChips("music", ""), [{ label: "Artists", selected: true, width: 0, icon: "check" }, { label: "Albums", selected: false, width: 0 }], "before the sort, the one shown selected, with a check")
    tkEqual(libListChips("music", "albums")[1].selected, true)
    tkEqual(libListChips("music", "albums")[1].icon, "check")
    tkEqual(libListChips("movies", ""), [], "no chips")
    view = libDefaultView()
    tkEqual(view.list, "", "the library's own titles: a music library's artists")
    tkEqual(libQuery(view, 0, 70), { sort: "title", order: "asc", offset: 0, limit: 70 }, "no kind for the artists")
    view.tab = "library"
    view.sort = "added"
    view.order = "desc"
    view.genre = "Jazz"
    libChooseList(view, "albums")
    tkEqual(view, { tab: "library", list: "albums", sort: "title", order: "asc", watched: "", genre: "Jazz", year: 0, resolution: "", dynamic_range: "" }, "the albums by title, A to Z; the filters stay")
    tkEqual(libQuery(view, 70, 70), { kind: "album", sort: "title", order: "asc", offset: 70, limit: 70, genre: "Jazz" }, "kind=album")
    view.sort = "year"
    view.order = "desc"
    libChooseList(view, "")
    tkEqual(view.list, "")
    tkEqual(view.sort, "title", "back to the artists, by title too")
    tkEqual(view.order, "asc")
    tkEqual(libListedCount(12, "music", ""), "12 artists")
    tkEqual(libListedCount(8, "music", "albums"), "8 albums", "the albums as listed")
    tkEqual(libListedCount(1, "music", "albums"), "1 album")
    tkEqual(libListedCount(3, "movies", ""), "3 movies")
end sub

sub test_library_query_and_filters()
    view = libDefaultView()
    tkEqual(libQuery(view, 0, 70), { sort: "title", order: "asc", offset: 0, limit: 70 })
    tkEqual(libFilterLabel(view), "All titles")
    tkFalse(libFiltered(view))
    view.watched = "false"
    view.genre = "Comedy"
    view.year = 1999
    tkEqual(libQuery(view, 70, 70), { sort: "title", order: "asc", offset: 70, limit: 70, watched: "false", genre: "Comedy", year: 1999 })
    tkEqual(libFilterLabel(view), "Unwatched, Comedy, 1999")
    tkTrue(libFiltered(view))
    view.resolution = "4k"
    view.dynamic_range = "dolby_vision"
    tkEqual(libQuery(view, 0, 70), { sort: "title", order: "asc", offset: 0, limit: 70, watched: "false", genre: "Comedy", year: 1999, resolution: "4k", dynamic_range: "dolby_vision" })
    tkEqual(libFilterLabel(view), "Unwatched, Comedy, 1999, 4K, Dolby Vision", "labels, never tokens")
    libClearFilters(view)
    tkEqual(view, libDefaultView(), "Clear filters clears them all")
    view.dynamic_range = "hdr"
    tkTrue(libFiltered(view), "a dynamic range alone filters")
    tkEqual(libQuery(view, 0, 70), { sort: "title", order: "asc", offset: 0, limit: 70, dynamic_range: "hdr" })
    tkEqual(libFilterLabel(view), "Any HDR")
    view.dynamic_range = ""
    view.resolution = "sd"
    tkTrue(libFiltered(view), "a resolution alone filters")
    tkEqual(libFilterLabel(view), "SD")
end sub

sub test_library_posters_badged_only_where_it_says_something()
    view = libDefaultView()
    tkFalse(libShowsBadges(view), "by title, nothing filtered")
    view.watched = "false"
    view.genre = "Drama"
    view.year = 1999
    view.sort = "added"
    tkFalse(libShowsBadges(view), "other sorts and filters")
    view.sort = "bitrate"
    tkTrue(libShowsBadges(view), "sorted by bitrate")
    view.order = "asc"
    tkTrue(libShowsBadges(view), "either way")
    view.sort = "title"
    view.resolution = "1080"
    tkTrue(libShowsBadges(view), "filtered by resolution")
    view.resolution = ""
    view.dynamic_range = "sdr"
    tkTrue(libShowsBadges(view), "filtered by dynamic range")
end sub

sub test_library_filters_the_server_offers()
    filters = libFilters(ParseJson("{""genres"":[""Drama"","""",3],""years"":[2022,0,""x""],""resolutions"":[""4k"",""1080"",""8k"",7],""dynamic_ranges"":[""hdr"",""dolby_vision"",""sdr""]}"))
    tkEqual(filters, { genres: ["Drama"], years: [2022], resolutions: ["4k", "1080"], dynamicRanges: ["hdr", "dolby_vision", "sdr"] }, "tokens this version can't name left out")
    older = libFilters(ParseJson("{""genres"":[""Drama""],""years"":[2022]}"))
    tkEqual(older.resolutions, [], "an older server sends neither")
    tkEqual(older.dynamicRanges, [])
    tkEqual(libFilters(invalid), { genres: [], years: [], resolutions: [], dynamicRanges: [] })
end sub

sub test_library_filter_panel_rows()
    actions = function(rows as object) as object
        out = []
        for each row in rows
            out.Push(row.action)
        end for
        return out
    end function
    view = libDefaultView()
    offered = { genres: ["Drama"], years: [2022], resolutions: ["4k", "1080"], dynamicRanges: ["hdr", "dolby_vision", "sdr"] }
    none = { genres: ["Drama"], years: [2022], resolutions: [], dynamicRanges: [] }
    tkEqual(actions(libFilterRows(view, "movies", invalid)), ["watched", "genre", "year"], "until the server says")
    tkEqual(actions(libFilterRows(view, "movies", none)), ["watched", "genre", "year"], "a library whose titles are all alike")
    rows = libFilterRows(view, "shows", offered)
    tkEqual(actions(rows), ["watched", "genre", "year", "resolution", "dynamic_range"])
    tkEqual([rows[0].title, rows[0].value, rows[0].opens], ["Show", "All titles", true], "a filter's row names what it keeps, and opens its list")
    tkEqual([rows[3].title, rows[3].value], ["Resolution", "All resolutions"])
    tkEqual([rows[4].title, rows[4].value], ["Dynamic range", "All dynamic ranges"])
    tkEqual(actions(libFilterRows(view, "music", offered)), ["watched", "genre", "year"], "never for music")
    view.resolution = "4k"
    rows = libFilterRows(view, "movies", none)
    tkEqual(actions(rows), ["watched", "genre", "year", "resolution", "clear", "save"], "a chosen one stays, to be changed or cleared")
    tkEqual(rows[3].value, "4K")
    view.resolution = ""
    view.dynamic_range = "dolby_vision"
    view.genre = "Drama"
    rows = libFilterRows(view, "movies", offered)
    tkEqual(actions(rows), ["watched", "genre", "year", "resolution", "dynamic_range", "clear", "save"])
    tkEqual([rows[1].title, rows[1].value], ["Genre", "Drama"])
    tkEqual(rows[4].value, "Dolby Vision")
    tkEqual(rows[5].DoesExist("opens"), false, "Clear filters acts at once")
end sub

sub test_library_quality_filter_choices()
    choices = libQualityChoices(fmtResolutions(), ["4k", "1080", "sd"], "", "All resolutions")
    tkEqual(choices, { labels: ["All resolutions", "4K", "1080p", "SD"], values: ["", "4k", "1080", "sd"], current: 0 }, "the server's, in its order")
    tkEqual(libQualityChoices(fmtResolutions(), ["4k", "1080", "sd"], "1080", "All resolutions").current, 2)
    choices = libQualityChoices(fmtDynamicRanges(), ["hdr", "dolby_vision", "sdr"], "hdr10", "All dynamic ranges")
    tkEqual(choices.labels, ["All dynamic ranges", "Any HDR", "Dolby Vision", "SDR", "HDR"], "the one chosen, no longer offered, still there")
    tkEqual(choices.current, 4)
    tkEqual(libQualityChoices(fmtDynamicRanges(), [], "hlg", "All dynamic ranges"), { labels: ["All dynamic ranges", "HLG"], values: ["", "hlg"], current: 1 })
end sub

sub test_library_views_kept_and_checked()
    section = CreateObject("roRegistrySection", "libraryViewsTest")
    key = libViewKey("http://nas:7539", 4, 2)
    tkEqual(key, "http://nas:7539|4|2")
    section.Delete(key)
    tkEqual(libLoadView(section, key, "movies"), libDefaultView(), "nothing kept: the defaults")
    view = libDefaultView()
    view.tab = "collections"
    view.sort = "duration"
    view.order = "desc"
    view.genre = "Drama"
    libSaveView(section, key, view)
    kept = libLoadView(section, key, "movies")
    tkEqual(kept.tab, "recommended", "a library opens on Recommended")
    view.tab = "recommended"
    tkEqual(kept, view)
    shows = libLoadView(section, key, "shows")
    tkEqual(shows.sort, "title", "a sort the kind doesn't offer")
    tkEqual(shows.order, "desc", "the order kept")
    view.resolution = "4k"
    view.dynamic_range = "hdr10plus"
    libSaveView(section, key, view)
    tkEqual(libLoadView(section, key, "movies"), view, "a resolution and a dynamic range kept")
    music = libLoadView(section, key, "music")
    tkEqual(music.resolution, "", "music has neither")
    tkEqual(music.dynamic_range, "")
    tkEqual(music.genre, "Drama")
    ' A music library left on its albums, by year: opened again on them.
    albums = libDefaultView()
    libChooseList(albums, "albums")
    albums.sort = "year"
    albums.order = "desc"
    libSaveView(section, key, albums)
    kept = libLoadView(section, key, "music")
    tkEqual(kept.list, "albums", "the albums kept")
    tkEqual(kept.sort, "year", "with their sort")
    tkEqual(kept.order, "desc")
    tkEqual(libLoadView(section, key, "movies").list, "", "a listing the kind doesn't have")
    tkEqual(libLoadView(section, key, "movies").sort, "year")
    section.Write(key, "{""list"":""artists"",""sort"":""year""}")
    kept = libLoadView(section, key, "music")
    tkEqual(kept.list, "", "not a listing: the artists")
    tkEqual(kept.sort, "title", "artists don't sort by year")
    section.Write(key, "{""sort"":""title"",""resolution"":""4K"",""dynamic_range"":""hdr11""}")
    kept = libLoadView(section, key, "movies")
    tkEqual(kept.resolution, "", "not a token: dropped")
    tkEqual(kept.dynamic_range, "")
    section.Write(key, "{""resolution"":1080,""dynamic_range"":[""hdr""]}")
    tkEqual(libLoadView(section, key, "movies"), libDefaultView(), "not even text")
    section.Write(key, "not json")
    tkEqual(libLoadView(section, key, "movies"), libDefaultView())
    section.Delete(key)
end sub

sub test_library_see_all_views()
    view = libSeeAllView("added", "movies")
    tkEqual(view, { tab: "library", list: "", sort: "added", order: "desc", watched: "", genre: "", year: 0, resolution: "", dynamic_range: "" }, "newest first, nothing filtered")
    tkEqual(libSeeAllView("added", "music").list, "", "a music library's artists")
    tkEqual(libSeeAllView("rating", "shows").order, "desc")
    tkEqual(libSeeAllView("release", "music").sort, "title", "a sort music doesn't offer")
    tkEqual(libSeeAllView("release", "music").order, "asc")
end sub

sub test_library_filters_as_a_smart_filter()
    view = libDefaultView()
    tkEqual(libSmartFilter(view), "sort=titleSort")
    tkEqual(libSmartFilterWords(view), ["By title"])
    view.genre = "Science Fiction"
    view.year = 1999
    view.watched = "false"
    view.sort = "year"
    view.order = "desc"
    tkEqual(libSmartFilter(view), "genre=Science+Fiction&year=1999&unwatched=1&sort=year%3Adesc", "as the other apps write it")
    tkEqual(libSmartFilterWords(view), ["Genre: Science Fiction", "From 1999", "Unwatched", "Newest first"])
    view.genre = "Action & Adventure"
    view.year = 0
    view.watched = "true"
    view.sort = "release"
    view.order = "asc"
    tkEqual(libSmartFilter(view), "genre=Action+%26+Adventure&unwatched=0&sort=originallyAvailableAt")
    tkEqual(libSmartFilterWords(view), ["Genre: Action & Adventure", "Watched", "Earliest release first"])
    view.genre = "Drama"
    view.year = 1999
    view.resolution = "4k"
    view.dynamic_range = "hdr"
    view.watched = "false"
    view.sort = "bitrate"
    view.order = "desc"
    tkEqual(libSmartFilter(view), "genre=Drama&year=1999&resolution=4k&dynamicRange=hdr&unwatched=1&sort=mediaBitrate%3Adesc", "after year, before unwatched")
    tkEqual(libSmartFilterWords(view), ["Genre: Drama", "From 1999", "4K", "Any HDR", "Unwatched", "Highest bitrate first"])
    view.resolution = ""
    view.dynamic_range = "dolby_vision"
    view.genre = ""
    view.year = 0
    view.watched = ""
    tkEqual(libSmartFilter(view), "dynamicRange=dolby_vision&sort=mediaBitrate%3Adesc")
    tkEqual(libSmartFilterWords(view), ["Dolby Vision", "Highest bitrate first"])
    tkEqual(libPlexSort("added"), "addedAt")
    tkEqual(libPlexSort("user_rating"), "userRating")
    tkEqual(libPlexSort("last_played"), "lastViewedAt")
    tkEqual(libPlexSort("bitrate"), "mediaBitrate")
end sub

sub test_library_in_french()
    i18nUse("fr")
    nbsp = Chr(160)
    tkEqual(libTabLabel("recommended"), "Recommandés")
    tkEqual(libSortChip("title", "asc").label, "Titre")
    tkEqual(libSortChip("nonsense", "desc").label, "Titre", "a sort this version doesn't know")
    tkEqual(libSorts("music")[2], { id: "user_rating", label: "Votre note" })
    tkEqual(libListChips("music", "")[0].label, "Artistes")
    tkEqual(libListedCount(1, "music", "albums"), "1 album")
    tkEqual(libListedCount(2000000, "music", "albums"), "2" + nbsp + "000" + nbsp + "000 d’albums", "many")
    view = libDefaultView()
    tkEqual(libFilterLabel(view), "Tous les titres")
    rows = libFilterRows(view, "movies", { genres: [], years: [], resolutions: ["4k"], dynamicRanges: ["hdr"] })
    tkEqual([rows[0].title, rows[0].value], ["Afficher", "Tous les titres"])
    tkEqual([rows[1].title, rows[1].value], ["Genre", "Tous"])
    tkEqual([rows[2].title, rows[2].value], ["Année", "Toutes"])
    tkEqual([rows[3].title, rows[3].value], ["Résolution", "Toutes"], "fewer words in the row than in its list")
    tkEqual(libQualityChoices(fmtResolutions(), ["4k"], "", t("browse.library.allResolutions")).labels, ["Toutes les résolutions", "4K"])
    view.watched = "false"
    view.genre = "Comédie"
    view.year = 1999
    view.dynamic_range = "hdr"
    view.sort = "year"
    view.order = "desc"
    tkEqual(libFilterLabel(view), "Non vu, Comédie, 1999, Tout HDR", "a year isn't grouped as a number")
    tkEqual(libSmartFilterWords(view), ["Genre" + nbsp + ": Comédie", "Année" + nbsp + ": 1999", "Tout HDR", "Non vu", "Les plus récents d’abord"])
end sub

sub test_library_in_spanish()
    i18nUse("es")
    tkEqual(libTabLabel("collections"), "Colecciones")
    tkEqual(libFilterRows(libDefaultView(), "music", invalid)[1].value, "Todos")
    tkEqual(libListChips("music", "albums")[1].label, "Álbumes")
    tkEqual(libListedCount(2, "music", "albums"), "2 álbumes")
    view = libDefaultView()
    view.watched = "true"
    view.sort = "bitrate"
    view.order = "desc"
    tkEqual(libSmartFilterWords(view), ["Visto", "Mayor tasa de bits primero"])
end sub

' The sorts' words are looked up by their names: each has its words in
' each order, in every language.
sub test_library_every_sort_has_its_words()
    for each language in i18nLanguages()
        i18nUse(language)
        for each sort in libSorts("movies")
            tkTrue(Left(sort.label, 7) <> "browse.", language + " " + sort.id)
            for each order in ["asc", "desc"]
                view = libDefaultView()
                view.sort = sort.id
                view.order = order
                words = libSmartFilterWords(view)
                tkTrue(Left(words[words.Count() - 1], 7) <> "browse.", language + " smart filter " + sort.id + " " + order)
            end for
        end for
    end for
end sub

sub test_library_letters_of_titles()
    letters = libLetters()
    tkEqual(letters.Count(), 27)
    tkEqual(letters[0], "#")
    tkEqual(letters[1], "A")
    tkEqual(letters[26], "Z")
    tkEqual(libLetterOf("Alien"), 1)
    tkEqual(libLetterOf("  zodiac"), 26, "lower case, spaces before")
    tkEqual(libLetterOf("Élan"), 5, "accents taken off")
    tkEqual(libLetterOf("çà et là"), 3)
    tkEqual(libLetterOf("Łódź"), 0, "a letter that is not an accented one")
    tkEqual(libLetterOf("2001: A Space Odyssey"), 0, "digits")
    tkEqual(libLetterOf("七人の侍"), 0, "other alphabets")
    tkEqual(libLetterOf(""), 0)
end sub

sub test_library_letter_runs_of_a_page()
    items = [
        { title: "The Abyss", sort_title: "Abyss" },
        { title: "Alien", sort_title: "" },
        { title: "Brazil" },
        "not an item",
        { title: "Cars", sort_title: "Cars" }
    ]
    tkEqual(libLetterRuns(items), [[1, 0], [2, 2], [0, 3], [3, 4]], "the sort title, else the title")
    tkEqual(libLetterRuns(invalid), [])
end sub

sub test_library_alpha_index_across_pages()
    index = libAlphaNew()
    ' "#" 0-1, B 2-4, then the next page: B 5, D 6-8, F 9.
    libAlphaAdd(index, [[0, 0], [2, 2]], 5)
    libAlphaAdd(index, [[2, 0], [4, 1], [6, 4]], 5)
    tkEqual(index.count, 10)
    tkEqual(index.starts, [0, 2, 6, 9], "a run going on over a page's end is one")
    tkTrue(libAlphaHas(index, 0))
    tkTrue(libAlphaHas(index, 2))
    tkFalse(libAlphaHas(index, 1), "no A")
    tkEqual(libAlphaJump(index, 4), 6, "its first title")
    tkEqual(libAlphaJump(index, 3), 6, "none: the next letter's")
    tkEqual(libAlphaJump(index, 1), 2)
    tkEqual(libAlphaJump(index, 26), 9, "none after: the last letter's before it")
    tkEqual(libAlphaLetterAt(index, 0), 0)
    tkEqual(libAlphaLetterAt(index, 5), 2)
    tkEqual(libAlphaLetterAt(index, 7), 4)
    tkEqual(libAlphaLetterAt(index, 40), 6, "past the end: the last run")
    tkEqual(libAlphaJump(libAlphaNew(), 5), 0, "an empty listing")
    tkEqual(libAlphaLetterAt(libAlphaNew(), 3), 0)
end sub

sub test_library_shows_the_jump_sorted_by_title()
    view = libDefaultView()
    tkTrue(libShowsJump(view, 31))
    tkFalse(libShowsJump(view, 30), "30 titles or fewer")
    view.order = "desc"
    tkTrue(libShowsJump(view, 200), "Z to A too")
    view.sort = "year"
    tkFalse(libShowsJump(view, 200))
end sub
