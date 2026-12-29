sub init()
    m.c = uiColors()
    ' The page dimmed behind the panel, in the theme's shade.
    m.top.findNode("dim").color = themeShade(m.c, 0.5)
    m.backdrop = m.top.findNode("backdrop")
    m.page = m.top.findNode("page")
    m.poster = m.top.findNode("poster")
    m.column = m.top.findNode("column")
    m.text = m.top.findNode("text")
    m.heading = m.top.findNode("heading")
    m.context = m.top.findNode("context")
    m.line = m.top.findNode("line")
    m.left = m.top.findNode("left")
    m.genres = m.top.findNode("genres")
    m.credits = m.top.findNode("credits")
    m.tagline = m.top.findNode("tagline")
    m.summary = m.top.findNode("summary")
    m.note = m.top.findNode("note")
    m.buttons = m.top.findNode("buttons")
    ' The buttons' height with a round button's name under them, as ChipRow
    ' draws them: 72, then the name 16 px under, a line of caption type.
    name = CreateObject("roSGNode", "Label")
    name.font = uiType("caption")
    name.text = "Ag"
    m.buttonsRoom = 72 + 16 + Int(name.boundingRect().height)
    m.rows = m.top.findNode("rows")
    m.message = m.top.findNode("message")
    m.stage = m.top.findNode("stage")
    m.stageLine = m.top.findNode("stageLine")
    m.requestPoll = m.top.findNode("requestPoll")
    m.panel = m.top.findNode("panel")
    m.panelTitle = m.top.findNode("panelTitle")
    ' A side panel's title as the player's and Settings' (a section's).
    m.panelTitle.font = uiType("section")
    m.menu = m.top.findNode("menu")
    m.choices = m.top.findNode("choices")
    m.info = m.top.findNode("info")
    m.facts = m.top.findNode("facts")
    m.under = m.top.findNode("under")
    m.panel.observeField("visible", "onPanel")
    m.message.text = t("common.states.loading")
    ' Pley's type, as Android TV's title page.
    fonts = { heading: "heroTitle", context: "title", left: "label", genres: "label", credits: "label", tagline: "title", summary: "bodyLarge", note: "label", message: "bodyLarge", panelTitle: "section" }
    for each id in fonts
        m.top.findNode(id).font = uiType(fonts[id])
    end for
    m.rows.rowLabelFont = uiType("section")
    m.infoBlock = m.top.findNode("infoBlock")
    m.infoTitle = m.top.findNode("infoTitle")
    m.infoLine = m.top.findNode("infoLine")
    m.infoName = m.top.findNode("infoName")
    m.infoNote = m.top.findNode("infoNote")
    m.infoSummary = m.top.findNode("infoSummary")
    m.infoTitle.font = uiType("heroTitle")
    m.infoName.font = uiType("title")
    m.infoNote.font = uiType("caption")
    m.infoSummary.font = uiType("bodyLarge")
    ' The episode the info block shows (invalid for the title's own).
    m.infoTile = invalid
    m.chipsShown = ""
    m.column.visible = false
    ' What the panel shows: "" (closed), a menu ("more", "tracks"), the
    ' choices of one of its entries ("rating", "version", "audio",
    ' "subtitles") or the media info ("info"); the menu Back goes back to
    ' ("" for none), and the values of the choices.
    m.panelKind = ""
    m.panelBack = ""
    m.panelValues = []
    ' Audio and subtitles' entries, in order; the version chosen on this
    ' page (its file's id; invalid until one is: the page shows the one
    ' that plays best on this Roku), which the server remembers for the
    ' next time; what this Roku plays (Caps.brs), asked once, for a title
    ' with several versions; the audio picked on this page (-1 Automatic,
    ' -2 none), which subtitles picked after are saved with.
    m.trackKinds = []
    m.fileId = invalid
    m.caps = invalid
    m.audioPick = -2
    m.started = false
    ' What the server says of requests for the title (GET
    ' /api/items/{id}/request), invalid for nothing to show; the asks (an
    ' answer to an earlier one is left out); Request more seasons' tile
    ' while the person may ask for some.
    m.itemRequest = invalid
    m.requestAsks = 0
    m.askMore = invalid
    ' The item's JSON, which the player starts with, and what it shows; a
    ' show's episode to play next, once the server said (invalid for none).
    m.item = invalid
    m.detail = invalid
    m.onDeck = invalid
    m.onDeckKnown = false
    ' The rows under the details by key, as they come, and their keys as
    ' shown, in order.
    m.rowNodes = {}
    m.rowKeys = []
    m.buttons.observeField("chosen", "onButton")
    m.menu.observeField("itemSelected", "onMenu")
    m.choices.observeField("itemSelected", "onChoice")
    m.rows.observeField("rowItemSelected", "onTile")
    m.rows.observeField("rowItemFocused", "onRowFocused")
    ' A show's episodes under its seasons, as Android TV's page: the
    ' season shown, the one asked for, the season focus rests on, and
    ' whether the focus goes into them once they come.
    m.episodesSeason = invalid
    m.episodesAsked = invalid
    m.restSeason = invalid
    m.seasonRest = m.top.findNode("seasonRest")
    m.seasonRest.observeField("fire", "onSeasonRest")
    m.requestPoll.observeField("fire", "askItemRequest")
    m.top.observeField("active", "onActive")
    m.top.observeField("requestSummary", "onSummary")
    m.top.observeField("requestsChanged", "onRequestsChanged")
