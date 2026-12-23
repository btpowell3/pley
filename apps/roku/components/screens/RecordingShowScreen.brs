' A show's recordings (GET /api/live/recordings, its group's; the task
' builds the rows): asked for again each time the page shows, as playing
' one moves on where it stopped, and as they change elsewhere. With none
' left, the page closes, back to Live TV's recordings.

sub init()
    m.title = m.top.findNode("title")
    m.count = m.top.findNode("count")
    m.episodes = m.top.findNode("episodes")
    m.message = m.top.findNode("message")
    m.retry = m.top.findNode("retry")
    m.message.text = t("common.states.loading")
    m.retry.buttons = [t("common.actions.tryAgain")]
    m.started = false
    ' Which asking the answer must be for.
    m.asked = 0
    m.episodes.observeField("itemSelected", "onEpisode")
    m.retry.observeField("buttonSelected", "onRetry")
    m.top.observeField("active", "onActive")
    m.top.observeField("recordingsChanged", "onChanged")
end sub

sub onActive()
    if not m.top.active then return
    if not m.started
        m.started = true
        m.title.text = httpString(m.top.params.title)
    end if
    if m.episodes.content <> invalid and m.episodes.content.getChildCount() > 0
        m.episodes.setFocus(true)
    else if m.retry.visible
        m.retry.setFocus(true)
    else
        m.top.setFocus(true)
    end if
    load()
end sub

sub onChanged()
    if m.top.active then load()
end sub

sub load()
    m.asked = m.asked + 1
    uiRequest({ method: "GET", path: "/api/live/recordings", build: "recordingShow", group: httpString(m.top.params.group), asked: m.asked }, "onLoaded")
end sub

sub onLoaded(event as object)
    request = event.getRoSGNode()
    if request.spec.asked <> m.asked then return
    answer = event.getData()
    shown = m.episodes.content <> invalid and m.episodes.content.getChildCount() > 0
    if not answer.ok
        ' Asked for again: the episodes stay as they were.
        if shown or uiFailed(answer) then return
        said = recRefused(answer)
        showMessage(said.text, said.retry)
        return
    end if
    data = answer.data
    if data.shown = 0 or request.content = invalid
        ' Under the player, it closes back from it, asking again then.
        if m.top.active then uiNavigate({ back: true })
        return
    end if
    if data.title <> "" then m.title.text = data.title
    m.count.text = t("livetv.recordings.episodes", { count: data.episodeCount })
    ' The focus stays on the same recording, or in its place.
    focusedId = invalid
    at = 0
    if shown and m.episodes.itemFocused >= 0
        at = m.episodes.itemFocused
        focused = m.episodes.content.getChild(at)
        if focused <> invalid then focusedId = focused.recordingId
    end if
    m.episodes.content = request.content
    m.episodes.jumpToItem = recFocusRow(request.content.getChildren(-1, 0), focusedId, at)
    hadFocus = m.retry.isInFocusChain() or m.top.hasFocus()
    m.message.visible = false
    m.retry.visible = false
    m.episodes.visible = true
    if hadFocus then m.episodes.setFocus(true)
end sub

' What shows in place of the episodes, with Try again (retry).
sub showMessage(text as string, retry as boolean)
    if m.episodes.isInFocusChain() then m.top.setFocus(true)
    m.episodes.visible = false
    m.message.text = text
    m.message.visible = true
    m.retry.visible = retry
    if retry and m.top.hasFocus() then m.retry.setFocus(true)
end sub

sub onRetry()
    m.retry.visible = false
    m.top.setFocus(true)
    m.message.text = t("common.states.loading")
    load()
end sub

' OK on an episode plays it, never through its item's page.
sub onEpisode(event as object)
    if m.episodes.content = invalid then return
    nav = recNav(m.episodes.content.getChild(event.getData()))
    if nav <> invalid then uiNavigate(nav)
end sub

' Play plays the episode in focus too.
function onKeyEvent(key as string, press as boolean) as boolean
    if press and key = "play" and m.episodes.isInFocusChain() and m.episodes.content <> invalid
        nav = recNav(m.episodes.content.getChild(m.episodes.itemFocused))
        if nav <> invalid then uiNavigate(nav)
        return true
    end if
    return false
end function
