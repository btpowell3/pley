' A library as the web app shows it: Recommended (GET
' /api/libraries/{id}/hubs, as rows), Library (GET …/items a page at a time,
' a music library's artists or albums, sorted and filtered as the chips at
' the right say, with the A to Z beside it when sorted by title) and
' Collections (GET …/collections, grouped by GET /api/collection-categories
' as the web's tab: a row a category when there are several, else a grid,
' filtered by Category for this visit). The tab, listing, sort and filters
' it was left on are kept on the Roku for each server, profile and library
' (lib/Library.brs), and it opens on them again.

sub init()
    m.c = uiColors()
    ' The page dimmed behind the panel, in the theme's shade.
    m.top.findNode("dim").color = themeShade(m.c, 0.5)
    m.title = m.top.findNode("title")
    m.countLabel = m.top.findNode("count")
    m.tabs = m.top.findNode("tabs")
    m.viewChips = m.top.findNode("view")
    m.grid = m.top.findNode("grid")
    m.letters = m.top.findNode("letters")
    m.jumpTimer = m.top.findNode("jumpTimer")
    m.rows = m.top.findNode("rows")
    m.groups = m.top.findNode("groups")
    m.message = m.top.findNode("message")
    m.message.text = t("common.states.loading")
    m.panel = m.top.findNode("panel")
    m.panelTitle = m.top.findNode("panelTitle")
    ' A side panel's title as the player's and Settings' (a section's).
    m.panelTitle.font = uiType("section")
    m.choices = m.top.findNode("choices")
    m.menu = m.top.findNode("menu")
    m.panelHint = m.top.findNode("panelHint")
    m.started = false
    m.library = invalid
    m.view = libDefaultView()
    m.viewKey = ""
    ' Whether the view is a row's See all's, which isn't kept.
    m.seeAll = false
    m.tabList = []
    ' The Library tab's titles: their places so far (empty frames where a
    ' page hasn't come), how many in all, the pages asked for ({ "3": true
    ' }), and which listing (sort and filters) the answers must be for.
    m.content = CreateObject("roSGNode", "ContentNode")
    m.total = -1
    m.pages = {}
    m.listing = 0
    ' Its A to Z (lib/Library.brs): invalid until every title's letter
    ' came; the one being made; and the place a jump waits for.
    m.alpha = invalid
    m.alphaMaking = invalid
    m.jumpTo = -1
    ' The other tabs, once loaded (invalid until then). The collections are
    ' tiles' fields (lib/Pages.brs pageCollectionTile), grouped with the
    ' categories once both came (the categories [] when they didn't): as
    ' rows in m.groups when there are several groups, else as the grid's
    ' content (m.collections); m.collectionsShown counts them.
    m.collectionTiles = invalid
    m.categories = invalid
    m.collections = invalid
    m.collectionsShown = 0
    ' The Category filter ("" for every category, or a category's id), and
    ' the groups it offers.
    m.collectionCategory = ""
    m.categoryGroups = []
    m.recommended = invalid
    m.recommendedKeys = []
    ' What the titles can be filtered by, once the server said
    ' (lib/Library.brs's libFilters); whether it's being asked, and the
    ' filter whose choices wait for it.
    m.filters = invalid
    m.filtersAsked = false
    m.filterWanted = ""
    ' What the panel shows: "sort", "filters", or a filter's choices
    ' ("watched", "genre", "year", "resolution", "dynamic_range"), and the
    ' values of its choices; the Filter panel's rows' actions.
    m.panelKind = ""
    m.values = []
    m.menuActions = []
    ' Where the focus goes once the first answer comes: into the titles.
    m.focusContent = true
    m.lastFocus = m.grid
    m.tabs.observeField("chosen", "onTabChosen")
    m.viewChips.observeField("chosen", "onViewChosen")
    m.grid.observeField("itemSelected", "onSelected")
    m.grid.observeField("itemFocused", "onFocused")
    m.letters.observeField("chosen", "onLetter")
    m.jumpTimer.observeField("fire", "onJumpDue")
    m.rows.observeField("rowItemSelected", "onRowTile")
    m.groups.observeField("rowItemSelected", "onGroupTile")
    m.choices.observeField("itemSelected", "onChoice")
    m.menu.observeField("itemSelected", "onMenu")
    m.top.observeField("active", "onActive")
end sub

function pageSize() as integer
    return 70
end function