end sub

' Loaded each time it shows: back from the player, the place has changed.
' Asking for it also has the server read the start of the file ahead. The
' focus comes here at once, as the screen before had it: the remote works
' whatever the answer, and a second Back goes back. The rows come with the
' first answer.
sub onActive()
    if not m.top.active
        m.requestPoll.control = "stop"
        return
    end if
    uiChangesSince()
    if m.panel.visible
        closePanel()
    else if m.rows.visible and m.page.translation[1] < 0
        m.rows.setFocus(true)
    else if m.buttons.visible
        m.buttons.setFocus(true)
    else
        m.top.setFocus(true)
    end if
    path = "/api/items/" + urlValue(m.top.params.itemId)
    if m.started
        uiGet(path, "onDetail")
    else
        m.started = true
        uiRequest({ method: "GET", path: path, build: "detail" }, "onDetail")
    end if
end sub

sub onTitleChanged(change as object)
    if m.detail <> invalid and change.itemId = m.detail.itemId then uiGet("/api/items/" + urlValue(m.detail.itemId), "onDetail")
end sub

' A reload that fails leaves the details as they were.
sub onDetail(event as object)
    answer = event.getData()
    if not answer.ok or answer.data = invalid
        if m.detail = invalid and not uiFailed(answer) then m.message.text = answer.message
        return
    end if
    first = m.item = invalid
    m.item = answer.data
    kind = httpString(m.item.kind)
    if kind = "show"
        m.onDeckKnown = false
        uiGet("/api/items/" + urlValue(m.item.id) + "/on-deck", "onOnDeck")
    end if
    if first then askRows(event.getRoSGNode(), answer, kind)
    showDetail()
    askItemRequest()
end sub

' A show's next episode: its button comes first.
sub onOnDeck(event as object)
    answer = event.getData()
    m.onDeck = invalid
    if answer.ok and answer.data <> invalid then m.onDeck = httpObject(answer.data.item)
    m.onDeckKnown = true
    showDetail()
    ' The seasons came first: the page opens on the next episode's now.
    if m.rowNodes.DoesExist("seasons") then firstSeason(m.rowNodes.seasons.node)
end sub

sub showDetail()
    if m.item = invalid then return
    m.detail = contentDetail(m.item, m.global.session.server, m.onDeck)
    m.message.visible = false
    m.heading.text = m.detail.heading
    m.context.text = m.detail.context
    ' Each answer (the on-deck one, a reload, a rating) draws the line and
    ' lays the words out again only when they changed.
    parts = contentDetailParts(m.item)
    if FormatJson(parts) <> FormatJson(m.line.parts) then m.line.parts = parts
    m.left.text = m.detail.timeLeft
    m.genres.text = m.detail.genres
    m.credits.text = m.detail.credits
    m.tagline.text = m.detail.tagline
    ' Three lines of summary, as on Android TV; two over a credits line, so
    ' a heading of two lines keeps clear of the rows' title. More's Details
    ' has the whole of it.
    m.summary.maxLines = 3
    if m.detail.credits <> "" then m.summary.maxLines = 2
    m.summary.text = m.detail.summary
    m.note.text = m.detail.note
    layoutText()
    agent = m.top.getScene().getHttpAgent()
    if m.backdrop.uri <> m.detail.backdrop
        m.backdrop.uri = m.detail.backdrop
    end if
    ' The poster at the right only for a title without a backdrop.
    m.poster.visible = m.detail.backdrop = ""
    if m.poster.visible and m.poster.uri <> m.detail.poster
        m.poster.setHttpAgent(agent)
        m.poster.uri = m.detail.poster
    end if
    ' A show's buttons wait for its next episode, which comes first.
    hasButtons = m.detail.buttons.Count() > 0 and (m.detail.kind <> "show" or m.onDeckKnown)
    ' The row keeps the focus and the button it is on as its chips change.
    if hasButtons
        chips = contentDetailChips(m.detail.buttons, m.detail.actions)
        shown = FormatJson(chips)
        if shown <> m.chipsShown
            m.chipsShown = shown
            m.buttons.chips = chips
        end if
    end if
    m.buttons.visible = hasButtons
    m.column.visible = true
    if m.rows.visible then placeRows()
    if m.infoBlock.visible then fillInfo(focusedTile())
    ' A menu of the panel says its entries as they are now.
    if m.panelKind = "more"
        openMore()
    else if m.panelKind = "tracks"
        openTracks()
    end if
    ' Only while this screen has the focus: a dialog or the panel over it
    ' keeps it.
    if m.top.isInFocusChain() and not m.rows.isInFocusChain() and not m.panel.visible
        if hasButtons
            m.buttons.setFocus(true)
        else
            m.top.setFocus(true)
        end if
    end if
end sub

