' An album (GET /api/items/{id}, its tracks /children): Play, Shuffle and
' OK on a track hand its tracks to the music player and open Now Playing;
' as on the other TVs, Go to artist opens its artist's page, and Now
' playing goes back to the music while it plays.
' On several discs, each disc's tracks are under its heading, a row of
' the list that the focus passes over (lib/Music.brs, musicDiscRows).
' params: { id, title (shown until the server answers), trackId (the
' track to focus, from a search) }.

sub init()
    m.backdrop = m.top.findNode("backdrop")
    m.cover = m.top.findNode("cover")
    m.title = m.top.findNode("title")
    m.column = m.top.findNode("column")
    m.artistName = m.top.findNode("artist")
    m.artistName.font = uiType("label")
    m.line = m.top.findNode("line")
    m.buttons = m.top.findNode("buttons")
    m.tracks = m.top.findNode("tracks")
    m.message = m.top.findNode("message")
    m.message.text = t("common.states.loading")
    m.started = false
    m.album = invalid
    m.queue = []
    ' The row of the track that had the focus last, which says which way
    ' it was going when it lands on a heading.
    m.trackRow = 0
    m.lastFocus = m.buttons
    ' What the buttons do, in their order: "play", "shuffle", "artist",
    ' "nowPlaying".
    m.actions = []
    showButtons()
    m.buttons.observeField("chosen", "onButton")
    m.labelsShown = ""
    m.tracks.observeField("itemSelected", "onTrack")
    m.tracks.observeField("itemFocused", "onTrackFocused")
    ' The music player is followed while the page shows, for the track
    ' playing (markPlaying).
    m.watchingMusic = false
    m.top.observeField("active", "onActive")
end sub

sub onActive()
    watchMusic(m.top.active)
    if not m.top.active
        m.lastFocus = m.buttons
        if m.tracks.isInFocusChain() then m.lastFocus = m.tracks
        return
    end if
    uiChangesSince()
    if m.started
        ' Now playing comes and goes with the music.
        showButtons()
        markPlaying()
        if m.lastFocus.isSameNode(m.tracks)
            focusTracks()
        else if m.buttons.visible
            m.buttons.setFocus(true)
        end if
        return
    end if
    m.started = true
    ' Out of the column until the album says whose it is (made, the scene
    ' has given it the theme's colors).
    m.column.removeChild(m.artistName)
    m.title.text = httpSentence(m.top.params.title)
    m.top.setFocus(true)
    path = "/api/items/" + urlValue(m.top.params.id)
    uiGet(path, "onAlbum")
    uiRequest({ method: "GET", path: path + "/children", build: "tracks" }, "onTracks")
end sub

' Tracks have no watched marks or My List: only Add to playlist is
' offered here, which changes nothing shown.
sub onTitleChanged(change as object)
    m.lastChange = change
end sub

sub onAlbum(event as object)
    answer = event.getData()
    if not answer.ok or answer.data = invalid
        if not uiFailed(answer) then m.message.text = answer.message
        return
    end if
    m.album = answer.data
    m.title.text = httpSentence(m.album.title)
    showLine()
    showButtons()
    image = contentTileImage(m.album, m.global.session.server, false, 440)
    agent = m.top.getScene().getHttpAgent()
    m.cover.setHttpAgent(agent)
    m.cover.uri = image
    m.backdrop.setHttpAgent(agent)
    m.backdrop.uri = image
end sub

' The artist on a line of their own and the year, tracks and length under
' it, as Android TV's: on one line they ran to two, a length broken across
' them.
sub showLine()
    if m.album = invalid then return
    m.line.text = musicAlbumLine(m.album, m.queue)
    artist = httpSentence(m.album.parent_title)
    m.artistName.text = artist
    placed = m.column.getChildCount() = 4
    if artist <> "" and not placed
        m.column.insertChild(m.artistName, 1)
        m.column.itemSpacings = [8, 6, 40]
    else if artist = "" and placed
        m.column.removeChild(m.artistName)
        m.column.itemSpacings = [12, 40]
    end if
end sub