sub onActive()
    if not m.top.active
        m.lastFocus = m.tabs
        if m.viewChips.isInFocusChain() then m.lastFocus = m.viewChips
        if m.grid.isInFocusChain() then m.lastFocus = m.grid
        if m.letters.isInFocusChain() then m.lastFocus = m.letters
        if m.rows.isInFocusChain() then m.lastFocus = m.rows
        if m.groups.isInFocusChain() then m.lastFocus = m.groups
        return
    end if
    if not m.started
        m.started = true
        uiChangesSince()
        m.library = m.top.params.library
        m.title.text = m.library.name
        session = m.global.session
        m.viewKey = libViewKey(session.server, session.profileId, m.library.id)
        m.view = libLoadView(viewSection(), m.viewKey, m.library.kind)
        ' A row's See all (params.sort): the Library tab in the row's order.
        sort = httpString(m.top.params.sort)
        if sort <> ""
            m.view = libSeeAllView(sort, m.library.kind)
            m.seeAll = true
        end if
        m.tabList = libTabs(m.library.kind)
        ' A music library's artists and albums are square, five a row as on
        ' Android TV, 264 px wide like a row's squares (contentRowSize): an
        ' album's "Artist · year" fits under it.
        if m.library.kind = "music"
            m.grid.numColumns = 5
            m.grid.itemSize = [288, 390]
            m.grid.numRows = 2
        end if
        chips = []
        for each shownTab in m.tabList
            chips.Push({ label: libTabLabel(shownTab), width: 0 })
        end for
        m.tabs.chips = chips
        m.letters.letters = libLetters()
        m.tabs.setFocus(true)
        showViewChips()
        showTab(m.view.tab)
        return
    end if
    ' What was played or marked meanwhile.
    for each change in uiChangesSince()
        onTitleChanged(change)
    end for
    if m.panel.visible
        if m.menu.visible
            m.menu.setFocus(true)
        else
            m.choices.setFocus(true)
        end if
    else if m.lastFocus.visible
        m.lastFocus.setFocus(true)
    else
        m.tabs.setFocus(true)
    end if
end sub

' Where each library's tab, listing, sort and filters are kept on this Roku.
function viewSection() as object
    return CreateObject("roRegistrySection", "libraryViews")
end function

' Keeps the view on the Roku. A See all's order isn't kept: the sort and
' filters kept before stay until the person changes them.
sub keepView()
    if m.seeAll then return
    libSaveView(viewSection(), m.viewKey, m.view)
end sub

sub onTitleChanged(change as object)
    uiPatchTiles(m.content, change)
    uiPatchTiles(m.recommended, change)
end sub

' --- Tabs ---

sub onTabChosen(event as object)
    shownTab = m.tabList[event.getData()]
    if shownTab <> m.view.tab then showTab(shownTab)
end sub

' Shows tab, loading it the first time; the Roku keeps it for next time.
sub showTab(wanted as string)
    m.view.tab = wanted
    keepView()
    for i = 0 to m.tabList.Count() - 1
        if m.tabList[i] = wanted
            m.tabs.current = i
            m.tabs.focusIndex = i
        end if
    end for
    showViewChips()
    if m.grid.isInFocusChain() or m.rows.isInFocusChain() or m.groups.isInFocusChain() or m.letters.isInFocusChain() then m.tabs.setFocus(true)
    m.grid.visible = false
    m.rows.visible = false
    m.groups.visible = false
    showLetters()
    if wanted = "library"
        m.grid.content = m.content
        if m.content.getChildCount() > 0 or m.total = 0
            showContent()
        else
            ' Its first page asked for, or on its way: the other tab's
            ' message goes.
            showMessage(t("common.states.loading"))
            loadPage(0)
        end if
    else if wanted = "collections"
        if m.collections = invalid
            showMessage(t("common.states.loading"))
            if m.collectionTiles = invalid then uiRequest({ method: "GET", path: "/api/libraries/" + urlValue(m.library.id) + "/collections", build: "collectionTiles" }, "onCollections")
            if m.categories = invalid then uiGet("/api/collection-categories", "onCategories")
        else
            m.grid.content = m.collections
            showContent()
        end if
    else
        if m.recommended = invalid
            showMessage(t("common.states.loading"))
            uiRequest({ method: "GET", path: "/api/libraries/" + urlValue(m.library.id) + "/hubs", build: "rows" }, "onRecommended")
        else
            showContent()
        end if
    end if
    showCount()
end sub