' The labels with text, one under the other, as Android TV's hero has
' them: who made it and who is in it under the summary.
sub layoutText()
    shown = [m.heading]
    spacings = []
    for each part in [{ label: m.context, gap: 8 }, { label: m.line, gap: 20 }, { label: m.left, gap: 8 }, { label: m.genres, gap: 12 }, { label: m.tagline, gap: 28 }, { label: m.summary, gap: 20 }, { label: m.credits, gap: 16 }, { label: m.note, gap: 28 }]
        shows = false
        if part.label.hasField("parts")
            shows = part.label.parts <> invalid and part.label.parts.Count() > 0
        else
            shows = part.label.text <> ""
        end if
        if shows
            spacings.Push(part.gap)
            shown.Push(part.label)
        end if
    end for
    same = m.text.getChildCount() = shown.Count()
    for i = 0 to shown.Count() - 1
        if same and not m.text.getChild(i).isSameNode(shown[i]) then same = false
    end for
    if same then return
    m.text.removeChildrenIndex(m.text.getChildCount(), 0)
    m.text.appendChildren(shown)
    m.text.itemSpacings = spacings
end sub

' --- The rows ---

' The rows that came with the details (cast and crew, extras), and those
' asked for now: a show's seasons, More Like This and the collections a
' movie or show is part of.
sub askRows(request as object, answer as object, kind as string)
    built = request.content
    if built <> invalid and answer.rows <> invalid
        children = built.getChildren(-1, 0)
        for i = 0 to answer.rows.Count() - 1
            if i < children.Count() then keepRow(answer.rows[i].key, children[i], answer.rows[i].wide)
        end for
    end if
    path = "/api/items/" + urlValue(m.item.id)
    if kind = "show" then uiRequest({ method: "GET", path: path + "/children", build: "seasonTiles", row: "seasons", title: t("titles.page.rows.seasons") }, "onRow")
    if kind = "movie" or kind = "show"
        uiRequest({ method: "GET", path: path + "/related", query: { limit: 20 }, build: "tiles", row: "related", title: t("titles.page.rows.moreLikeThis") }, "onRow")
        uiRequest({ method: "GET", path: path + "/collections", build: "collections", row: "collections", title: t("titles.page.rows.collections") }, "onRow")
    end if
    showRows()
end sub

sub onRow(event as object)
    request = event.getRoSGNode()
    answer = event.getData()
    if not answer.ok or request.content = invalid or request.content.getChildCount() = 0 then return
    row = CreateObject("roSGNode", "ContentNode")
    row.title = request.spec.title
    row.appendChildren(request.content.getChildren(-1, 0))
    keepRow(request.spec.row, row, false)
    if request.spec.row = "seasons"
        placeAskTile()
        showRows()
        firstSeason(row)
        return
    end if
    showRows()
end sub

' --- A show's episodes ---

' The season the page opens on: the next episode's, else the first; for
' a show, once the server said which episode is next, whichever answer
' comes last.
sub firstSeason(row as object)
    if m.episodesAsked <> invalid then return
    if m.item <> invalid and httpString(m.item.kind) = "show" and not m.onDeckKnown then return
    wanted = 0
    if m.onDeck <> invalid then wanted = httpNumber(m.onDeck.parent_id, 0)
    first = invalid
    for each tile in row.getChildren(-1, 0)
        if tile.kind = "season"
            if first = invalid then first = tile
            if wanted > 0 and tile.itemId = wanted then first = tile
        end if
    end for
    if first <> invalid then askEpisodes(first, false)
end sub

' Focus resting on a season shows its episodes; on an episode, the info
' block says it. Only the person's focus: the list says it is on the
' first tile as its content comes, which isn't a season chosen. A row
' the content doesn't have yet (it is being rebuilt) is none.
sub onRowFocused()
    if m.infoBlock.visible then infoFor(focusedTile(), false)
    if not m.rows.isInFocusChain() then return
    position = m.rows.rowItemFocused
    if position = invalid or position.Count() <> 2 or position[0] < 0 or position[0] >= m.rowKeys.Count() then return
    if m.rowKeys[position[0]] <> "seasons" then return
    tile = focusedTile()
    m.seasonRest.control = "stop"
    if tile = invalid or tile.kind <> "season" or tile.itemId = m.episodesAsked then return
    m.restSeason = tile
    m.seasonRest.control = "start"
end sub

sub onSeasonRest()
    if m.restSeason <> invalid then askEpisodes(m.restSeason, false)
end sub

' A season's episodes, the row named by it; with focus, the focus goes
' down into them once they come.
sub askEpisodes(season as object, focus as boolean)
    m.episodesAsked = season.itemId
    uiRequest({ method: "GET", path: "/api/items/" + urlValue(season.itemId) + "/children", build: "episodes", seasonId: season.itemId, title: season.title, focus: focus }, "onSeasonEpisodes")
end sub

sub onSeasonEpisodes(event as object)
    request = event.getRoSGNode()
    spec = request.spec
    if spec.seasonId <> m.episodesAsked then return
    answer = event.getData()
    if not answer.ok or request.content = invalid or request.content.getChildCount() = 0 then return
    row = CreateObject("roSGNode", "ContentNode")
    row.title = spec.title
    row.appendChildren(request.content.getChildren(-1, 0))
    m.episodesSeason = spec.seasonId
    at = -1
    for i = 0 to m.rowKeys.Count() - 1
        if m.rowKeys[i] = "episodes" then at = i
    end for
    keepRow("episodes", row, true)
    if at >= 0
        ' Only the row changes: the focus stays where it is.
        m.rows.content.replaceChild(row, at)
    else
        showRows()
    end if
    if spec.focus = true then focusEpisodes()
end sub

