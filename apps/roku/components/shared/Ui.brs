' Helpers of the screens, on the render thread. Requests go to the API
' task (never roUrlTransfer here); pictures and video carry the server's
' token in their HTTP agent.

' Sends spec to the API task. callback, a function of this component, gets
' the answer as its event's data: { ok, status, data, error, message }.
' With spec.build, the task also builds the list's ContentNodes and puts
' them in the request's content before the answer.
function uiRequest(spec as object, callback as string) as object
    request = CreateObject("roSGNode", "ApiRequest")
    request.spec = spec
    if m.uiDevice = invalid then m.uiDevice = CreateObject("roDeviceInfo")
    request.ticket = m.uiDevice.GetRandomUUID()
    if callback <> "" then request.observeField("result", callback)
    m.global.api.request = request
    return request
end function

function uiGet(path as string, callback as string) as object
    return uiRequest({ method: "GET", path: path }, callback)
end function

' An HTTP agent for the server's pictures, playlists, segments and
' subtitles: the app's User-Agent and the access token, which never goes
' in an address. Without withToken, for what anyone may fetch.
function uiHttpAgent(withToken = true as boolean) as object
    session = m.global.session
    agent = CreateObject("roHttpAgent")
    agent.AddHeader("User-Agent", session.userAgent)
    if withToken and session.accessToken <> "" then agent.AddHeader("Authorization", "Bearer " + session.accessToken)
    if LCase(Left(session.server, 8)) = "https://" then agent.SetCertificatesFile("common:/certs/ca-bundle.crt")
    return agent
end function

' A title page's backdrop under its rows while they have the focus: the
' backdrop alone and faint, in place of the scrim and fade with a shade over
' them all, three layers over the whole screen fewer to draw a frame (they
' held a page of rows near 40 fps). screen has "backdrop", "scrim" and "fade".
sub uiDimBackdrop(screen as object, faint as boolean)
    backdrop = screen.findNode("backdrop")
    if faint then backdrop.opacity = 0.18 else backdrop.opacity = 1
    screen.findNode("scrim").visible = not faint
    screen.findNode("fade").visible = not faint
end sub

' Puts a group of buttons' highlight (PillButtons) back on index once its
' buttons changed, which starts them from the first. Where the group had
' no focus (hadFocus, read before the buttons changed) the index waits
' until it has the focus again, so coming back to a page whose buttons
' changed meanwhile finds the button left. Changed buttons can take the
' focus away with the old ones: a group that had it gets it back, on its
' first button too.
sub uiKeepButton(group as object, index as integer, hadFocus as boolean)
    if hadFocus and not group.isInFocusChain() and group.buttons.Count() > 0 then group.setFocus(true)
    if index <= 0 or index >= group.buttons.Count() then return
    if hadFocus
        group.focusButton = index
        return
    end if
    if not group.hasField("keptButton") then group.addField("keptButton", "integer", false)
    if group.keptButton <= 0 then group.observeFieldScoped("focusedChild", "uiKeptButtonFocus")
    group.keptButton = index
end sub

' A group whose buttons changed without the focus has it again: the
' highlight goes back on the button left (uiKeepButton).
sub uiKeptButtonFocus(event as object)
    group = event.getRoSGNode()
    if not group.isInFocusChain() then return
    group.unobserveFieldScoped("focusedChild")
    index = group.keptButton
    group.keptButton = 0
    if index > 0 and index < group.buttons.Count() then group.focusButton = index
end sub

' Asks the scene for a screen: { to, params, reset, replace }, or
' { back: true }.
sub uiNavigate(nav as object)
    m.top.navigate = nav
end sub

' Opens what a tile stands for (a ContentNode, or its fields).
sub uiOpenTile(tile as dynamic)
    if tile = invalid then return
    nav = navForTile(tile)
    if nav <> invalid then uiNavigate(nav)
end sub

' The remote's Play key on a tile (navPlayTile).
sub uiPlayTile(tile as dynamic)
    if tile = invalid then return
    nav = navPlayTile(tile)
    if nav <> invalid then uiNavigate(nav)
end sub

' The server doesn't answer: this screen gives way to one that says so,
' with Try again (this screen again, or retry) and Switch server. A covered
' screen leaves it be; it asks again when it shows. reason "another": what
' answers at the address couldn't prove it is the server.
sub uiUnreachable(retry = invalid as dynamic, reason = "" as string)
    if not m.top.active then return
    if retry = invalid then retry = { to: m.top.route, params: m.top.params }
    uiNavigate({ to: "unreachable", replace: true, params: { retry: retry, reason: reason } })
end sub

' What a failed answer leads to: true when it was handled here (the server
' doesn't answer, the sign-in ended and the scene shows sign-in, or the
' request was the profile's before a switch, and the screens start again).
function uiFailed(answer as object) as boolean
    if answer.error = "network"
        reason = ""
        if GetInterface(answer.reason, "ifString") <> invalid then reason = answer.reason
        uiUnreachable(invalid, reason)
        return true
    end if
    return answer.error = "signed_out" or answer.error = "profile_changed"