' The tab's titles, or what it says when it has none; the focus goes to
' them the first time they come.
sub showContent()
    shownTab = m.view.tab
    empty = ""
    if shownTab = "recommended"
        if m.recommended.getChildCount() = 0 then empty = t("browse.library.noRecommendations")
    else if shownTab = "collections"
        if m.collectionsShown = 0 then empty = t("browse.library.noCollections")
    else if m.content.getChildCount() = 0
        empty = t("browse.library.empty")
        if libFiltered(m.view) then empty = t("browse.library.noMatches")
    end if
    if empty <> ""
        showMessage(empty)
        return
    end if
    m.message.visible = false
    ' Several groups of collections are rows; one is the grid.
    grouped = shownTab = "collections" and m.groups.content <> invalid and m.groups.content.getChildCount() > 1
    m.rows.visible = shownTab = "recommended"
    m.groups.visible = grouped
    m.grid.visible = shownTab <> "recommended" and not grouped
    showLetters()
    if m.focusContent and m.top.isInFocusChain() and not m.panel.visible
        m.focusContent = false
        focusContent()
    end if
end sub

sub showMessage(text as string)
    m.grid.visible = false
    m.rows.visible = false
    m.groups.visible = false
    showLetters()
    m.message.text = text
    m.message.visible = true
    if not m.panel.visible and m.top.isInFocusChain() and not m.viewChips.isInFocusChain() then m.tabs.setFocus(true)
end sub

sub focusContent()
    if m.rows.visible
        m.rows.setFocus(true)
    else if m.groups.visible
        m.groups.setFocus(true)
    else if m.grid.visible
        m.grid.setFocus(true)
    end if
end sub

sub showCount()
    if m.view.tab = "library" and m.total >= 0
        ' Filtered, how many of the library's: "3 of 175 movies". Its own
        ' count is of its artists, so a music library's albums are only
        ' counted ("8 albums").
        text = ""
        if m.view.list <> "albums" and libFiltered(m.view) and httpNumber(m.library.itemCount, -1) >= m.total then text = fmtCountOf(m.total, m.library.itemCount, m.library.kind)
        if text = "" then text = libListedCount(m.total, m.library.kind, m.view.list)
        m.countLabel.text = text
    else if m.view.tab = "collections" and m.collections <> invalid
        m.countLabel.text = t("browse.counts.collections", { count: m.collectionsShown })
    else
        m.countLabel.text = fmtCount(m.library.itemCount, m.library.kind)
    end if
end sub

sub onCollections(event as object)
    answer = event.getData()
    if not answer.ok
        if not uiFailed(answer) and m.view.tab = "collections" then showMessage(answer.message)
        return
    end if
    m.collectionTiles = httpArray(answer.data.tiles)
    showCollections()
end sub

' Without them, the collections' own categories stand in, in the order
' they come (lib/Pages.brs pageCollectionGroups).
sub onCategories(event as object)
    answer = event.getData()
    m.categories = []
    if answer.ok then m.categories = pageCategories(answer.data)
    showCollections()
end sub

' The collections by category, filtered, once both answers came: the
' grid's content when one group shows (no heading), else a row each.
sub showCollections()
    if m.collectionTiles = invalid or m.categories = invalid then return
    m.categoryGroups = pageCollectionGroups(m.collectionTiles, m.categories, "")
    ' A category emptied since it was chosen filters nothing.
    chosen = false
    for each group in m.categoryGroups
        if group.key = m.collectionCategory then chosen = true
    end for
    if not chosen then m.collectionCategory = ""
    groups = pageCollectionGroups(m.collectionTiles, m.categories, m.collectionCategory)
    m.collectionsShown = 0
    for each group in groups
        m.collectionsShown = m.collectionsShown + group.tiles.Count()
    end for
    ' The focus leaves what changes under it.
    if m.view.tab = "collections" and (m.groups.isInFocusChain() or m.grid.isInFocusChain()) then m.tabs.setFocus(true)
    if groups.Count() > 1
        m.groups.content = nodesRows(groups)
        m.collections = CreateObject("roSGNode", "ContentNode")
    else
        m.groups.content = invalid
        tiles = []
        if groups.Count() = 1 then tiles = groups[0].tiles
        m.collections = nodesContent(tiles)
    end if
    if m.view.tab <> "collections" then return
    m.grid.content = m.collections
    showViewChips()
    showCount()
    showContent()
end sub

sub onGroupTile(event as object)
    position = event.getData()
    row = m.groups.content.getChild(position[0])
    if row <> invalid then uiOpenTile(row.getChild(position[1]))
end sub

sub onRecommended(event as object)
    answer = event.getData()
    if not answer.ok
        if not uiFailed(answer) and m.view.tab = "recommended" then showMessage(answer.message)
        return
    end if
    content = event.getRoSGNode().content
    if content = invalid then content = CreateObject("roSGNode", "ContentNode")
    sizes = []
    heights = []
    m.recommendedKeys = []
    for each row in answer.data.rows
        m.recommendedKeys.Push(row.key)
        shape = contentRowSize(row.wide, row.square)
        sizes.Push(shape.size)
        heights.Push(shape.height)
    end for
    m.recommended = content
    if sizes.Count() > 0
        m.rows.rowItemSize = sizes
        m.rows.rowHeights = heights
        m.rows.content = content
    end if
    if m.view.tab = "recommended" then showContent()