' The focus on the episodes, at the one to watch.
sub focusEpisodes()
    for i = 0 to m.rowKeys.Count() - 1
        if m.rowKeys[i] = "episodes"
            episodes = []
            for each tile in m.rowNodes.episodes.node.getChildren(-1, 0)
                episodes.Push({ progress: tile.progress, watched: tile.watched })
            end for
            if not m.rows.isInFocusChain() then focusRows(true)
            m.rows.jumpToRowItem = [i, contentEpisodeToWatch(episodes)]
        end if
    end for
end sub

sub keepRow(key as string, row as object, wide as boolean)
    m.rowNodes[key] = { node: row, wide: wide }
end sub

' The rows there are, in Android TV's order (Extras over Cast & crew); the
' focus stays on its row while the person is in them. Rows that come
' after the others (More Like This, the collections) join the end of the
' content the list shows, so the rows there keep their tiles; a row that
' comes above others (the seasons, a season's episodes) makes a new
' content, as each row's size goes with its place.
sub showRows()
    keys = []
    for each key in ["seasons", "episodes", "extras", "credits", "related", "collections"]
        if m.rowNodes.DoesExist(key) then keys.Push(key)
    end for
    if keys.Count() = 0 or FormatJson(keys) = FormatJson(m.rowKeys) then return
    ' Only the person's focus: the list says it is on its first tile as
    ' content comes, and the page opens on the first row.
    focusedKey = ""
    position = m.rows.rowItemFocused
    if m.rows.isInFocusChain() and position <> invalid and position.Count() = 2 and position[0] >= 0 and position[0] < m.rowKeys.Count() then focusedKey = m.rowKeys[position[0]]
    sizes = []
    heights = []
    for each key in keys
        shape = contentRowSize(m.rowNodes[key].wide, false)
        if key = "credits" then shape = contentPersonRowSize()
        sizes.Push(shape.size)
        heights.Push(shape.height)
    end for
    content = m.rows.content
    rebuilt = not rowsInPlace(content, keys)
    if not rebuilt
        ' The sizes first: the list draws a row as it joins with its own.
        m.rows.rowItemSize = sizes
        m.rows.rowHeights = heights
        for i = m.rowKeys.Count() to keys.Count() - 1
            content.appendChild(m.rowNodes[keys[i]].node)
        end for
    else
        content = CreateObject("roSGNode", "ContentNode")
        for each key in keys
            content.appendChild(m.rowNodes[key].node)
        end for
        m.rows.rowItemSize = sizes
        m.rows.rowHeights = heights
        m.rows.content = content
    end if
    ' After the content: the keys say what the list shows.
    m.rowKeys = keys
    ' A new content starts on its first row: the focus goes back to its
    ' row and tile.
    for i = 0 to keys.Count() - 1
        if keys[i] = focusedKey and rebuilt then m.rows.jumpToRowItem = [i, position[1]]
    end for
    m.rows.visible = true
    placeRows()
end sub

' Whether the new rows (keys) only follow those the list shows, its
' content still the rows kept for them in order, so they can join its end.
function rowsInPlace(content as dynamic, keys as object) as boolean
    shown = m.rowKeys.Count()
    if content = invalid or shown = 0 or content.getChildCount() <> shown or keys.Count() <= shown then return false
    for i = 0 to shown - 1
        if keys[i] <> m.rowKeys[i] then return false
        if not content.getChild(i).isSameNode(m.rowNodes[keys[i]].node) then return false
    end for
    return true
end function

' The rows 64 px under the title's words and buttons, not at a fixed
' place: a short summary left a third of the screen empty above them.
' Under the buttons they keep the room of a round button's name, which
' shows while it has the focus, as Android TV keeps it: measured with
' the name or without it, as the focus was when a row came, the rows
' moved. Between 560 and 940; the page slides by as much to bring them
' to 360, under the info block.
sub placeRows()
    rect = m.column.boundingRect()
    if rect.height <= 0 then return
    bottom = rect.y + rect.height
    if m.buttons.visible
        text = m.text.boundingRect()
        bottom = rect.y + text.y + text.height + m.column.itemSpacings[0] + m.buttonsRoom
    end if
    y = Int(bottom + 64)
    if y < 560 then y = 560
    if y > 940 then y = 940
    if m.rows.translation[1] <> y then m.rows.translation = [168, y]
    ' In the rows, the page keeps their top under the info block.
    if m.infoBlock.visible then m.page.translation = [0, -(y - 360)]
end sub

' The page slides up to the rows as they take the focus, the backdrop
' shaded under them all, and back down. Over the rows the info block
' takes the place of the title's words and buttons, which would show cut
' at the top; the rows' top comes under it.
sub focusRows(onRows as boolean)
    shown = 1.0
    if onRows then shown = 0.0
    for each node in [m.column, m.poster, m.stage, m.stageLine]
        node.opacity = shown
    end for
    m.infoBlock.visible = onRows
    if onRows
        placeRows()
        m.page.translation = [0, -(m.rows.translation[1] - 360)]
        uiDimBackdrop(m.top, true)
        m.infoTile = invalid
        fillInfo(focusedTile())
        m.rows.setFocus(true)
    else
        m.page.translation = [0, 0]
        uiDimBackdrop(m.top, false)
        if m.buttons.visible
            m.buttons.setFocus(true)
        else
            m.top.setFocus(true)
        end if
        ' The rows back at their first (fixedFocus keeps the one Back was
        ' pressed in at the top, the rows above it cut), as Home's do; out of
        ' the focus, onRowFocused asks for no season's episodes.
        if m.rowKeys <> invalid and m.rowKeys.Count() > 0 then m.rows.jumpToItem = 0
    end if