sub onTracks(event as object)
    answer = event.getData()
    if not answer.ok
        if not uiFailed(answer) then m.message.text = answer.message
        return
    end if
    m.queue = answer.data.queue
    m.tracks.content = event.getRoSGNode().content
    ' Up and Down pass the discs' headings in one jump (QuickList's
    ' passOver): a Roku shows no focus on a track reached by a second jump.
    headings = []
    for i = 0 to m.tracks.content.getChildCount() - 1
        if trackAt(i) < 0 then headings.Push(i)
    end for
    m.tracks.passOver = headings
    markPlaying()
    showLine()
    if m.queue.Count() = 0
        m.message.text = t("titles.music.noTracks")
        return
    end if
    m.message.visible = false
    m.buttons.visible = true
    wanted = httpNumber(m.top.params.trackId, 0)
    row = -1
    for i = 0 to m.tracks.content.getChildCount() - 1
        at = trackAt(i)
        if at >= 0 and m.queue[at].itemId = wanted then row = i
    end for
    if not m.top.isInFocusChain() then return
    if row >= 0
        m.tracks.jumpToItem = row
        m.tracks.setFocus(true)
    else
        m.buttons.setFocus(true)
    end if
end sub

sub watchMusic(on as boolean)
    if on = m.watchingMusic then return
    music = m.global.music
    for each field in ["track", "state"]
        if on
            music.observeFieldScoped(field, "markPlaying")
        else
            music.unobserveFieldScoped(field)
        end if
    end for
    m.watchingMusic = on
end sub

' The album's track playing marked, as Android TV's: its row on a wash,
' its title in the accent. A row whose mark changes is a new node, which
' the list draws again.
sub markPlaying()
    content = m.tracks.content
    if content = invalid then return
    music = m.global.music
    playing = -1
    if music.state <> "stopped" and music.track <> invalid then playing = music.track.itemId
    for i = 0 to content.getChildCount() - 1
        row = content.getChild(i)
        marked = row.hasField("current") and row.current = true
        current = false
        if row.kind <> "disc" then current = row.itemId = playing
        if marked <> current
            fresh = CreateObject("roSGNode", "ContentNode")
            nodesFill(fresh, { title: row.title, subtitle: row.subtitle, duration: row.duration, itemId: row.itemId, kind: row.kind, at: row.at, current: current })
            content.replaceChild(fresh, i)
        end if
    end for
end sub

' The place among the album's tracks of the list's row; -1 for a disc's
' heading.
function trackAt(row as integer) as integer
    node = m.tracks.content.getChild(row)
    if node = invalid then return -1
    return node.at
end function

' A disc's heading passes the focus on: to the track beyond it, the way
' the focus was going, or back to the first track from the top, where
' something lands the focus on one (Up and Down pass them themselves).
sub onTrackFocused(event as object)
    row = event.getData()
    if row < 0 or m.tracks.content = invalid then return
    if trackAt(row) >= 0
        m.trackRow = row
        return
    end if
    beyond = row + 1
    if row < m.trackRow and row > 0 then beyond = row - 1
    if beyond >= m.tracks.content.getChildCount() then beyond = row - 1
    if beyond >= 0 then m.tracks.jumpToItem = beyond
end sub

' The tracks take the focus, never on a heading.
sub focusTracks()
    m.tracks.setFocus(true)
    if trackAt(m.tracks.itemFocused) < 0 then m.tracks.jumpToItem = m.tracks.itemFocused + 1
end sub

' The album from its track at, or shuffled: from any track, the others
' after it in a random order. The music player keeps the album's order
' for Previous and Stop shuffling.
sub play(at as integer, shuffled as boolean)
    if m.queue.Count() = 0 then return
    if shuffled then at = Rnd(m.queue.Count()) - 1
    m.global.music.play = { queue: m.queue, at: at, shuffled: shuffled }
    uiNavigate({ to: "nowPlaying" })
end sub

' Play and Shuffle, Go to artist once the album says whose it is, and Now
' playing while music plays; the focus stays on the button it was on.
sub showButtons()
    actions = ["play", "shuffle"]
    labels = [t("common.actions.play"), t("titles.actions.shuffle")]
    if m.album <> invalid and httpNumber(m.album.parent_id, 0) > 0
        actions.Push("artist")
        labels.Push(t("titles.actions.goToArtist"))
    end if
    if m.global.music.state <> "stopped"
        actions.Push("nowPlaying")
        labels.Push(t("titles.actions.nowPlaying"))
    end if
    m.actions = actions
    if FormatJson(labels) <> m.labelsShown
        m.labelsShown = FormatJson(labels)
        focused = m.buttons.focusIndex
        hadFocus = m.buttons.isInFocusChain()
        m.buttons.chips = contentActionChips(labels, actions)
        contentKeepChip(m.buttons, focused, hadFocus)
    end if
end sub

sub onButton(event as object)
    action = m.actions[event.getData()]
    if action = "artist"
        uiNavigate({ to: "artist", params: { id: httpNumber(m.album.parent_id, 0), title: httpSentence(m.album.parent_title) } })
    else if action = "nowPlaying"
        uiNavigate({ to: "nowPlaying" })
    else
        play(0, action = "shuffle")
    end if
end sub

sub onTrack(event as object)
    at = trackAt(event.getData())
    if at >= 0 then play(at, false)
end sub

' Right from the buttons goes to the tracks, left back; the Options key on
' a track adds it to a playlist.
function onKeyEvent(key as string, press as boolean) as boolean
    if not press then return false
    hasTracks = m.queue.Count() > 0
    if key = "right" and m.buttons.isInFocusChain() and hasTracks
        focusTracks()
        return true
    end if
    if key = "left" and m.tracks.isInFocusChain()
        m.buttons.setFocus(true)
        return true
    end if
    if key = "options" and hasTracks
        if m.tracks.isInFocusChain()
            at = trackAt(m.tracks.itemFocused)
            if at < 0 then return true
            track = m.queue[at]
            uiTileOptions({ itemId: track.itemId, kind: "track", title: track.title }, false)
        else if m.album <> invalid
            uiTileOptions({ itemId: m.album.id, kind: "album", title: httpSentence(m.album.title) }, false)
        end if
        return true
    end if
    return false
end function