end sub

' --- The Library tab ---

' A page of posters, by its number; the task makes their ContentNodes.
sub loadPage(page as integer)
    at = page * pageSize()
    if page < 0 or m.pages.DoesExist(page.ToStr()) or (m.total >= 0 and at >= m.total) then return
    m.pages[page.ToStr()] = true
    if m.content.getChildCount() = 0 then showMessage(t("common.states.loading"))
    query = libQuery(m.view, at, pageSize())
    path = urlWithQuery("/api/libraries/" + urlValue(m.library.id) + "/items", query)
    uiRequest({ method: "GET", path: path, build: "tiles", badges: libShowsBadges(m.view), bitrate: m.view.sort = "bitrate", listing: m.listing, page: page }, "onPage")
end sub

sub onPage(event as object)
    request = event.getRoSGNode()
    spec = request.spec
    if spec.listing <> m.listing then return
    answer = event.getData()
    if not answer.ok
        ' Asked again when the focus comes near it.
        m.pages.Delete(spec.page.ToStr())
        if m.content.getChildCount() = 0 and not uiFailed(answer) and m.view.tab = "library" then showMessage(answer.message)
        return
    end if
    page = answer.data
    at = spec.page * pageSize()
    m.total = page.total
    nodes = []
    if request.content <> invalid then nodes = request.content.getChildren(-1, 0)
    place(at, nodes)
    ' An empty page ends the listing, whatever the total said.
    if page.listed = 0 then m.total = at
    count = m.content.getChildCount()
    if m.total >= 0 and count > m.total then m.content.removeChildrenIndex(count - m.total, m.total)
    askLetters()
    ' A jump waited for this page.
    if m.jumpTo >= 0 and m.jumpTo < m.content.getChildCount() then m.jumpTimer.control = "start"
    if m.view.tab <> "library" then return
    showCount()
    showContent()
end sub

' A page's tiles at at. The places between the last title here and the
' page (a jump far down) are empty frames until their titles come: plain
' ContentNodes, which Tile draws as frames, made in one native call however
' many (a library of thousands). The tiles take the frames' places, or
' come after the rest.
sub place(at as integer, nodes as object)
    count = m.content.getChildCount()
    if at > count
        m.content.createChildren(at - count, "ContentNode")
        count = at
    end if
    over = []
    after = []
    for i = 0 to nodes.Count() - 1
        if at + i < count
            over.Push(nodes[i])
        else
            after.Push(nodes[i])
        end if
    end for
    if over.Count() > 0 then m.content.replaceChildren(over, at)
    if after.Count() > 0 then m.content.appendChildren(after)
end sub

' The pages near the focus come, and the A to Z follows it.
sub onFocused(event as object)
    if m.view.tab <> "library" then return
    near(event.getData())
    if m.alpha <> invalid then m.letters.current = libAlphaLetterAt(m.alpha, event.getData())
end sub

' Two rows before a page's end, the next page comes; two rows into a page
' (after a jump), the one before.
sub near(index as integer)
    page = Int(index / pageSize())
    loadPage(page)
    if index - page * pageSize() < 14 then loadPage(page - 1)
    if (page + 1) * pageSize() - index <= 14 then loadPage(page + 1)
end sub

sub onSelected(event as object)
    uiOpenTile(m.grid.content.getChild(event.getData()))
end sub

' A title opens; See all shows the Library tab in its row's order, which
' isn't kept, the focus in the titles once they come.
sub onRowTile(event as object)
    position = event.getData()
    row = m.rows.content.getChild(position[0])
    if row = invalid then return
    tile = row.getChild(position[1])
    if tile <> invalid and tile.kind = "more" and tile.hasField("sort")
        m.view = libSeeAllView(tile.sort, m.library.kind)
        m.seeAll = true
        m.focusContent = true
        relist()
        showTab("library")
        return
    end if
    uiOpenTile(tile)
end sub