end sub

' The info block: the title and its line as the page has them, an
' episode's "S1 E2 · Pilot" first on it (the page shows it on a line of its
' own, which the block takes the place of), as Home's info block does; then
' the episode focus is on (tile), or the title's own summary.
sub fillInfo(tile as dynamic)
    if m.detail = invalid then return
    m.infoTitle.text = m.detail.heading
    m.infoTile = invalid
    infoFor(tile, true)
end sub

' The info block's line: the page's, or along the episodes the episode's
' own (when it aired, the page's content rating, its rating), as Android
' TV's.
function infoParts(tile as dynamic) as object
    parts = []
    if tile = invalid
        if m.detail.context <> invalid and m.detail.context <> "" then parts.Push({ text: m.detail.context })
        parts.Append(m.line.parts)
        return parts
    end if
    if tile.hasField("aired") and tile.aired <> "" then parts.Push({ text: tile.aired })
    rating = httpSentence(m.item.content_rating)
    if rating <> "" then parts.Push({ text: rating, boxed: true })
    if tile.hasField("score") and tile.score <> "" then parts.Push({ text: tile.score, star: true })
    return parts
end function

' What the info block says under the line, as focus moves through the
' rows: only when it goes to another episode, or off the episodes.
sub infoFor(tile as dynamic, force as boolean)
    if tile <> invalid and not (tile.hasField("kind") and tile.kind = "episode") then tile = invalid
    if not force
        if tile = invalid and m.infoTile = invalid then return
        if tile <> invalid and m.infoTile <> invalid and tile.isSameNode(m.infoTile) then return
    end if
    m.infoTile = tile
    m.infoLine.parts = infoParts(tile)
    if tile = invalid
        m.infoName.visible = false
        m.infoNote.visible = false
        m.infoSummary.translation = [0, 164]
        m.infoSummary.text = m.detail.summary
        return
    end if
    ' Its name, then its time and whether it was watched in muted words, as
    ' Android TV's block has them, but on the name's line: under it, the
    ' summary's two lines would reach the row's title. The name gives way
    ' to the note when both don't fit.
    note = ""
    if tile.subtitle <> invalid then note = tile.subtitle
    m.infoName.width = 0
    m.infoName.text = tile.title
    m.infoNote.width = 0
    m.infoNote.text = note
    m.infoNote.visible = note <> ""
    nameWidth = Int(m.infoName.boundingRect().width) + 2
    room = 1500
    if m.infoNote.visible then room = room - 24 - Int(m.infoNote.boundingRect().width) - 2
    if nameWidth > room then nameWidth = room
    m.infoName.width = nameWidth
    m.infoNote.translation = [nameWidth + 24, 170]
    m.infoName.visible = true
    m.infoSummary.translation = [0, 212]
    summary = ""
    if tile.hasField("summary") and tile.summary <> invalid then summary = tile.summary
    m.infoSummary.text = summary
end sub

' The tile focus is on in the rows, invalid for none.
function focusedTile() as dynamic
    position = m.rows.rowItemFocused
    if position = invalid or position.Count() <> 2 or m.rows.content = invalid then return invalid
    row = m.rows.content.getChild(position[0])
    if row = invalid or position[1] < 0 then return invalid
    return row.getChild(position[1])
end function

' A season chosen goes down into its episodes, as on Android TV: the page
' has them, or asks for them; any other tile opens.
sub onTile(event as object)
    position = event.getData()
    row = m.rows.content.getChild(position[0])
    if row = invalid then return
    tile = row.getChild(position[1])
    if tile <> invalid and tile.kind = "season" and m.rowKeys[position[0]] = "seasons"
        m.seasonRest.control = "stop"
        if tile.itemId = m.episodesSeason
            focusEpisodes()
        else
            askEpisodes(tile, true)
        end if
        return
    end if
    uiOpenTile(tile)
end sub

' --- Requests ---

' Once the page has drawn, a movie's or show's requests, where the person
' may ask or has asked for something: how its request stands, and whether
' more seasons may be asked for.
sub askItemRequest()
    m.requestPoll.control = "stop"
    if m.item = invalid then return
    kind = httpString(m.item.kind)
    summary = reqSummaryOf(m.top.requestSummary)
    if (kind <> "movie" and kind <> "show") or not (reqMayAsk(summary) or summary.own > 0) then return
    m.requestAsks = m.requestAsks + 1
    uiRequest({ method: "GET", path: "/api/items/" + urlValue(m.item.id) + "/request", ask: m.requestAsks }, "onItemRequest")
end sub

' No match on TMDB (404), or requests off: nothing shows. The server not
' answering leaves it as it was. While the request downloads or goes into
' a library, it is asked again each 10 s.
sub onItemRequest(event as object)
    if event.getRoSGNode().spec.ask <> m.requestAsks then return
    answer = event.getData()
    if answer.ok
        m.itemRequest = httpObject(answer.data)
    else if answer.error <> "network"
        m.itemRequest = invalid
    end if
    showItemRequest()
    request = invalid
    if m.itemRequest <> invalid then request = httpObject(m.itemRequest.request)
    if request <> invalid and reqBusy(httpString(request.stage)) and m.top.active then m.requestPoll.control = "start"