end function

' Roku's launch beacon, once: the first screen can be used. Launched with
' a deep link, the app holds it (the scene's launchHeld) until what the
' link names plays, as Roku asks: its launch is measured to the playback,
' not to the Home under the player.
sub uiLaunched()
    scene = m.top.getScene()
    if scene.launched then return
    scene.launchReady = true
    if scene.launchHeld then return
    scene.launched = true
    scene.signalBeacon("AppLaunchComplete")
end sub

' Playback started (a player's video plays, Now Playing shows): the
' launch beacon held for a deep link goes now.
sub uiLaunchPlayed()
    scene = m.top.getScene()
    if not scene.launchHeld then return
    scene.launchHeld = false
    if scene.launched then return
    scene.launched = true
    scene.signalBeacon("AppLaunchComplete")
end sub

' The deep link ended without playing (dropped, nothing to play, its
' player closed first): the launch beacon goes as it would have without
' the link, now if the first screen is ready.
sub uiLaunchFree()
    scene = m.top.getScene()
    if not scene.launchHeld then return
    scene.launchHeld = false
    if scene.launchReady then uiLaunched()
end sub

' What picks the language shown (I18n.brs's i18nShown and i18nRow): the
' sign-in's and the server's, the Roku's own and the one picked on it.
function uiLanguageFacts() as object
    session = m.global.session
    scene = m.top.getScene()
    if scene = invalid then scene = m.top
    refused = scene.languageRefused
    if refused = invalid then refused = ""
    return {
        signedIn: session.signedIn,
        accountHeard: session.accountHeard,
        account: session.accountLanguage,
        server: session.server,
        serverHeard: session.serverHeard,
        serverLanguage: session.serverLanguage,
        refused: refused <> "" and refused = session.server,
        device: CreateObject("roDeviceInfo").GetCurrentLocale(),
        choice: CreateObject("roRegistrySection", "language").Read("choice")
    }
end function

' A dialog in Pley's look (shared/DialogCard), of kind "message",
' "keyboard" (words typed) or "pin": uiShowDialog shows it once its fields
' are set. Roku's own dialogs draw in the Roku's font and colors.
function uiDialog(kind = "message" as string) as object
    dialog = CreateObject("roSGNode", "DialogCard")
    dialog.kind = kind
    return dialog
end function

' Shows a dialog over everything, the scene's: the focus is in it until it
' closes, then back where it was.
sub uiShowDialog(dialog as object)
    m.top.getScene().dialogCard = dialog
end sub

' The dialog shown last (it may have closed since), or invalid.
function uiShownDialog() as dynamic
    return m.top.getScene().dialogCard
end function

' A message with an OK button.
sub uiMessage(title as string, lines as object)
    dialog = uiDialog()
    dialog.title = title
    dialog.message = lines
    dialog.buttons = [t("common.actions.ok")]
    dialog.observeField("buttonSelected", "uiCloseDialog")
    uiShowDialog(dialog)
end sub

sub uiCloseDialog()
    dialog = uiShownDialog()
    if dialog <> invalid then dialog.close = true
end sub

' Notes a change to a title ({ itemId, action, … }: watched, unwatched,
' listAdd, listRemove, hide, played) for the screens that show it, the
' latest 30 kept on the scene; the change comes back with its count.
function uiNoteChange(change as object) as object
    scene = m.top.getScene()
    change.count = scene.changeCount + 1
    kept = []
    ' A Roku leaves an array field unset (invalid) until something sets it.
    for each earlier in httpArray(scene.changes)
        if earlier.count > change.count - 30 then kept.Push(earlier)
    end for
    kept.Push(change)
    scene.changes = kept
    scene.changeCount = change.count
    return change
end function

' Notes that a title's request changed, here or elsewhere ({ key
' ("movie:603"), status (DiscoverTitle's), libraryId }): the screens
' showing its tile give it its badge (the scene hands it to them).
sub uiNoteRequest(note as object)
    m.top.getScene().requestNote = note
end sub

' The changes noted since this screen last asked (none the first time).
function uiChangesSince() as object
    scene = m.top.getScene()
    if m.changesSeen = invalid then m.changesSeen = scene.changeCount
    out = []
    for each change in httpArray(scene.changes)
        if change.count > m.changesSeen then out.Push(change)
    end for
    m.changesSeen = scene.changeCount
    return out
end function

' A problem page's words under its title (problem: the LayoutGroup of the
' title, the words and the buttons): without any, the label leaves the
' group, whose empty line held the buttons a line further down.
sub uiProblemWords(problem as object, words as object, text as string)
    words.text = text
    inside = problem.getChildCount() = 3
    if text = "" and inside
        problem.removeChild(words)
        problem.itemSpacings = [48]
    else if text <> "" and not inside
        problem.insertChild(words, 1)
        problem.itemSpacings = [20, 48]
    end if
end sub