' The listings (a music library's Artists and Albums, the one shown
' selected), the sort and the filters as chips, at the right of the tabs;
' on the Collections tab, its Category filter, where there are two groups
' or more to choose between.
sub showViewChips()
    m.viewChips.visible = m.view.tab = "library" or (m.view.tab = "collections" and m.collectionTiles <> invalid and m.categories <> invalid and m.categoryGroups.Count() > 1)
    if not m.viewChips.visible and m.viewChips.isInFocusChain() then m.tabs.setFocus(true)
    if m.view.tab = "collections"
        if m.viewChips.visible then showCollectionChips()
        return
    end if
    ' As wide as their words, the filters' at most 420 pixels, so that many
    ' filters clear the tabs; the filters' led by the sliders, as Android
    ' TV's Filter chip, or by the accent's check once some are kept.
    filterLabel = libFilterLabel(m.view)
    filterWidth = 0
    if Len(filterLabel) > 20 then filterWidth = 420
    filterIcon = "sliders-horizontal"
    if libFiltered(m.view) then filterIcon = "check"
    filterChip = { label: filterLabel, icon: filterIcon, width: filterWidth }
    chips = libListChips(m.library.kind, m.view.list)
    chips.Push(libSortChip(m.view.sort, m.view.order))
    chips.Push(filterChip)
    m.viewChips.chips = chips
    ' Where they would still reach the tabs (beside the listings, or a long
    ' sort's name), the filters' chip is narrower, its words cut short.
    room = 1824 - 192 - m.tabs.rowWidth - 32
    if m.viewChips.rowWidth > room
        chips.Pop()
        m.viewChips.chips = chips
        filterChip.width = room - m.viewChips.rowWidth - 16
        if filterChip.width < 160 then filterChip.width = 160
        chips.Push(filterChip)
        m.viewChips.chips = chips
    end if
    m.viewChips.current = -1
    if libFiltered(m.view) then m.viewChips.current = chips.Count() - 1
    m.viewChips.translation = [1824 - m.viewChips.rowWidth, 132]
end sub

sub showCollectionChips()
    chosen = m.collectionCategory <> ""
    m.viewChips.chips = [chipOf(collectionCategoryLabel(), chosen)]
    m.viewChips.current = -1
    if chosen then m.viewChips.current = 0
    m.viewChips.focusIndex = 0
    m.viewChips.translation = [1824 - m.viewChips.rowWidth, 132]
end sub

' A chip as wide as its words, at most 400 pixels: a long category's name
' clears the tabs. A category chosen leads with the accent's check.
function chipOf(label as string, chosen as boolean) as object
    width = 0
    if Len(label) > 22 then width = 400
    chip = { label: label, width: width }
    if chosen then chip.icon = "check"
    return chip
end function

' The category the Collections tab shows, in words.
function collectionCategoryLabel() as string
    for each group in m.categoryGroups
        if group.key = m.collectionCategory then return group.title
    end for
    return t("browse.collections.allCategories")
end function

' A new sort or filters: the Roku keeps them, and the titles come again.
sub applyView()
    m.seeAll = false
    keepView()
    relist()
end sub

' The Library tab's titles of the view, from the top, with their A to Z.
sub relist()
    showViewChips()
    m.listing = m.listing + 1
    m.content = CreateObject("roSGNode", "ContentNode")
    m.grid.content = m.content
    m.total = -1
    m.pages = {}
    m.alpha = invalid
    m.alphaMaking = invalid
    m.jumpTo = -1
    showLetters()
    loadPage(0)
end sub

' --- The A to Z ---

' Sorted by title with more than 30 titles, the listing's letters come in
' pages of a thousand, once the first page said how many there are.
sub askLetters()
    if m.alpha <> invalid or m.alphaMaking <> invalid or not libShowsJump(m.view, m.total) then return
    m.alphaMaking = libAlphaNew()
    loadLetters()
end sub

sub loadLetters()
    query = libQuery(m.view, m.alphaMaking.count, 1000)
    uiRequest({ method: "GET", path: urlWithQuery("/api/libraries/" + urlValue(m.library.id) + "/items", query), build: "letters", listing: m.listing }, "onLetters")
end sub

' Without an answer, this listing has no A to Z.
sub onLetters(event as object)
    if event.getRoSGNode().spec.listing <> m.listing or m.alphaMaking = invalid then return
    answer = event.getData()
    if not answer.ok then return
    page = answer.data
    libAlphaAdd(m.alphaMaking, page.runs, page.listed)
    if page.listed > 0 and m.alphaMaking.count < page.total
        loadLetters()
        return
    end if
    m.alpha = m.alphaMaking
    has = []
    for i = 0 to 26
        has.Push(libAlphaHas(m.alpha, i))
    end for
    m.letters.has = has
    m.letters.current = libAlphaLetterAt(m.alpha, m.grid.itemFocused)
    showLetters()
end sub