end sub

sub showItemRequest()
    if m.item = invalid then return
    shown = reqItemRequest(m.itemRequest, reqSummaryOf(m.top.requestSummary), CreateObject("roDateTime").AsSeconds(), fmtZoneSeconds())
    stage = shown.stage
    if stage = invalid
        m.stage.visible = false
        m.stageLine.visible = false
    else
        m.stage.color = reqToneColor(stage.tone)
        m.stage.progress = stage.progress
        m.stage.text = stage.text
        m.stageLine.text = stage.line
        m.stage.visible = true
        m.stageLine.visible = stage.line <> ""
    end if
    m.askMore = invalid
    if shown.askMore and shown.kind = "show" and shown.tmdbId > 0 then m.askMore = reqAskMoreTile(shown.kind, shown.tmdbId, httpSentence(m.item.title))
    placeAskTile()
end sub

' Request more seasons at the end of the show's seasons, once they show,
' while more may be asked for.
sub placeAskTile()
    if not m.rowNodes.DoesExist("seasons") then return
    row = m.rowNodes.seasons.node
    count = row.getChildCount()
    placed = count > 0 and row.getChild(count - 1).kind = "askMore"
    if placed and m.askMore = invalid then row.removeChildIndex(count - 1)
    if not placed and m.askMore <> invalid then nodesAppend(row, [m.askMore])
end sub

' The summary changed: the requests asked for, if they weren't yet;
' else whether more may be asked for.
sub onSummary()
    if m.item = invalid then return
    if m.requestAsks = 0
        askItemRequest()
    else
        showItemRequest()
    end if
end sub

' Requests changed: this title's (or many) are asked for again.
sub onRequestsChanged()
    change = m.top.requestsChanged
    tmdbId = httpNumber(change.tmdbId, 0)
    if tmdbId > 0 and m.itemRequest <> invalid and httpNumber(m.itemRequest.tmdb_id, 0) <> tmdbId then return
    askItemRequest()
end sub

' --- The buttons ---

sub onButton(event as object)
    if m.detail = invalid then return
    action = m.detail.actions[event.getData()]
    if action = "resume" or action = "start"
        startMs = 0
        if action = "resume" then startMs = m.detail.positionMs
        ' The player has the item already: one request less before it plays.
        ' It plays the version the page shows, as it is.
        params = { itemId: m.detail.itemId, startMs: startMs, item: m.item }
        file = playingFile()
        if file <> invalid then params.fileId = file.id
        uiNavigate({ to: "player", params: params })
    else if action = "playNext"
        if m.onDeck = invalid then return
        tile = contentTile(m.onDeck, m.global.session.server, true)
        uiNavigate({ to: "player", params: { itemId: tile.itemId, startMs: playerStartOf(tile.positionMs, tile.durationMs) } })
    else if action = "episodes"
        uiNavigate({ to: "show", params: { showId: m.detail.itemId, seasonId: 0 } })
    else if action = "trailer"
        ' From its start, as on the other TVs.
        uiNavigate({ to: "player", params: { itemId: m.detail.trailerId, startMs: 0 } })
    else if action = "tracks"
        openTracks()
    else if action = "more"
        openMore()
    else
        titleAction(action)
    end if
end sub

' What the title's tile would do with the Options key: mark it, My List,
' Add to playlist, Go to show or season.
sub titleAction(action as string)
    uiTitleAction({ itemId: m.detail.itemId, kind: m.detail.kind, parentId: m.detail.seasonId, grandparentId: m.detail.showId }, action)
end sub

' --- The panel ---

' More: what is used less, in a menu over the right of the page, as on the
' other TVs: the profile's rating, Go to show and Go to season, Media info,
' Add to playlist.
sub openMore()
    labels = []
    for each entry in m.detail.more
        labels.Push(entry.label)
    end for
    showMenu("more", t("common.actions.more"), labels)
end sub

' A menu; the entry in focus stays in focus as it shows again.
sub showMenu(kind as string, title as string, labels as object)
    at = 0
    if m.panelKind = kind or m.panelBack = kind then at = m.menu.itemFocused
    items = []
    for each label in labels
        items.Push({ title: label })
    end for
    m.panelKind = kind
    m.panelBack = ""
    m.panelTitle.text = title
    m.menu.content = nodesContent(items)
    if at > 0 and at < items.Count() then m.menu.jumpToItem = at
    m.choices.visible = false
    m.info.visible = false
    m.facts.visible = false
    m.menu.visible = true
    m.panel.visible = true
    m.menu.setFocus(true)
end sub

' The choices of a menu's entry, the current one checked and focused; Back
' goes to the menu named back ("" closes the panel). tags: a muted word at
' the end of each row ("" for none), as the default version's "Default".
sub showChoices(kind as string, title as string, labels as object, values as object, current as integer, back as string, tags = invalid as dynamic)
    items = []
    for i = 0 to labels.Count() - 1
        item = { title: labels[i], checked: i = current }
        if tags <> invalid and i < tags.Count() and tags[i] <> "" then item.value = tags[i]
        items.Push(item)
    end for
    m.panelKind = kind
    m.panelBack = back
    m.panelValues = values
    m.panelTitle.text = title
    m.choices.content = nodesContent(items)
    if current > 0 then m.choices.jumpToItem = current
    m.menu.visible = false
    m.info.visible = false
    m.facts.visible = false
    m.choices.visible = true
    m.panel.visible = true
    m.choices.setFocus(true)
end sub

' Media info: each file and every stream in full (Media.brs), as on the
' other TVs, in a sheet that Up and Down scroll; Back goes back to More.
sub showInfo()
    m.panelKind = "info"
    m.panelBack = "more"
    m.panelTitle.text = t("titles.page.mediaInfo")
    m.facts.fromTop = true
    m.facts.lines = mediaInfoSheet(m.item)
    m.menu.visible = false
    m.choices.visible = false
    m.info.visible = false
    m.facts.visible = true
    m.panel.visible = true
    m.facts.setFocus(true)
end sub

' Details: the whole summary, then who made the title, its original
' title, when it came out, its studio and how often it was played, as on
' Android TV, in text that Up and Down scroll; Back goes back to More.
sub showAbout()
    m.panelKind = "info"
    m.panelBack = "more"
    m.panelTitle.text = t("titles.page.about")
    m.info.text = contentAbout(m.item, CreateObject("roDateTime").AsSeconds(), fmtZoneSeconds())
    m.menu.visible = false
    m.choices.visible = false
    m.facts.visible = false
    m.info.visible = true
    m.panel.visible = true
    m.info.setFocus(true)
end sub

' The page under the panel is drawn only where the panel leaves it, at
' its left: the panel is opaque, and drawing the whole page beneath it
' too held its scrolling near 40 fps. Without the panel, the whole screen:
' a Roku draws nothing inside a clippingRect of [0, 0, 0, 0] (brs-node
' draws all), which left the page blank once a panel closed.
sub onPanel()
    if m.panel.visible
        m.under.clippingRect = [0, 0, 720, 1080]
    else
        m.under.clippingRect = [0, 0, 1920, 1080]
    end if
end sub

sub closePanel()
    m.panel.visible = false
    m.panelKind = ""
    m.panelBack = ""
    if m.buttons.visible
        m.buttons.setFocus(true)
    else
        m.top.setFocus(true)
    end if
end sub

sub onMenu(event as object)
    at = event.getData()
    if m.panelKind = "tracks"
        if at >= 0 and at < m.trackKinds.Count() then openTrackChoices(m.trackKinds[at], "tracks")
        return
    end if
    if m.panelKind <> "more" or at < 0 or at >= m.detail.more.Count() then return
    action = m.detail.more[at].action
    if action = "rate"
        labels = []
        values = []
        for stars = 0 to 5
            labels.Push(contentStarsLabel(stars))
            values.Push(stars)
        end for
        showChoices("rating", t("titles.page.yourRating"), labels, values, m.detail.stars, "more")
        return
    end if
    if action = "info"
        showInfo()
        return
    end if
    if action = "about"
        showAbout()
        return
    end if
    closePanel()
    titleAction(action)
end sub

sub onChoice(event as object)
    at = event.getData()
    if at < 0 or at >= m.panelValues.Count() then return
    kind = m.panelKind
    if kind = "rating"
        rate(m.panelValues[at])
        openMore()
    else if kind = "version" or kind = "audio" or kind = "subtitles"
        if kind = "version"
            chooseVersion(m.panelValues[at])
        else
            pickTrack(kind, m.panelValues[at])
        end if
        if m.panelBack = "tracks"
            openTracks()
        else
            closePanel()
        end if
    end if
end sub

' Back from an entry's choices to its menu, else the panel closes.
sub goBackInPanel()
    if m.panelBack = "more"
        openMore()
    else if m.panelBack = "tracks"
        openTracks()
    else
        closePanel()
    end if
end sub

' --- Audio and subtitles ---

' The file the page shows and Play plays (Versions.brs): the version
' chosen on this page; else the one that plays best on this Roku, of the
' cut of the one picked last, else of the movie's default, when there is
' one.
function playingFile() as dynamic
    if m.item = invalid then return invalid
    if m.caps = invalid and httpArray(m.item.files).Count() > 1 then m.caps = capsBuild(CreateObject("roDeviceInfo"))
    return versionChoose(m.item, m.fileId, m.caps)
end function

' The title's versions, the one the page shows checked.
function pageVersions() as object
    file = playingFile()
    fileId = invalid
    if file <> invalid then fileId = file.id
    return mediaVersions(m.item, fileId)
end function

' The title's versions (several files), and the file's audio (two tracks
' or more) and subtitles (any), as on the other TVs: each an entry saying
' what plays; the tracks chosen are saved at once. With only one of them
' its choices open at once.
sub openTracks()
    versions = pageVersions()
    tracks = mediaTracks(playingFile())
    labels = []
    m.trackKinds = []
    if versions.values.Count() > 1
        labels.Push(t("titles.page.versionIs", { value: versions.labels[versions.current] }))
        m.trackKinds.Push("version")
    end if
    if tracks.audio.labels.Count() > 0
        labels.Push(t("titles.page.audioIs", { value: tracks.audio.labels[tracks.audio.current] }))
        m.trackKinds.Push("audio")
    end if
    if tracks.subtitles.labels.Count() > 0
        labels.Push(t("titles.page.subtitlesIs", { value: tracks.subtitles.labels[tracks.subtitles.current] }))
        m.trackKinds.Push("subtitles")
    end if
    if m.trackKinds.Count() > 1
        showMenu("tracks", t("titles.actions.audioAndSubtitles"), labels)
    else if m.trackKinds.Count() = 1
        openTrackChoices(m.trackKinds[0], "")
    end if