' Beside the Library tab's grid while it shows, once its letters came.
sub showLetters()
    shown = m.alpha <> invalid and m.view.tab = "library" and m.grid.visible
    if not shown and m.letters.isInFocusChain()
        if m.grid.visible
            m.grid.setFocus(true)
        else
            m.tabs.setFocus(true)
        end if
    end if
    m.letters.visible = shown
end sub

' OK on a letter: the grid at its first title (lib/Library.brs's
' libAlphaJump), once that title's page is here.
sub onLetter(event as object)
    if m.alpha = invalid then return
    target = libAlphaJump(m.alpha, event.getData())
    if target < m.content.getChildCount()
        jumpTo(target)
    else
        m.jumpTo = target
        loadPage(Int(target / pageSize()))
    end if
end sub

' The page a jump waited for came: the grid goes there, unless the focus
' left the letters meanwhile.
sub onJumpDue()
    if m.jumpTo >= 0 and m.letters.isInFocusChain() then jumpTo(m.jumpTo)
    m.jumpTo = -1
end sub

sub jumpTo(position as integer)
    m.grid.jumpToItem = position
    m.grid.setFocus(true)
    near(position)
end sub

' --- The sort's and the filters' panel ---

sub onViewChosen(event as object)
    if m.view.tab = "collections"
        openCollectionCategories()
        return
    end if
    at = event.getData()
    lists = libLists(m.library.kind)
    if at < lists.Count()
        chooseList(lists[at])
    else if at = lists.Count()
        openSort()
    else
        openFilters()
    end if
end sub

' Artists or Albums: the other listing from its top, by title A to Z (lib/
' Library.brs libChooseList), kept as a sort is; the focus stays on its
' chip. Its filters' choices (its own genres and years) are asked anew.
sub chooseList(list as string)
    if list = m.view.list then return
    libChooseList(m.view, list)
    m.filters = invalid
    applyView()
end sub

' The Collections tab's Category filter: every category, then each of
' the library's, Other among them, in the categories' order.
sub openCollectionCategories()
    labels = [t("browse.collections.allCategories")]
    values = [""]
    current = 0
    for each group in m.categoryGroups
        if group.key = m.collectionCategory then current = values.Count()
        labels.Push(group.title)
        values.Push(group.key)
    end for
    showChoices("collectionCategory", t("browse.collections.category"), labels, values, current, "")
end sub

sub openSort()
    labels = []
    values = []
    current = 0
    for each sort in libSorts(m.library.kind, m.view.list)
        if sort.id = m.view.sort then current = values.Count()
        labels.Push(sort.label)
        values.Push(sort.id)
    end for
    ' The order shows as the current sort's arrow, up rising, down falling;
    ' OK on it turns it around (onChoice).
    arrow = "down"
    if m.view.order = "asc" then arrow = "up"
    showChoices("sort", t("browse.library.sortBy"), labels, values, current, arrow)
end sub

' The filters, each with what it keeps; OK opens its choices. Once some
' are set, Clear filters and Save as…. What the titles can be filtered by
' is asked the first time: Resolution and Dynamic range join the rows when
' it comes, the focus staying on its row.
sub openFilters()
    m.panelKind = "filters"
    m.panelTitle.text = t("browse.library.filter")
    rows = libFilterRows(m.view, m.library.kind, m.filters)
    at = m.menu.itemFocused
    focused = ""
    if at >= 0 and at < m.menuActions.Count() then focused = m.menuActions[at]
    m.menuActions = []
    for i = 0 to rows.Count() - 1
        m.menuActions.Push(rows[i].action)
        if rows[i].action = focused then at = i
    end for
    m.menu.content = nodesContent(rows)
    if at > 0 and at < rows.Count() then m.menu.jumpToItem = at
    m.panelHint.text = ""
    m.choices.visible = false
    m.menu.visible = true
    m.panel.visible = true
    m.menu.setFocus(true)
    if m.filters = invalid then askFilters()
end sub

sub onMenu(event as object)
    at = event.getData()
    if at < 0 or at >= m.menuActions.Count() then return
    action = m.menuActions[at]
    if action = "watched"
        current = 0
        if m.view.watched = "false" then current = 1
        if m.view.watched = "true" then current = 2
        labels = [libWatchedLabel(""), libWatchedLabel("false"), libWatchedLabel("true")]
        showChoices("watched", t("browse.library.show"), labels, ["", "false", "true"], current, "")
    else if action = "clear"
        libClearFilters(m.view)
        applyView()
        openFilters()
    else if action = "save"
        saveAs()
    else if m.filters = invalid
        ' Its choices once the server says what they are.
        m.filterWanted = action
        m.panelHint.text = t("common.states.loading")
        askFilters()
    else
        openFilter(action)
    end if
end sub

' The listing's: a music library's albums have genres and years of their
' own (kind=album).
sub askFilters()
    if m.filtersAsked then return
    m.filtersAsked = true
    query = invalid
    if m.view.list = "albums" then query = { kind: "album" }
    uiRequest({ method: "GET", path: urlWithQuery("/api/libraries/" + urlValue(m.library.id) + "/filters", query), list: m.view.list }, "onFilters")
end sub

' --- Save as… ---

' These filters, and the order, as a smart playlist (POST /api/playlists
' with library_id and smart_filter): its name typed on the keyboard, what
' it finds said above. The panel closes, back to the Filter chip.
sub saveAs()
    closePanel()
    m.smartFilter = libSmartFilter(m.view)
    dialog = uiDialog("keyboard")
    dialog.title = t("browse.library.saveFilters")
    dialog.message = [t("browse.library.saveFiltersHint", { filters: libSmartFilterWords(m.view).Join(" · ") })]
    dialog.buttons = [t("common.actions.cancel"), t("common.actions.save")]
    dialog.focusButton = 1
    dialog.observeField("buttonSelected", "onSaveNamed")
    uiShowDialog(dialog)
end sub

sub onSaveNamed(event as object)
    dialog = uiShownDialog()
    name = ""
    if dialog <> invalid then name = dialog.text.Trim()
    uiCloseDialog()
    if event.getData() <> 1 or name = "" then return
    uiRequest({ method: "POST", path: "/api/playlists", json: { title: name, library_id: m.library.id, smart_filter: m.smartFilter } }, "onSaved")
end sub

' Saved: the new playlist's page.
sub onSaved(event as object)
    answer = event.getData()
    if answer.ok and httpObject(answer.data) <> invalid
        uiNavigate({ to: "playlist", params: { id: answer.data.id, title: httpSentence(answer.data.title) } })
    else if not uiFailed(answer)
        uiMessage(t("common.states.failed"), [pagePlaylistRefusal(answer)])
    end if
end sub

' Asked again the next time the panel opens when it didn't come. Once it
' does, the filter chosen meanwhile opens; else the Filter panel, showing,
' takes the rows it adds.
sub onFilters(event as object)
    m.filtersAsked = false
    ' The other listing's, chosen meanwhile: the panel, if it waits, asks
    ' for this one's.
    if event.getRoSGNode().spec.list <> m.view.list
        if m.panel.visible and m.panelKind = "filters" then askFilters()
        return
    end if
    wanted = m.filterWanted
    m.filterWanted = ""
    answer = event.getData()
    if not answer.ok or answer.data = invalid
        ' Only the Filter panel waits for it: another panel's hint stays its own.
        if not uiFailed(answer) and m.panel.visible and m.panelKind = "filters" then m.panelHint.text = answer.message
        return
    end if
    m.filters = libFilters(answer.data)
    if not m.panel.visible or m.panelKind <> "filters" then return
    if wanted <> ""
        openFilter(wanted)
    else if libFilterRows(m.view, m.library.kind, m.filters).Count() <> m.menuActions.Count()
        openFilters()
    end if
end sub

' A genre, a year, a resolution or a dynamic range to keep, or Any.
sub openFilter(kind as string)
    current = 0
    if kind = "genre"
        labels = [t("browse.library.allGenres")]
        values = [""]
        for each genre in m.filters.genres
            if genre = m.view.genre then current = values.Count()
            labels.Push(genre)
            values.Push(genre)
        end for
        showChoices("genre", t("browse.library.genre"), labels, values, current, "")
    else if kind = "resolution"
        choices = libQualityChoices(fmtResolutions(), m.filters.resolutions, m.view.resolution, t("browse.library.allResolutions"))
        showChoices("resolution", t("browse.library.resolution"), choices.labels, choices.values, choices.current, "")
    else if kind = "dynamic_range"
        choices = libQualityChoices(fmtDynamicRanges(), m.filters.dynamicRanges, m.view.dynamic_range, t("browse.library.allDynamicRanges"))
        showChoices("dynamic_range", t("browse.library.dynamicRange"), choices.labels, choices.values, choices.current, "")
    else
        labels = [t("browse.library.allYears")]
        values = [0]
        for each year in m.filters.years
            if year = m.view.year then current = values.Count()
            labels.Push(urlValue(year))
            values.Push(year)
        end for
        showChoices("year", t("browse.library.year"), labels, values, current, "")
    end if
end sub