end sub

sub openTrackChoices(kind as string, back as string)
    if kind = "version"
        versions = pageVersions()
        showChoices("version", t("titles.page.version"), versions.labels, versions.values, versions.current, back, versions.tags)
        return
    end if
    tracks = mediaTracks(playingFile())
    if kind = "audio"
        showChoices("audio", t("titles.page.audio"), tracks.audio.labels, tracks.audio.values, tracks.audio.current, back)
    else
        showChoices("subtitles", t("titles.page.subtitles"), tracks.subtitles.labels, tracks.subtitles.values, tracks.subtitles.current, back)
    end if
end sub

' PUT /api/items/{id}/streams, as on the other TVs: audio picked here
' (Automatic as none) goes with the subtitles shown; subtitles picked go
' with the audio picked here, else leave the audio as it was picked. The
' page, and Play pressed at once, start with them; the page is asked for
' again for the server's word on them.
sub pickTrack(kind as string, index as integer)
    file = playingFile()
    if file = invalid then return
    subtitle = Int(httpNumber(file.selected_subtitle, -1))
    if kind = "audio"
        m.audioPick = index
    else
        subtitle = index
    end if
    mediaPick(m.item, file.id, m.audioPick, subtitle)
    body = tracksStreamsBody(file.id, m.audioPick, subtitle)
    uiRequest({ method: "PUT", path: "/api/items/" + urlValue(m.item.id) + "/streams", jsonText: FormatJson(body) }, "onTracksSaved")
end sub

' Play plays the version chosen (file_id in POST /api/playback), its
' tracks as the server picks them. PUT /api/items/{id}/version remembers
' it, as on the other apps, so the title plays it next time; the page
' keeps showing it whatever the answer.
sub chooseVersion(fileId as dynamic)
    m.fileId = fileId
    m.audioPick = -2
    if m.item <> invalid then uiRequest({ method: "PUT", path: "/api/items/" + urlValue(m.item.id) + "/version", json: { file_id: fileId } }, "onVersionSaved")
end sub

sub onVersionSaved(event as object)
    answer = event.getData()
    if not answer.ok and not uiFailed(answer) then uiMessage(t("common.states.failed"), [answer.message])
end sub

sub onTracksSaved(event as object)
    answer = event.getData()
    if not answer.ok and not uiFailed(answer) then uiMessage(t("common.states.failed"), [answer.message])
    if m.item <> invalid then uiGet("/api/items/" + urlValue(m.item.id), "onDetail")
end sub

' --- Your rating ---

' PUT /api/items/{id}/rating: 2 to 10 (half stars), null for none. More
' says it at once, and again as it was if the server refuses.
sub rate(stars as integer)
    if stars < 0 or stars > 5 or m.item = invalid then return
    before = m.detail.stars
    rating = invalid
    if stars > 0 then rating = stars * 2
    showRating(rating)
    uiRequest({ method: "PUT", path: "/api/items/" + urlValue(m.item.id) + "/rating", json: { rating: rating }, before: before }, "onRated")
end sub

sub onRated(event as object)
    answer = event.getData()
    if answer.ok then return
    before = event.getRoSGNode().spec.before
    rating = invalid
    if before > 0 then rating = before * 2
    showRating(rating)
    if not uiFailed(answer) then uiMessage(t("common.states.failed"), [answer.message])
end sub

sub showRating(rating as dynamic)
    state = httpObject(m.item.user_state)
    if state = invalid
        state = {}
        m.item.user_state = state
    end if
    state.rating = rating
    showDetail()
end sub

' Down from the buttons goes to the rows, up from the first row back; the
' Options key on a title of the rows offers what can be done with it. Back
' or Left closes the panel (an entry's choices go back to its menu), and
' keys its lists leave go nowhere else.
function onKeyEvent(key as string, press as boolean) as boolean
    if not press then return false
    if m.panel.visible
        if key = "back" or key = "left" then goBackInPanel()
        return true
    end if
    if key = "down" and not m.rows.isInFocusChain() and m.rows.visible
        focusRows(true)
        return true
    end if
    if (key = "up" or key = "back") and m.rows.isInFocusChain()
        focusRows(false)
        return true
    end if
    ' Play on the buttons does what the first does (Resume, Play).
    if key = "play" and m.buttons.isInFocusChain() and m.buttons.visible
        m.buttons.chosen = 0
        return true
    end if
    if key = "play" and m.rows.isInFocusChain()
        position = m.rows.rowItemFocused
        row = m.rows.content.getChild(position[0])
        if row <> invalid then uiPlayTile(row.getChild(position[1]))
        return true
    end if
    if key = "options" and m.rows.isInFocusChain()
        position = m.rows.rowItemFocused
        row = m.rows.content.getChild(position[0])
        if row <> invalid then uiTileOptions(row.getChild(position[1]), false)
        return true
    end if
    ' The title's own: Add to playlist besides what its buttons do.
    if key = "options" and m.detail <> invalid
        uiTileOptions({ itemId: m.detail.itemId, kind: m.detail.kind, title: m.detail.heading, watched: m.detail.watched, parentId: m.detail.seasonId, grandparentId: m.detail.showId }, false)
        return true
    end if
    return false
end function