' The current choice checked, or, given an arrow ("up", "down"), marked
' with it.
sub showChoices(kind as string, title as string, labels as object, values as object, current as integer, arrow as string)
    m.panelKind = kind
    m.values = values
    m.panelTitle.text = title
    items = []
    for i = 0 to labels.Count() - 1
        mark = ""
        if i = current then mark = arrow
        items.Push({ title: labels[i], checked: i = current and arrow = "", arrow: mark })
    end for
    m.choices.content = nodesContent(items)
    m.choices.jumpToItem = current
    m.panelHint.text = ""
    m.menu.visible = false
    m.choices.visible = true
    m.panel.visible = true
    m.choices.setFocus(true)
end sub

sub onChoice(event as object)
    at = event.getData()
    if at < 0 or at >= m.values.Count() then return
    value = m.values[at]
    kind = m.panelKind
    if kind = "collectionCategory"
        m.collectionCategory = value
        closePanel()
        showCollections()
        return
    end if
    if kind = "sort"
        if value = m.view.sort
            if m.view.order = "asc"
                m.view.order = "desc"
            else
                m.view.order = "asc"
            end if
        else
            m.view.sort = value
            m.view.order = libDefaultOrder(value)
        end if
        closePanel()
        applyView()
        return
    end if
    if kind = "watched" then m.view.watched = value
    if kind = "genre" then m.view.genre = value
    if kind = "year" then m.view.year = value
    if kind = "resolution" then m.view.resolution = value
    if kind = "dynamic_range" then m.view.dynamic_range = value
    applyView()
    openFilters()
end sub

sub closePanel()
    m.panel.visible = false
    m.panelKind = ""
    ' A filter picked while its choices were loading is forgotten with the panel.
    m.filterWanted = ""
    m.viewChips.setFocus(true)
end sub

' Down from the chips goes to the titles, up from their top row (or the
' A to Z's first letter) back; right from the last tab reaches the sort
' and filters, and from the grid's last column the A to Z, at the letter
' of the title it leaves, which Left goes back to. Back closes the
' panel (a filter's choices go back to the filters). The Options key on a
' title offers what can be done with it.
function onKeyEvent(key as string, press as boolean) as boolean
    if not press then return false
    if m.panel.visible
        if key = "back" or key = "left"
            if m.panelKind <> "sort" and m.panelKind <> "filters" and Left(m.panelKind, 10) <> "collection"
                openFilters()
            else
                closePanel()
            end if
            return true
        end if
        return false
    end if
    chips = m.tabs.isInFocusChain() or m.viewChips.isInFocusChain()
    if key = "down" and chips and (m.grid.visible or m.rows.visible or m.groups.visible)
        focusContent()
        return true
    end if
    if key = "up" and (m.grid.isInFocusChain() or m.rows.isInFocusChain() or m.groups.isInFocusChain() or m.letters.isInFocusChain())
        m.tabs.setFocus(true)
        return true
    end if
    if key = "right" and m.grid.isInFocusChain() and m.letters.visible
        m.letters.focusIndex = m.letters.current
        m.letters.setFocus(true)
        return true
    end if
    if key = "left" and m.letters.isInFocusChain()
        m.grid.setFocus(true)
        return true
    end if
    if key = "right" and m.tabs.isInFocusChain() and m.viewChips.visible
        m.viewChips.focusIndex = 0
        m.viewChips.setFocus(true)
        return true
    end if
    if key = "left" and m.viewChips.isInFocusChain()
        m.tabs.setFocus(true)
        return true
    end if
    ' Play plays the title in focus, as on Roku's own screens.
    if key = "play" and m.grid.isInFocusChain() and m.grid.content <> invalid
        uiPlayTile(m.grid.content.getChild(m.grid.itemFocused))
        return true
    end if
    if key = "play" and (m.rows.isInFocusChain() or m.groups.isInFocusChain())
        list = m.rows
        if m.groups.isInFocusChain() then list = m.groups
        position = list.rowItemFocused
        row = list.content.getChild(position[0])
        if row <> invalid then uiPlayTile(row.getChild(position[1]))
        return true
    end if
    if key = "options" and m.grid.isInFocusChain() and m.grid.content <> invalid
        uiTileOptions(m.grid.content.getChild(m.grid.itemFocused), false)
        return true
    end if
    if key = "options" and m.groups.isInFocusChain()
        position = m.groups.rowItemFocused
        row = m.groups.content.getChild(position[0])
        if row <> invalid then uiTileOptions(row.getChild(position[1]), false)
        return true
    end if
    if key = "options" and m.rows.isInFocusChain()
        position = m.rows.rowItemFocused
        row = m.rows.content.getChild(position[0])
        if row <> invalid then uiTileOptions(row.getChild(position[1]), contentContinueWatching(m.recommendedKeys[position[0]]))
        return true
    end if
    return false
end function
