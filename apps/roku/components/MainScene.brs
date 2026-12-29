sub init()
    m.top.backgroundUri = ""
    ' The theme picked on this Roku (Appearance), before anything is drawn
    ' in it: the one shown last (the profile signed in at the last start's,
    ' or Midnight) until the first screen says whether it is inside a
    ' profile (themeForRoute).
    m.appearance = CreateObject("roRegistrySection", "appearance")
    m.global.addFields({ theme: "", accent: "", colors: {}, playerColors: {}, shapes: {}, sentinels: themeSentinels() })
    m.backdrop = m.top.findNode("backdrop")
    m.over = m.top.findNode("over")
    pick = themeFor(m.appearance, "", 0, false)
    showTheme(pick.theme, pick.accent)
    ' The profile chosen in "Who's watching?", until the server says who
    ' is signed in (onThemeProfile).
    m.profileHint = 0
    m.top.observeField("themeChoice", "onThemeChoice")
    m.screens = m.top.findNode("screens")
    m.stack = []
    ' The language shown (I18n.brs): the one shown last until what picks it
    ' is heard, so nothing flashes at a start.
    m.languages = CreateObject("roRegistrySection", "language")
    ' Nothing picks another until the API task has said, at boot, which
    ' server and sign-in the app starts with.
    m.booted = false
    m.global.addFields({ language: i18nAtStart(m.languages.Read("shown"), CreateObject("roDeviceInfo").GetCurrentLocale()) })
    ' Settings' Date format and Time format, this Roku's (Format.brs):
    ' Settings keeps them in the registry and sets them here as they are
    ' picked; a screen made with others is made again as it shows (stale).
    ' Automatic writes the server's default (the session's), below.
    dates = CreateObject("roRegistrySection", "dates")
    m.global.addFields({ dateFormat: fmtDateFormatOf(dates.Read("date")), timeFormat: fmtTimeFormatOf(dates.Read("time")) })
    ' A screen before Pley can be used, shown at launch, until another
    ' replaces it (launchDialogDone).
    m.launchDialog = false

    session = CreateObject("roSGNode", "Session")
    m.global.addFields({ session: session })
    session.observeField("accessToken", "onAgentChanged")
    session.observeField("userAgent", "onAgentChanged")
    session.observeField("signedIn", "onSignedIn")
    session.observeField("profileId", "onThemeProfile")
    session.observeField("server", "onThemeProfile")
    for each fact in ["accountHeard", "accountLanguage", "serverHeard", "serverLanguage", "server"]
        session.observeField(fact, "onLanguageFacts")
    end for
    session.observeField("serverDateFormat", "onServerFormats")
    session.observeField("serverTimeFormat", "onServerFormats")
    m.top.observeField("languageChoice", "onLanguageChoice")
    m.top.observeField("languageRefused", "onLanguageFacts")
    onAgentChanged()

    m.api = CreateObject("roSGNode", "ApiTask")
    m.global.addFields({ api: m.api })

    ' Music plays on while the screens change.
    m.music = CreateObject("roSGNode", "MusicPlayer")
    m.top.appendChild(m.music)
    m.global.addFields({ music: m.music })
    ' The rail (Rail.xml), its entries set again as what it lists changes.
    m.rail = makeRail()
    m.railShown = ""
    m.railReturn = invalid
    ' The side panel of the page on top, whose dim the rail takes
    ' (watchPanel).
    m.pagePanel = invalid
    for each field in ["railLibraries", "railLive", "requestSummary"]
        m.top.observeField(field, "buildRail")
    end for
    m.music.observeField("state", "buildRail")
    m.global.session.observeField("profileName", "buildRail")
    m.global.session.observeField("signedIn", "buildRail")
    m.global.observeField("language", "buildRail")
    m.music.observeField("stoppedBy", "onMusicStoppedBy")

    ' What the person's other devices change, as it happens (an http://
    ' server's event stream): gathered for 0.3 s, then the screens follow.
    m.events = CreateObject("roSGNode", "EventsTask")
    m.events.observeField("event", "onServerEvent")
    m.events.observeField("tokenRefused", "onStreamRefused")
    m.events.observeField("failed", "onStreamFailed")
    ' The token the stream was last refused with, renewed since.
    m.renewing = ""
    m.gather = m.top.findNode("gather")
    m.gather.observeField("fire", "onGathered")
    session.observeField("accessToken", "onStream")
    session.observeField("server", "onStream")
    m.top.observeField("liveTv", "onStream")

    ' Casts from the user's remotes (Cast.brs): which cast plays (an
    ' answer for an earlier one is left), an artist's albums gathered for
    ' it, and the notice saying where it came from. A cast from another
    ' profile of the household waits for the switch to it (castSwitched),
    ' counted so that an answer for an earlier one is left too.
    m.castAsk = 0
    m.castGather = invalid
    m.castSwitch = invalid
    m.castSwitches = 0
    m.castToast = m.top.findNode("castToast")
    m.castToastText = m.top.findNode("castToastText")
    m.castToastTimer = m.top.findNode("castToastTimer")
    m.castToastTimer.observeField("fire", "onCastToastTimer")
    ' A deep link waiting to play ({ action, server }: what it plays, and
    ' the server it came for), the one whose requests are under way, and
    ' the cast's count those go with (onDeepLink).
    m.deepLinkWaiting = invalid
    m.deepLinkFetching = invalid
    m.deepLinkAsk = -1
    m.top.observeField("deepLink", "onDeepLink")

    ' Requests: what the profile may do (the summary), asked as a profile
    ' signs in, as the stream connects, a second after request events and,
    ' without the stream, each minute. Answers for a profile signed in
    ' before (requestsAsked) are left out.
    m.top.requestSummary = reqNoSummary(false)
    m.requestsAsked = 0
    m.requestGather = m.top.findNode("requestGather")
    m.requestGather.observeField("fire", "onRequestsGathered")
    m.requestPoll = m.top.findNode("requestPoll")
    m.requestPoll.observeField("fire", "onRequestPoll")
    ' What the gathered events changed, for the screen on top; news they
    ' told (the summary's unseen rising without any is asked about).
    m.requestChange = invalid
    m.newsEvents = 0
    ' Titles whose badge the gathered events changed ({ "movie:603":
    ' { kind, tmdbId } }), and those being asked for (true: changed again
    ' meanwhile, so asked once more).
    m.badgeTitles = {}
    m.badgesAsked = {}
    ' Ready-to-watch notices waiting to show, the one shown in the card and
    ' where the focus was before it, and what was told already
    ' (reqLoadAnnounced's) for the profile.
    m.notices = []
    m.shownNotice = invalid
    m.noticeFocus = invalid
    m.noticeCard = makeNotice()
    m.announced = invalid
    ' A notice waits for the remote to rest, looked at four times a second
    ' while one waits: when a look last found a key within the second
    ' (invalid for none since they began), and when the app last counted
    ' something as a press (a screen changing, a notice closing).
    m.device = CreateObject("roDeviceInfo")
    m.noticeWait = m.top.findNode("noticeWait")
    m.noticeWait.observeField("fire", "onNoticeWait")
    m.noticeWaiting = false
    ' When the looks first found a second gone since the last key, and
    ' whether they saw that key come.
    m.keyAt = invalid
    m.keySeen = false
    m.pressAt = CreateObject("roTimespan")
    ' The dialog showing (onDialogCard) and where the focus goes back as it
    ' closes.
    m.dialogs = m.top.findNode("dialogs")
    m.dialogShown = invalid
    m.dialogReturn = invalid
    session.observeField("profileId", "onProfile")
    m.events.observeField("live", "onStreamLive")
    m.top.observeField("requestNote", "onRequestNote")
    m.top.observeField("requestTouched", "onRequestTouched")
    m.top.observeField("dialogCard", "onDialogCard")

    m.events.control = "run"
    m.api.observeField("ready", "onApiReady")
    m.api.control = "run"
end sub

' The task listens: the first request can go.
sub onApiReady()
    if m.api.ready then uiRequest({ op: "boot" }, "onBoot")
end sub

' Roku's launch beacons: AppLaunchComplete once the first screen can be
' used (Servers, sign-in and "Who's watching?" at once, Home once its rows
' show), or, launched with a deep link, once what it names plays (Ui.brs's
' uiLaunchPlayed); and around a sign-in shown at launch, or, launched with
' a deep link, any screen before Pley can be used (Nav.brs's
' navBeforeUse), AppDialogInitiate and AppDialogComplete, whose time Roku
' leaves out of the launch's: a deep link's launch waits through them.
sub onBoot(event as object)
    answer = event.getData()
    m.booted = true
    ' A launch's deep link is for the server the Roku starts on.
    if m.deepLinkWaiting <> invalid then m.deepLinkWaiting.server = m.global.session.server
    onLanguageFacts()
    screen = "servers"
    if answer.ok then screen = answer.data.screen
    dialog = screen = "link" or (navBeforeUse(screen) and m.top.launchHeld)
    if dialog then m.top.signalBeacon("AppDialogInitiate")
    ' "Who's watching?" may open on the PIN pad of the profile signed in.
    params = {}
    if answer.ok and httpTrue(answer.data.pin) then params.pin = true
    show({ to: screen, reset: true, params: params })
    m.launchDialog = dialog
    if screen <> "home" then uiLaunched()
end sub

' The screens before Pley can be used, shown at launch, are over once
' another screen replaces the last of them: one dialog for Roku from
' "Who's watching?" through the sign-in it may open, and through the
' screen that says the server doesn't answer, whose Try again goes back.
sub launchDialogDone()
    if not m.launchDialog then return
    if m.stack.Count() > 0
        route = m.stack.Peek().route
        if navBeforeUse(route) or route = "unreachable" then return
    end if
    m.launchDialog = false
    m.top.signalBeacon("AppDialogComplete")
end sub

' The event stream follows the server and the token signed in with, and
' names this Roku a receiver of casts: of channels too while the profile
' has Live TV.
sub onStream()
    session = m.global.session
    m.events.query = castReceiverQuery(session.playerId, session.deviceName, m.top.liveTv)
    m.events.userAgent = session.userAgent
    m.events.server = session.server
    m.events.token = session.accessToken
end sub

' The stream's token ran out while nothing asked the server: any request
' has the API task renew it, once for each token.
sub onStreamRefused(event as object)
    token = event.getData()
    if token = "" or token <> m.global.session.accessToken or token = m.renewing then return
    m.renewing = token
    uiGet("/api/auth/me", "")
end sub

' The stream failed: a request the API task sends finds out whether the
' server still answers. When nothing does, the players' token waits for
' the server to prove itself again, as after any request without an answer.
sub onStreamFailed(event as object)
    token = event.getData()
    if token <> "" and token = m.global.session.accessToken then uiGet("/api/auth/me", "")
end sub

' Watch state, My List, libraries or Live TV changed elsewhere: Home asks again
' (now if it shows, else as it shows); a stream of this Roku's stopped from
' elsewhere ends at once, as does a live channel whose connection someone
' took over. The user's remote, on another device, controls the player on
' top and the music (Remote.brs); each acts only on its own session, and
' the music, playing behind the screens, hears of its own stop too. What
' the remote casts here plays (onCast).
sub onServerEvent(event as object)
    data = event.getData()
    if httpString(data.type) = "cast"
        onCast(data)
        return
    end if
    if httpString(data.type) = "session_stopped"
        m.music.serverStopped = data
        if m.stack.Count() > 0 and m.stack.Peek().hasField("serverStopped") then m.stack.Peek().serverStopped = data
        return
    end if
    if httpString(data.type) = "player_command"
        m.music.playerCommand = data
        if m.stack.Count() > 0 and m.stack.Peek().hasField("playerCommand") then m.stack.Peek().playerCommand = data
        return
    end if
    if httpString(data.type) = "live_taken_over"
        if m.stack.Count() > 0 and m.stack.Peek().hasField("liveTakenOver") then m.stack.Peek().liveTakenOver = data
        return
    end if
    if reqIsEvent(data)
        onRequestEvent(data)
        return
    end if
    ' Live TV showing asks whether it still has channels.
    if httpString(data.type) = "live_channels_changed" and m.stack.Count() > 0 and m.stack.Peek().hasField("channelsChanged") then m.stack.Peek().channelsChanged = true
    ' Live TV's recordings, or a show's, showing are asked for again; Home
    ' asks whether Live TV still shows, as for any change below.
    if evChangesRecordings(data) and m.stack.Count() > 0 and m.stack.Peek().hasField("recordingsChanged") then m.stack.Peek().recordingsChanged = true
    if not evChangesHome(data) then return
    m.gather.control = "stop"
    m.gather.control = "start"
end sub

sub onGathered()
    m.top.remoteChanges = m.top.remoteChanges + 1
    if m.stack.Count() > 0 and m.stack.Peek().hasField("refresh") then m.stack.Peek().refresh = true
end sub

' --- Requests ---

' A profile signed in, or none: what requests let it do is asked again,
' and the notices start from what it was told before.
sub onProfile()
    session = m.global.session
    m.requestsAsked = m.requestsAsked + 1
    setRequestSummary(reqNoSummary(false))
    m.requestChange = invalid
    m.newsEvents = 0
    m.badgeTitles = {}
    m.badgesAsked = {}
    ' Live TV opens at the channel this profile watched last, not the last profile's.
    m.top.liveChannel = 0
    ' A cast for the profile before, still fetching, plays nothing; a deep
    ' link still fetching waits to play again, for this profile.
    deepLinkAgain()
    m.castAsk = m.castAsk + 1
    m.castGather = invalid
    ' The notices were the profile before's: one shown goes.
    m.notices = []
    if m.shownNotice <> invalid
        m.noticeCard.hide = true
        m.shownNotice = invalid
        giveFocusBack()
    end if
    showNotice()
    m.announced = invalid
    if session.profileId > 0
        m.announced = reqLoadAnnounced(requestsSection(), session.server, session.profileId)
        askRequestSummary("start")
    end if
    pollRequests()
    ' A cast that switched to this profile plays now; one that switched to
    ' another is left.
    pending = m.castSwitch
    if pending <> invalid and pending.switched and session.profileId > 0 and session.profileId <> pending.profileId then m.castSwitch = invalid
    castSwitched()
    ' A deep link waited for the profile.
    deepLinkPlay()
end sub

function requestsSection() as object
    return CreateObject("roRegistrySection", "requests")
end function

' why: "start", "events", "poll", "live" or "asked" (a screen did
' something, and shows what came of it).
sub askRequestSummary(why as string)
    if m.global.session.profileId <= 0 then return
    uiRequest({ method: "GET", path: "/api/requests/summary", asked: m.requestsAsked, why: why }, "onRequestSummary")
end sub

sub onRequestSummary(event as object)
    spec = event.getRoSGNode().spec
    if spec.asked <> m.requestsAsked then return
    summary = reqSummaryAnswer(event.getData())
    ' The server didn't answer: as it was, asked again on the next minute.
    if summary = invalid then return
    before = m.top.requestSummary
    setRequestSummary(summary)
    pollRequests()
    ' Changes no event told of (none came, or the stream was down): the
    ' screen on top asks again, unless it made them.
    if before.known and summary.changedAt <> before.changedAt and spec.why <> "events" and spec.why <> "asked" then pokeRequests({ requestId: 0, kind: "", tmdbId: 0 })
    ' News no event told of: the requests that have it.
    unseenBefore = 0
    if before.known then unseenBefore = before.unseen
    if summary.unseen > unseenBefore and m.newsEvents = 0 and reqShowsRequests(summary) then askUnseen()
    m.newsEvents = 0
end sub

' The summary, for the scene and each screen that shows what it allows.
sub setRequestSummary(summary as object)
    m.top.requestSummary = summary
    for each screen in m.stack
        if screen.hasField("requestSummary") then screen.requestSummary = summary
    end for
end sub

' Without the event stream, the summary is asked each minute; a server
' without requests (an older one), only as the stream connects again or
' the app starts.
sub pollRequests()
    if m.global.session.profileId > 0 and not m.events.live and not m.top.requestSummary.absent
        m.requestPoll.control = "start"
    else
        m.requestPoll.control = "stop"
    end if
end sub

sub onRequestPoll()
    askRequestSummary("poll")
end sub

' The stream is up (again): nothing it missed is told, so the summary is
' asked again, an older server's too (it may have been updated). Up or
' down, the page on top asks for its requests again: without the stream,
' that answer starts it asking each 30 s.
sub onStreamLive()
    m.top.eventsLive = m.events.live
    if m.events.live then askRequestSummary("live")
    ' The server's language and default formats are asked again: an
    ' administrator may have changed them while this Roku was on.
    if m.events.live then uiRequest({ op: "serverInfo" }, "")
    pollRequests()
    pokeRequests({ requestId: 0, kind: "", tmdbId: 0 })
end sub

' A screen did something to a request: what the profile may do now (its
' allowance, the managers' count). The stream tells of the request's
' title; without it, its badge is asked for here, unless the screen names
' no request (a title's page, which gives its own).
sub onRequestTouched()
    touched = m.top.requestTouched
    askRequestSummary("asked")
    requestId = httpNumber(touched.requestId, 0)
    if m.events.live or requestId = 0 or not showsTiles() then return
    askBadge(httpString(touched.kind), httpNumber(touched.tmdbId, 0))
end sub

' A request event: the summary is asked a second on, once for those that
' come together, and the screen on top follows; a title ready to watch is
' told of.
sub onRequestEvent(data as object)
    kind = httpString(data.type)
    if kind = "request_available" or kind = "request_decided" then m.newsEvents = m.newsEvents + 1
    if kind = "request_available" and m.announced <> invalid
        before = reqMarkCopy(m.announced)
        told = reqAnnounceEvent(data, m.announced)
        if told.Count() > 0 and told[0].itemId > 0 then notify(reqNotice(told, m.global.session.server), before)
        keepAnnounced()
    end if
    if kind <> "requests_settings_changed" then gatherRequestChange(data)
    m.requestGather.control = "stop"
    m.requestGather.control = "start"
end sub

' What the events changed: one request ({ requestId, kind, tmdbId }), or
' many (requestId 0); and the titles whose badge they changed.
sub gatherRequestChange(data as object)
    change = { requestId: httpNumber(data.request_id, 0), kind: httpString(data.kind), tmdbId: httpNumber(data.tmdb_id, 0) }
    if change.requestId = 0 then change = { requestId: 0, kind: "", tmdbId: 0 }
    if m.requestChange = invalid
        m.requestChange = change
    else if m.requestChange.requestId <> change.requestId
        m.requestChange = { requestId: 0, kind: "", tmdbId: 0 }
    end if
    if change.tmdbId > 0 then m.badgeTitles[reqKey(change.kind, change.tmdbId)] = { kind: change.kind, tmdbId: change.tmdbId }
end sub

' Whether a screen in the stack shows TMDB's titles as tiles.
function showsTiles() as boolean
    for each screen in m.stack
        if screen.hasField("requestNote") then return true
    end for
    return false
end function

' A title's badge, as its page says it for this profile (GET
' /api/discover/{kind}/{tmdbId}): its status depends on who asks and on
' all of its requests, never on one. One question per title at a time.
sub askBadge(kind as string, tmdbId as dynamic)
    if (kind <> "movie" and kind <> "show") or httpNumber(tmdbId, 0) <= 0 then return
    key = reqKey(kind, tmdbId)
    if m.badgesAsked.DoesExist(key)
        m.badgesAsked[key] = true
        return
    end if
    m.badgesAsked[key] = false
    uiRequest({ method: "GET", path: "/api/discover/" + kind + "/" + urlValue(tmdbId), key: key, kind: kind, tmdbId: tmdbId, asked: m.requestsAsked }, "onBadge")
end sub

' A title's badge for the screens showing it; a title changed again
' meanwhile is asked once more, this answer left out.
sub onBadge(event as object)
    spec = event.getRoSGNode().spec
    if spec.asked <> m.requestsAsked then return
    again = httpTrue(m.badgesAsked[spec.key])
    m.badgesAsked.Delete(spec.key)
    if again
        askBadge(spec.kind, spec.tmdbId)
        return
    end if
    note = reqTitleNote(spec.key, event.getData())
    if note <> invalid then m.top.requestNote = note
end sub

sub onRequestsGathered()
    askRequestSummary("events")
    change = m.requestChange
    m.requestChange = invalid
    if change <> invalid then pokeRequests(change)
    titles = m.badgeTitles
    m.badgeTitles = {}
    if not showsTiles() then return
    for each key in titles
        askBadge(titles[key].kind, titles[key].tmdbId)
    end for
end sub

' The screen on top shows requests: it asks again for what changed.
sub pokeRequests(change as object)
    if m.stack.Count() = 0 then return
    top = m.stack.Peek()
    if top.hasField("requestsChanged") then top.requestsChanged = change
end sub

' A title's request changed, here or elsewhere: every screen showing its
' tile, covered or not, gives it its new badge.
sub onRequestNote()
    note = m.top.requestNote
    for each screen in m.stack
        if screen.hasField("requestNote") then screen.requestNote = note
    end for
end sub

' The profile's requests with news it hasn't seen: those newly ready to
' watch are told of.
sub askUnseen()
    uiRequest({ method: "GET", path: "/api/requests", query: { unseen: 1, limit: 20 }, asked: m.requestsAsked }, "onUnseen")
end sub

sub onUnseen(event as object)
    answer = event.getData()
    if event.getRoSGNode().spec.asked <> m.requestsAsked or m.announced = invalid or not answer.ok then return
    data = httpObject(answer.data)
    if data = invalid then return
    before = reqMarkCopy(m.announced)
    told = reqToAnnounce(data.requests, m.announced)
    if told.Count() > 0 then notify(reqNotice(told, m.global.session.server), before)
    keepAnnounced()
end sub

' What was told is kept, but for what notices not seen yet tell: should
' the app close first, it is told again.
sub keepAnnounced()
    session = m.global.session
    if m.announced = invalid or session.profileId <= 0 then return
    waiting = []
    if m.shownNotice <> invalid then waiting.Push(m.shownNotice)
    waiting.Append(m.notices)
    reqSaveAnnounced(requestsSection(), session.server, session.profileId, reqMarkToKeep(m.announced, waiting))
end sub

' A notice of what is ready to watch, shown in the card when it can be
' (showNotice). The last three wait. before: the notices' mark before its
' news (reqMarkCopy's).
sub notify(notice as object, before as object)
    notice.before = before
    m.notices.Push(notice)
    while m.notices.Count() > 3
        m.notices.Shift()
    end while
    showNotice()
end sub

' The first notice waiting shows once the remote has rested and the page
' is free for it (noticeFree), looked at four times a second meanwhile.
sub showNotice()
    if m.shownNotice <> invalid or m.notices.Count() = 0
        m.noticeWaiting = false
        m.noticeWait.control = "stop"
        return
    end if
    if m.noticeWaiting then return
    ' A key before the looks began says nothing of when it came.
    m.noticeWaiting = true
    m.keyAt = invalid
    m.keySeen = false
    m.noticeWait.control = "start"
    onNoticeWait()
end sub

sub onNoticeWait()
    if m.shownNotice <> invalid or m.notices.Count() = 0
        showNotice()
        return
    end if
    ' Roku says whole seconds since the last key: the look that first finds
    ' one second gone comes a second after the key at the most, a quarter
    ' of a second later than that at the least (the looks' pace), and how
    ' long ago the key was is that second and the time since.
    seconds = m.device.TimeSinceLastKeypress()
    if seconds < 1
        m.keyAt = invalid
        m.keySeen = true
    else if m.keyAt = invalid and m.keySeen
        m.keyAt = CreateObject("roTimespan")
    end if
    keyMs = -1
    if m.keyAt <> invalid then keyMs = 1000 + m.keyAt.TotalMilliseconds()
    if not reqRested(seconds, keyMs, m.pressAt.TotalMilliseconds()) or not noticeFree() then return
    m.noticeWaiting = false
    m.noticeWait.control = "stop"
    ' The card takes the focus, and gives it back here when it closes.
    m.noticeFocus = focusedNode()
    m.shownNotice = m.notices.Shift()
    m.noticeCard.notice = { text: m.shownNotice.text, poster: m.shownNotice.poster }
end sub

' Whether a notice may show now: over a screen it may (reqNoticeOver), no
' dialog up, and the focus on that screen, not in a panel or a keyboard.
function noticeFree() as boolean
    if m.stack.Count() = 0 or dialogShowing() then return false
    top = m.stack.Peek()
    if not reqNoticeOver(top.route) then return false
    inside = false
    node = focusedNode()
    while node <> invalid
        if node.isSameNode(top) then inside = true
        if node.id = "panel" then return false
        kind = node.subtype()
        if Instr(1, kind, "Keyboard") > 0 or Instr(1, kind, "PinPad") > 0 then return false
        node = node.getParent()
    end while
    return inside
end function

' The node with the focus, or invalid.
function focusedNode() as dynamic
    node = m.top.focusedChild
    for i = 1 to 40
        if node = invalid or node.hasFocus() then return node
        node = node.focusedChild
    end for
    return node
end function

' What the card did. Open opens the title (the requests, for news of
' several); Close, Back, Up, Down or its time up give the focus back where
' it was. The focus taken from it by a dialog leaves it under that,
' waiting; taken by the page, it was seen.
sub onNoticeEvent()
    what = m.noticeCard.event
    if what = "stray"
        giveFocusBack()
        return
    end if
    notice = m.shownNotice
    if notice = invalid then return
    if what = "lost"
        if dialogShowing()
            m.noticeCard.cover = true
            return
        end if
        m.noticeCard.hide = true
    end if
    noticeSeen()
    if what = "open"
        ' The page under it keeps where its focus was, for Back.
        giveFocusBack()
        if notice.itemId > 0
            show({ to: "details", params: { itemId: notice.itemId } })
        else
            show({ to: "requests", params: { view: "mine" } })
        end if
    else if what = "close"
        giveFocusBack()
    end if
    ' As a press: the next waits for the remote to rest from it too.
    m.pressAt.Mark()
    showNotice()
end sub

' The focus where it was before the card, while that is still on the
' screen on top; else on that screen.
sub giveFocusBack()
    if m.stack.Count() = 0 then return
    top = m.stack.Peek()
    node = m.noticeFocus
    shown = true
    while node <> invalid
        ' Hidden meanwhile (the rows gave way to a message), it can't
        ' take the focus.
        if node.hasField("visible") and not node.visible then shown = false
        if node.isSameNode(top)
            if shown
                m.noticeFocus.setFocus(true)
            else
                top.setFocus(true)
            end if
            return
        end if
        node = node.getParent()
    end while
    top.setFocus(true)
end sub

' The notice shown was seen: what it told is kept.
sub noticeSeen()
    m.shownNotice = invalid
    keepAnnounced()
end sub

' Another screen came over the card before its notice was seen: it waits
' first in line, to show again.
sub coverNotice()
    if m.shownNotice = invalid then return
    if m.noticeCard.isInFocusChain() then giveFocusBack()
    m.noticeCard.hide = true
    m.notices.Unshift(m.shownNotice)
    m.shownNotice = invalid
end sub

' --- Casts ---

' A cast from the user's remote, on another device (Cast.brs has the
' rules): for this Roku, while it takes casts, what it names plays as the
' Roku's own Play would, in place of what plays, once what it needs has
' come, and "Playing from …" says where it came from. One from another
' profile of the household switches to it first (castSwitchTo). Of two
' casts close together the later plays; an answer that comes once casts
' aren't taken (signed out, "Who's watching?") is left.
sub onCast(data as object)
    session = m.global.session
    action = castAction(session.playerId, castTaken(), data)
    if action.act = "none" then return
    need = castSwitch(session.profileId, data)
    if need.needs = "ignore" then return
    banner = castBanner(data.from)
    ' While the Roku changes profiles for a cast, any other cast is
    ' dropped; once switched, casts play as ever.
    pending = m.castSwitch
    if pending <> invalid and not pending.switched then return
    m.castSwitch = invalid
    m.castAsk = m.castAsk + 1
    m.castGather = invalid
    ' The later plays: a deep link still waiting is left.
    deepLinkLeave()
    if need.needs = "switch"
        castSwitchTo(need, action, banner)
    else
        castPlay(action, banner)
    end if
end sub

' What a cast names (castAction's) is fetched, then plays.
sub castPlay(action as object, banner as string)
    if action.act = "channel"
        castRequest("/api/live/channels/" + urlValue(action.channelId), "onCastChannel", { banner: banner })
    else if action.act = "playlist"
        castRequest("/api/playlists/" + urlValue(action.playlistId), "onCastPlaylist", { build: "playlist", banner: banner, shuffle: action.shuffle })
    else
        castRequest("/api/items/" + urlValue(action.itemId), "onCastItem", { banner: banner, startMs: action.startMs, shuffle: action.shuffle, audioIndex: action.audioIndex, subtitleIndex: action.subtitleIndex })
    end if
end sub

' A cast from another profile of the household (castSwitch's need): the
' Roku switches to the remote's profile with the cast's ticket, then it
' plays. What plays stops first, and its last progress, stopped report and
' session end go before the switch (drain: the API task holds the switch
' for them, 5 s at most), with the tokens of the profile that watched it,
' never the remote's.
sub castSwitchTo(need as object, action as object, banner as string)
    m.castSwitches = m.castSwitches + 1
    m.castSwitch = { seq: m.castSwitches, profileId: need.profileId, action: action, banner: banner, switched: false }
    m.music.control = "stop"
    if m.stack.Count() > 1
        top = m.stack.Peek().subtype()
        if top = "PlayerScreen" or top = "LivePlayerScreen" then pop()
    end if
    uiRequest({ op: "switchProfile", profile: need.profileId, ticket: need.ticket, castSwitch: m.castSwitches, drain: true }, "onCastSwitched")
end sub

' The switch's answer: switched, the cast plays once the Roku knows it is
' on that profile (castSwitched); refused or failed, a notice says why and
' nothing plays but a deep link that waited for the switch.
sub onCastSwitched(event as object)
    pending = m.castSwitch
    if pending = invalid or event.getRoSGNode().spec.castSwitch <> pending.seq then return
    answer = event.getData()
    if answer.ok and not httpTrue(answer.data.through)
        pending.switched = true
        castSwitched()
        return
    end if
    m.castSwitch = invalid
    notice = castSwitchNotice(answer)
    if notice <> "" and castTaken() then castSay(notice)
    deepLinkPlay()
end sub

' Switched for a cast, and the profile known (GET /api/auth/me) as the
' remote's: everything shows as that profile sees it, from Home, as after
' "Who's watching?", and the cast plays over it, once. Casts no longer
' taken meanwhile (signed out, "Who's watching?") leave it. A deep link
' that came during the switch is the later of the two: it plays as Home
' shows (show's deepLinkPlay), and the cast doesn't.
sub castSwitched()
    pending = m.castSwitch
    if pending = invalid or not pending.switched or m.global.session.profileId <> pending.profileId then return
    m.castSwitch = invalid
    if not castTaken() then return
    show({ to: "home", reset: true })
    if m.deepLinkAsk = m.castAsk then return
    m.castAsk = m.castAsk + 1
    m.castGather = invalid
    castPlay(pending.action, pending.banner)
end sub

' Whether casts are taken now: signed in, past the sign-in and "Who's
' watching?" (Cast.brs's castTakes).
function castTaken() as boolean
    routes = []
    for each screen in m.stack
        routes.Push(screen.route)
    end for
    return castTakes(m.global.session.signedIn, routes)
end function

' A request for the cast under way, its answer to callback; more: the
' build, and what the cast said that the answer needs. deepLink: it is a
' deep link's, which a failed answer may leave waiting (castAnswer).
sub castRequest(path as string, callback as string, more as object)
    spec = { method: "GET", path: path, cast: m.castAsk, deepLink: m.deepLinkAsk = m.castAsk }
    spec.Append(more)
    uiRequest(spec, callback)
end sub

' The data of a cast's answer while that cast is still the one to play
' and casts are taken; invalid otherwise, or when it failed, which is
' said where the cast would have been. A deep link waits again where it
' may yet play: casts no longer taken, the sign-in ended or the profile
' changing (deepLinkPlay has when it plays); the server not answering,
' its screen shows and the link plays after Try again (DeepLink.brs's
' deepLinkFailed).
function castAnswer(event as object) as dynamic
    spec = event.getRoSGNode().spec
    if spec.cast <> m.castAsk then return invalid
    linked = httpTrue(spec.deepLink)
    if not castTaken()
        if linked then deepLinkAgain()
        return invalid
    end if
    answer = event.getData()
    if answer.ok and answer.data <> invalid then return answer.data
    if linked
        after = deepLinkFailed(answer.error)
        ' Over a video or a channel playing, the link goes rather than stop
        ' it, and a notice over the player says why, as for a cast.
        if after = "unreachable" and deepLinkOverPlayer() then after = "drop"
        if after = "drop"
            deepLinkDone()
            uiLaunchFree()
        else
            deepLinkAgain()
        end if
        if after = "unreachable"
            deepLinkUnreachable(answer)
            return invalid
        end if
    end if
    ' Signed out, the scene shows sign-in; asked for the profile before a
    ' switch, it was left.
    if answer.error <> "signed_out" and answer.error <> "profile_changed" then castSay(answer.message)
    return invalid
end function

' A title: a movie or an episode plays (with the tracks the remote
' picked), a show or a season its next episode, an album or an artist its
' tracks, a track its album from it.
sub onCastItem(event as object)
    item = castAnswer(event)
    if item = invalid then return
    spec = event.getRoSGNode().spec
    id = urlValue(item.id)
    plan = castItemPlay(httpString(item.kind), spec.startMs, spec.shuffle)
    if plan.plays = "video"
        ' The player has the item already: one request less before it plays.
        params = { itemId: item.id, startMs: castVideoStartMs(plan.startMs, item), item: item }
        audio = Int(httpNumber(spec.audioIndex, -2))
        subtitle = Int(httpNumber(spec.subtitleIndex, -2))
        if audio <> -2 or subtitle <> -2
            ' On the version the player would choose, which it plays.
            caps = invalid
            if httpArray(item.files).Count() > 1 then caps = capsBuild(CreateObject("roDeviceInfo"))
            file = versionChoose(item, invalid, caps)
            if file <> invalid then params.fileId = file.id
            params.audioIndex = castGivenTracks(item, audio, subtitle, params.fileId)
            params.tracksGiven = true
        end if
        castShow({ to: "player", params: params }, spec.banner)
    else if plan.plays = "nextEpisode"
        castRequest("/api/items/" + id + "/on-deck", "onCastOnDeck", { banner: spec.banner })
    else if plan.plays = "album"
        castRequest("/api/items/" + id + "/children", "onCastTracks", { build: "trackQueue", banner: spec.banner, shuffle: plan.shuffle })
    else if plan.plays = "artist"
        castRequest("/api/items/" + id + "/children", "onCastAlbums", { build: "albums", banner: spec.banner, shuffle: plan.shuffle })
    else if plan.plays = "track"
        startMs = plan.startMs
        if startMs < 0 then startMs = 0
        albumId = httpNumber(item.parent_id, 0)
        if albumId > 0
            castRequest("/api/items/" + urlValue(albumId) + "/children", "onCastTracks", { build: "trackQueue", banner: spec.banner, track: item, startMs: startMs })
        else
            castTracks(musicTracks([item], m.global.session.server), 0, false, startMs, spec.banner)
        end if
    else
        castNone()
    end if
end sub

' A show's or a season's next episode, where its Play starts it.
sub onCastOnDeck(event as object)
    data = castAnswer(event)
    if data = invalid then return
    episode = httpObject(data.item)
    if episode = invalid
        castNone()
        return
    end if
    castShow({ to: "player", params: { itemId: episode.id, startMs: castVideoStartMs(-1, episode) } }, event.getRoSGNode().spec.banner)
end sub

' An album's tracks, from the first (shuffled: from any); or a track's
' album from that track, as the album's page plays a track, the track
' alone when it isn't there.
sub onCastTracks(event as object)
    data = castAnswer(event)
    if data = invalid then return
    spec = event.getRoSGNode().spec
    tracks = httpArray(data.queue)
    if spec.track = invalid
        castTracks(tracks, 0, httpTrue(spec.shuffle), 0, spec.banner)
        return
    end if
    at = castTrackAt(tracks, spec.track.id)
    if at < 0
        tracks = musicTracks([spec.track], m.global.session.server)
        at = 0
    end if
    castTracks(tracks, at, false, spec.startMs, spec.banner)
end sub

' An artist's albums came, in the server's order: their tracks are asked
' for an album at a time, then play together, as the artist's Play plays
' them.
sub onCastAlbums(event as object)
    data = castAnswer(event)
    if data = invalid then return
    spec = event.getRoSGNode().spec
    m.castGather = { ids: httpArray(data.order), at: 0, tracks: [], shuffle: spec.shuffle, banner: spec.banner }
    castGatherNext()
end sub

sub castGatherNext()
    gather = m.castGather
    if gather.at < gather.ids.Count()
        castRequest("/api/items/" + urlValue(gather.ids[gather.at]) + "/children", "onCastGathered", { build: "trackQueue" })
        return
    end if
    m.castGather = invalid
    castTracks(gather.tracks, 0, gather.shuffle, 0, gather.banner)
end sub

sub onCastGathered(event as object)
    data = castAnswer(event)
    if data = invalid or m.castGather = invalid then return
    m.castGather.tracks.Append(httpArray(data.queue))
    m.castGather.at = m.castGather.at + 1
    castGatherNext()
end sub

' A playlist, as its page's Play (or Shuffle) plays it: music as the
' queue with Now Playing, videos in the player one after the other.
sub onCastPlaylist(event as object)
    data = castAnswer(event)
    if data = invalid then return
    spec = event.getRoSGNode().spec
    shuffled = httpTrue(spec.shuffle)
    if httpString(data.kind) = "audio"
        castTracks(httpArray(data.queue), 0, shuffled, 0, spec.banner)
        return
    end if
    queue = pageQueueFrom(httpArray(data.queue), 0, shuffled)
    if queue.Count() = 0
        castNone()
        return
    end if
    castShow({ to: "player", params: { itemId: queue[0].itemId, startMs: queue[0].startMs, queue: queue } }, spec.banner)
end sub

' A channel, tuned in the live player; up and down go through All
' channels.
sub onCastChannel(event as object)
    data = castAnswer(event)
    if data = invalid then return
    channel = liveChannel(data, m.global.session.server, liveLogoWidth(), "all")
    if channel = invalid
        castNone()
        return
    end if
    castShow({ to: "livePlayer", params: { channel: channel, category: "all", categoryName: liveCategoryName("all", []) } }, event.getRoSGNode().spec.banner)
end sub

' A cast with nothing to play says so; a launch's beacon held for a deep
' link goes (Ui.brs's uiLaunchFree).
sub castNone()
    castSay(castNothing())
    deepLinkDone()
    uiLaunchFree()
end sub

' Tracks cast here play as the music's queue from at (shuffled: from any
' track, the others after it in a random order, as Shuffle on their page
' plays them), fromMs into the first, with Now Playing; a launch's beacon
' held for a deep link goes as Now Playing shows.
sub castTracks(tracks as object, at as integer, shuffled as boolean, fromMs as integer, banner as string)
    if tracks.Count() = 0
        castNone()
        return
    end if
    if shuffled then at = Rnd(tracks.Count()) - 1
    deepLinkDone()
    m.music.play = { queue: tracks, at: at, shuffled: shuffled, fromMs: fromMs }
    if m.stack.Count() > 0 and m.stack.Peek().subtype() = "NowPlayingScreen"
        castSay(banner)
    else
        castShow({ to: "nowPlaying" }, banner)
    end if
    uiLaunchPlayed()
end sub

' What a cast plays shows in place of the player on top (a video or a
' channel, which then ends), else over the screen on top, a dialog up
' closed; and where it came from over it.
sub castShow(nav as object, banner as string)
    if dialogShowing() then m.dialogShown.close = true
    top = ""
    if m.stack.Count() > 0 then top = m.stack.Peek().subtype()
    nav.replace = top = "PlayerScreen" or top = "LivePlayerScreen"
    deepLinkDone()
    show(nav)
    castSay(banner)
end sub

' A cast's notice for 4 s at the top, as the players' notices show; over
' the video player, under the title it shows at the top as an item
' begins. A deep link's has none ("").
sub castSay(text as string)
    if text = "" then return
    top = 72
    kind = ""
    if m.stack.Count() > 0 then kind = m.stack.Peek().subtype()
    if kind = "PlayerScreen" then top = 232
    ' Over a player, in the player's colors.
    colors = m.global.colors
    if kind = "PlayerScreen" or kind = "LivePlayerScreen" then colors = m.global.playerColors
    m.top.findNode("castToastBack").color = themeAlpha(colors.bg, "E6")
    m.castToastText.color = colors.fg
    m.castToast.translation = [460, top]
    m.castToastText.text = text
    m.castToast.visible = true
    m.castToastTimer.control = "stop"
    m.castToastTimer.control = "start"
end sub

sub onCastToastTimer()
    m.castToast.visible = false
end sub

' --- Deep links ---

' A deep link, at launch or while the app runs (DeepLink.brs): what it
' names plays as a cast would, without saying where it came from, at once
' when it may, else once it may (deepLinkPlay). A link that names nothing
' Pley plays leaves the app where it is; one for a title the server
' doesn't have says so, as a cast does. Of two links the later plays. One
' that launched the app holds Roku's AppLaunchComplete until what it names
' plays (Ui.brs's uiLaunchPlayed).
sub onDeepLink()
    action = deepLinkAction(m.top.deepLink)
    if action.act = "none" then return
    ' The server it came for: the one signed in to, known once the app has
    ' started (onBoot names it for a launch's).
    server = ""
    if m.booted then server = m.global.session.server
    m.deepLinkWaiting = { action: action, server: server }
    if not m.top.launched then m.top.launchHeld = true
    deepLinkPlay()
end sub

' The deep link waiting plays, once, when it may (DeepLink.brs's
' deepLinkNow): called as it comes, as each screen shows or comes back,
' as the profile is known and as a cast's switch of profiles fails.
sub deepLinkPlay()
    link = m.deepLinkWaiting
    if link = invalid then return
    session = m.global.session
    route = ""
    if m.stack.Count() > 0 then route = m.stack.Peek().route
    may = deepLinkNow(link, { booted: m.booted, taken: castTaken(), profileId: session.profileId, switching: m.castSwitch <> invalid, server: session.server, route: route })
    if may = "wait" then return
    m.deepLinkWaiting = invalid
    if may = "drop"
        uiLaunchFree()
        return
    end if
    ' It takes the place of a cast still fetching, as a later cast would.
    m.castAsk = m.castAsk + 1
    m.castGather = invalid
    m.deepLinkFetching = link
    m.deepLinkAsk = m.castAsk
    castPlay(link.action, "")
end sub

' The deep link still fetching, if any, waits again (its request left
' or failed), unless a later one waits already. Nothing asks again until
' the next screen shows, so a server that doesn't answer isn't asked in a
' loop.
sub deepLinkAgain()
    if m.deepLinkFetching = invalid then return
    if m.deepLinkWaiting = invalid then m.deepLinkWaiting = m.deepLinkFetching
    m.deepLinkFetching = invalid
end sub

' The deep link fetching is over: what it names plays, or it had nothing
' to play. A cast's own answers leave it be.
sub deepLinkDone()
    if m.deepLinkAsk = m.castAsk then m.deepLinkFetching = invalid
end sub

' The server doesn't answer a deep link's request: its screen shows in
' place of the one on top, as for a screen's own request (Ui.brs's
' uiUnreachable), and Try again opens that screen again, where the link
' plays.
sub deepLinkUnreachable(answer as object)
    if m.stack.Count() = 0 then return
    top = m.stack.Peek()
    if top.route = "unreachable" then return
    reason = ""
    if GetInterface(answer.reason, "ifString") <> invalid then reason = answer.reason
    if dialogShowing() then m.dialogShown.close = true
    show({ to: "unreachable", replace: true, params: { retry: { to: top.route, params: top.params }, reason: reason } })
end sub

' Whether a video or a channel plays on top, which a deep link's failed
' request leaves be.
function deepLinkOverPlayer() as boolean
    if m.stack.Count() = 0 then return false
    kind = m.stack.Peek().subtype()
    return kind = "PlayerScreen" or kind = "LivePlayerScreen"
end function

' A deep link waiting or fetching is left for a cast that came after it.
sub deepLinkLeave()
    m.deepLinkWaiting = invalid
    m.deepLinkFetching = invalid
    uiLaunchFree()
end sub

' Music stopped from another device or by the server's administrator
' while another screen is on top (it plays behind them): the scene says
' who stopped it and their message. Now Playing, on top, says so itself.
sub onMusicStoppedBy()
    stoppedBy = m.music.stoppedBy
    if stoppedBy = "" then return
    if m.stack.Count() > 0 and m.stack.Peek().subtype() = "NowPlayingScreen" then return
    lines = stoppedBy.Split(Chr(10))
    message = []
    if lines.Count() > 1 then message.Push(lines[1])
    uiMessage(lines[0], message)
end sub

' A dialog to show, from any screen (Ui.brs's uiShowDialog): over the
' pages, the rail and the players' overlays, in the players' colors over a
' player. It takes the focus, and gives it back where it was as it closes;
' one shown over another takes its place, the focus going back where the
' first found it. The ready-to-watch card under one waits for it.
sub onDialogCard()
    card = m.top.dialogCard
    if card = invalid then return
    ' A Roku tells this field's observers of changes to the card it holds,
    ' not only when it is set: a card that closed never shows again.
    if card.wasClosed then return
    if m.dialogShown <> invalid and card.isSameNode(m.dialogShown) then return
    returnTo = focusedNode()
    old = m.dialogShown
    if old <> invalid
        returnTo = m.dialogReturn
        ' Closed as replaced: the focus stays for the new one.
        m.dialogShown = invalid
        old.close = true
    end if
    m.dialogShown = card
    m.dialogReturn = returnTo
    top = ""
    if m.stack.Count() > 0 then top = m.stack.Peek().subtype()
    card.dark = top = "PlayerScreen" or top = "LivePlayerScreen"
    card.observeField("wasClosed", "onDialogClosed")
    card.observeField("focusLost", "onDialogFocusLost")
    m.dialogs.appendChild(card)
    if m.shownNotice <> invalid then m.noticeCard.cover = true
    card.open = true
end sub

' A dialog closed (its screen closed it, Back, or another took its place):
' the focus goes back where it was, the card under it has it again, and a
' notice waiting may show.
sub onDialogClosed(event as object)
    card = event.getRoSGNode()
    card.unobserveField("wasClosed")
    card.unobserveField("focusLost")
    m.dialogs.removeChild(card)
    if m.dialogShown = invalid or not card.isSameNode(m.dialogShown) then return
    m.dialogShown = invalid
    returnTo = m.dialogReturn
    m.dialogReturn = invalid
    focusBack(returnTo)
    if m.shownNotice <> invalid then m.noticeCard.cover = false
    showNotice()
end sub

' Something took the focus from the dialog showing (a page placing its
' own as an answer came): it goes there as the dialog closes.
sub onDialogFocusLost()
    node = focusedNode()
    if node <> invalid and m.dialogShown <> invalid and not node.isSameNode(m.dialogShown) then m.dialogReturn = node
end sub

' The focus back on node, where it was before a dialog, while that is
' still on the screen on top or over it (the ready-to-watch card); else on
' that screen.
sub focusBack(node as dynamic)
    if m.stack.Count() = 0 then return
    top = m.stack.Peek()
    if node <> invalid and (railReaches(node, top) or railReaches(node, m.over))
        node.setFocus(true)
    else
        top.setFocus(true)
    end if
end sub

' Whether a dialog shows.
function dialogShowing() as boolean
    return m.dialogShown <> invalid
end function

' Pictures load through the scene's HTTP agent (nodes without their own
' use their nearest parent's): a new token makes a new agent.
sub onAgentChanged()
    m.top.setHttpAgent(uiHttpAgent())
end sub

' Signed out by the server (or by the person, in Settings): sign in again.
sub onSignedIn()
    onLanguageFacts()
    session = m.global.session
    if session.signedIn or m.stack.Count() = 0 or session.server = "" then return
    top = m.stack.Peek().subtype()
    if top = "LinkScreen" or top = "ServersScreen" then return
    show({ to: "link", reset: true, params: { reason: session.signOutReason } })
end sub

' --- The theme ---

' Shows a theme and an accent (ids as kept: Midnight, and the theme's own
' accent, for none or one this app doesn't know): the colors and shapes the
' screens read (m.global's colors, playerColors and shapes), the scene's
' background and backdrop, and the palette of Roku's dialogs and keyboards.
sub showTheme(theme as dynamic, accent as dynamic)
    theme = themeShown(theme)
    accent = themeAccentShown(accent)
    colors = themeColors(theme, accent)
    playerColors = themePlayerColors(theme, accent)
    m.themeKey = colors.key
    m.global.setFields({ theme: theme, accent: accent, colors: colors, playerColors: playerColors, shapes: themeShapes(theme) })
    m.top.backgroundColor = colors.bg
    backdrop = themeBackdrop(theme)
    m.backdrop.uri = backdrop
    m.backdrop.visible = backdrop <> ""
    ' Roku's keyboards stay dark, as the players do and as the system
    ' keyboard does on Android TV: Roku draws a black line between their
    ' keys, which only dark keys hide.
    m.top.palette = uiPalette(playerColors)
end sub

' A theme or an accent picked (Appearance): kept on this Roku for the
' profile signed in (lib/Themes.brs's themeKeep), and shown at once.
sub onThemeChoice()
    choice = m.top.themeChoice
    if choice = invalid then return
    session = m.global.session
    ' The profile switched to, before the server says who it is, as
    ' themeForRoute draws it.
    profileId = session.profileId
    if profileId <= 0 then profileId = m.profileHint
    themeKeep(m.appearance, session.server, profileId, themeShown(choice.theme), themeAccentShown(choice.accent))
    themeTop(true)
end sub

' Another profile, or server, signed in to (or the profile heard at a
' start): its own pick, at once, on the pages inside it.
sub onThemeProfile()
    if m.global.session.profileId > 0 then m.profileHint = 0
    themeTop(true)
end sub

' The theme for the screen on top, made again in it if it was made in
' another (renewTop).
sub themeTop(renewTop as boolean)
    if m.stack.Count() = 0 then return
    themeForRoute(m.stack.Peek().route, m.stack.Count() = 1, renewTop)
end sub

' The theme for a screen of route on top (alone: the only one), as
' lib/Themes.brs's themeFor has it: Midnight outside a profile, the
' profile's pick inside one (the one switched to, before the server says
' who it is: profileHint), kept as the one shown last for the next start.
sub themeForRoute(route as string, alone as boolean, renewTop as boolean)
    session = m.global.session
    profileId = session.profileId
    if profileId <= 0 then profileId = m.profileHint
    pick = themeFor(m.appearance, session.server, profileId, themeOutside(route, alone))
    themeKeepShown(m.appearance, pick.theme, pick.accent)
    changeTheme(pick.theme, pick.accent, renewTop)
end sub

' Shows another theme or accent: a screen that draws its colors again
' itself does (its theme field); the one on top is made again in them
' with renewTop, and those under it as they show again, as for a
' language. The rail and the notices' card are made again.
sub changeTheme(theme as string, accent as string, renewTop as boolean)
    if theme + "/" + accent = m.themeKey then return
    showTheme(theme, accent)
    remakeRail()
    if m.shownNotice = invalid then remakeNotice()
    for each screen in m.stack
        if screen.hasField("theme") then screen.theme = m.themeKey
    end for
    if renewTop and m.stack.Count() > 0 and stale(m.stack.Peek()) then renew(m.stack.Count() - 1)
end sub

' The rail, made in the theme's colors, under the notices' card.
function makeRail() as object
    rail = CreateObject("roSGNode", "Rail")
    rail.visible = false
    rail.sidebar = themeSidebar(m.global.theme)
    uiRecolor(rail, m.global.colors)
    rail.observeField("chosen", "onRailChosen")
    rail.observeField("leave", "onRailLeave")
    m.over.insertChild(rail, 0)
    return rail
end function

' The rail again in a new theme, as it was.
sub remakeRail()
    old = m.rail
    old.unobserveField("chosen")
    old.unobserveField("leave")
    m.rail = makeRail()
    m.rail.setFields({ entries: old.entries, current: old.current, home: old.home, visible: old.visible, dimmed: old.dimmed })
    m.over.removeChild(old)
end sub

' The card of ready-to-watch news, made in the theme's colors.
function makeNotice() as object
    card = CreateObject("roSGNode", "RequestNotice")
    card.translation = [1104, 702]
    card.visible = false
    uiRecolor(card, m.global.colors)
    card.observeField("event", "onNoticeEvent")
    m.over.appendChild(card)
    return card
end function

' The card again in a new theme, while it shows nothing.
sub remakeNotice()
    old = m.noticeCard
    old.unobserveField("event")
    m.noticeCard = makeNotice()
    m.over.removeChild(old)
end sub

' --- The language ---

' Something that picks the language shown changed (the account's, the
' server's, signing in or out, the choice on this Roku): the screens show
' the new one, and the registry keeps it for the next start.
sub onLanguageFacts()
    if not m.booted then return
    shown = i18nShown(uiLanguageFacts())
    if shown = "" or shown = m.global.language then return
    m.global.language = shown
    m.languages.Write("shown", shown)
    m.languages.Flush()
    ' A screen that draws its words again itself does (its language field);
    ' the one on top is made again, asking for what it shows (Home's and
    ' the libraries' rows, which the server writes), and those under it as
    ' they show again. The players keep playing: their words come as they
    ' show them.
    for each screen in m.stack
        if screen.hasField("language") then screen.language = shown
    end for
    if m.stack.Count() > 0 and stale(m.stack.Peek()) then renew(m.stack.Count() - 1)
end sub

' The language picked on this Roku (the globe, or Settings on a server that
' keeps none): "" forgets it, for Automatic.
sub onLanguageChoice()
    choice = i18nSupported(m.top.languageChoice)
    if choice = ""
        m.languages.Delete("choice")
    else
        m.languages.Write("choice", choice)
    end if
    m.languages.Flush()
    onLanguageFacts()
end sub

' The server's default date and time formats changed (another server, or
' its administrator's pick): where this Roku's are Automatic, the screen
' on top is made again with them, as for a language, and those under it
' as they show again.
sub onServerFormats()
    if not m.booted then return
    if m.stack.Count() > 0 and stale(m.stack.Peek()) then renew(m.stack.Count() - 1)
end sub

' Whether a screen shows another language than the one shown now, or
' other date and time formats, and is made again for it. One that draws
' its words again itself is made again only for another family of type
' (Chinese's), its fonts being its own.
function stale(screen as object) as boolean
    kind = screen.subtype()
    if kind = "PlayerScreen" or kind = "LivePlayerScreen" then return false
    ' Made in another theme, unless it draws its colors again itself.
    if not screen.hasField("theme") and screen.madeWith <> m.themeKey then return true
    if screen.hasField("language") then return i18nFontFamily(screen.madeIn) <> uiFontFamily()
    if kind = "NowPlayingScreen" then return false
    return screen.madeIn <> m.global.language or screen.madeDates <> fmtFormatsKey()
end function

' The screen at in the stack, made again in its place: on top, it shows.
function renew(at as integer) as object
    old = m.stack[at]
    old.unobserveField("navigate")
    old.active = false
    screen = makeScreen(old.subtype(), old.route, old.params)
    m.stack[at] = screen
    m.screens.replaceChild(screen, at)
    if at = m.stack.Count() - 1
        watchPanel(screen)
        screen.active = true
    else
        screen.visible = false
    end if
    return screen
end function

sub onNavigate(event as object)
    show(event.getData())
end sub

' nav: { to, params, reset, replace } or { back: true }, with a message
' ({ title, lines }) to show over the screen it leads to.
sub show(nav as object)
    if httpTrue(nav.back)
        inRail = m.rail.isInFocusChain()
        pop()
        ' The page closed by itself: someone in the rail stays there.
        if inRail and m.rail.visible then enterRail()
        if nav.message <> invalid then uiMessage(nav.message.title, nav.message.lines)
        return
    end if
    route = httpString(nav.to)
    name = navScreen(route)
    if name = "" then return
    ' Requests failing together say so once.
    if name = "UnreachableScreen" and m.stack.Count() > 0
        if m.stack.Peek().subtype() = name then return
    end if
    ' A notice shown waits for the next rest; a new screen counts as a
    ' press.
    coverNotice()
    m.pressAt.Mark()
    if httpTrue(nav.reset)
        ' Another profile, sign-in or server: what it played ends.
        m.music.control = "stop"
        while m.stack.Count() > 0
            closeScreen(m.stack.Pop())
        end while
    else if httpTrue(nav.replace) and m.stack.Count() > 0
        closeScreen(m.stack.Pop())
    end if
    ' The new screen in its theme: Midnight outside a profile, the
    ' profile's pick inside one (the one chosen, while the server hasn't
    ' said yet).
    if httpTrue(nav.reset) then m.profileHint = httpNumber(nav.profile, 0)
    themeForRoute(route, m.stack.Count() = 0, false)
    if m.stack.Count() > 0
        covered = m.stack.Peek()
        covered.active = false
        covered.visible = false
    end if
    params = nav.params
    if params = invalid then params = {}
    screen = makeScreen(name, route, params)
    m.stack.Push(screen)
    m.screens.appendChild(screen)
    ' The rail knows its entry before the page takes the focus and closes
    ' it, so it closes on that entry and not the one before.
    placeRail()
    screen.active = true
    launchDialogDone()
    showNotice()
    deepLinkPlay()
end sub

' A screen of the stack, in the language and the theme shown (madeIn,
' madeWith). The players draw in their colors, a light theme's twin's.
function makeScreen(name as string, route as string, params as object) as object
    screen = CreateObject("roSGNode", name)
    ' Pley's type wherever the screen still has the Roku's (Type.brs).
    uiRestyle(screen)
    ' The theme's colors wherever the screen has Midnight's (Paint.brs),
    ' unless it draws its colors itself (a theme field).
    colors = m.global.colors
    if name = "PlayerScreen" or name = "LivePlayerScreen" then colors = m.global.playerColors
    if not screen.hasField("theme") then uiRecolor(screen, colors)
    screen.route = route
    screen.params = params
    screen.addFields({ madeIn: m.global.language, madeWith: m.themeKey, madeDates: fmtFormatsKey() })
    if screen.hasField("requestSummary") then screen.requestSummary = m.top.requestSummary
    screen.observeField("navigate", "onNavigate")
    return screen
end function

sub pop()
    if m.stack.Count() <= 1 then return
    coverNotice()
    m.pressAt.Mark()
    closeScreen(m.stack.Pop())
    top = m.stack.Peek()
    themeForRoute(top.route, m.stack.Count() = 1, false)
    ' Made in a language or theme shown before: made again, asking anew.
    if stale(top)
        renew(m.stack.Count() - 1)
        placeRail()
        launchDialogDone()
        showNotice()
        deepLinkPlay()
        return
    end if
    top.visible = true
    top.active = true
    placeRail()
    launchDialogDone()
    ' Played video, or signing in, ended: a notice waiting shows, once the
    ' remote rests from coming back.
    showNotice()
    ' "Who's watching?" or a sign-in left with Back: a deep link that
    ' waited behind it plays now, not when a later screen opens.
    deepLinkPlay()
end sub

sub closeScreen(screen as object)
    ' A player closed before it played: a launch's beacon held for a deep
    ' link goes (Ui.brs's uiLaunchFree; nothing once it played).
    kind = screen.subtype()
    if kind = "PlayerScreen" or kind = "LivePlayerScreen" then uiLaunchFree()
    screen.unobserveField("navigate")
    screen.active = false
    m.screens.removeChild(screen)
end sub

function onKeyEvent(key as string, press as boolean) as boolean
    ' Left that the page left (it was at its edge), or Back on Home: the
    ' rail, where the page has one.
    if press and m.rail.visible and not m.rail.isInFocusChain()
        if key = "left" or (key = "back" and m.stack.Count() = 1)
            enterRail()
            return true
        end if
    end if
    if press and key = "back" and m.stack.Count() > 1
        pop()
        return true
    end if
    ' Back on the first screen leaves the app.
    return false
end function

' --- The rail (Rail.xml) ---

' The routes whose pages have the rail at their left, as the Android TV
' app's browsing pages and Now Playing do; the others (the players,
' signing in, a page of text) have the screen to themselves.
function railRoutes() as object
    return { home: true, library: true, grid: true, collections: true, collection: true, search: true, discover: true, discoverList: true, requests: true, settings: true, appearance: true, live: true, recordingShow: true, details: true, show: true, person: true, playlist: true, history: true, sortLibraries: true, album: true, artist: true, requestTitle: true, nowPlaying: true }
end function

' The rail's entries, as Home's menu was (Home.brs's homeMenu): the
' profile first, its avatar (its picture, or its initial on its color)
' and its name over Switch profile, its place kept while the server
' hasn't said who it is, so nothing moves as it does; then each entry
' with its icon, Discover with the number of what waits in the requests
' (reqBadge).
sub buildRail()
    summary = reqSummaryOf(m.top.requestSummary)
    discover = reqShowsDiscover(summary)
    libraries = httpArray(m.top.railLibraries)
    entries = homeMenu(libraries, m.top.railLive, discover, m.global.music.state <> "stopped")
    session = m.global.session
    if session.signedIn
        profile = { title: "", subtitle: t("settings.rows.switchProfile"), action: "profiles", avatar: true, initial: "", image: "" }
        name = session.profileName
        avatar = session.profileAvatar
        if name <> invalid and name <> "" and avatar <> invalid and avatar.initial <> invalid
            profile.Append({ title: name, initial: avatar.initial, color: avatar.color, ink: avatar.ink, image: urlImage(session.server, avatar.picture, 56) })
        end if
        entries.Unshift(profile)
    end if
    for each entry in entries
        entry.icon = homeMenuIcon(entry)
        if entry.action = "discover"
            badge = reqBadge(summary)
            entry.count = badge.count
            entry.danger = badge.danger
        end if
    end for
    shown = FormatJson(entries)
    if shown = m.railShown then return
    m.railShown = shown
    m.rail.entries = entries
end sub

' The rail shows over the pages that have it, the current page's entry
' marked: a library's by its id, a page of the menu by its route; a page
' opened from those (a title's) keeps the entry it came from, kept on the
' page itself, so going back to it after another entry's page (Now
' Playing) marks its own again.
sub placeRail()
    if m.stack.Count() = 0
        m.rail.visible = false
        return
    end if
    top = m.stack.Peek()
    m.rail.visible = railRoutes().DoesExist(top.route)
    current = ""
    if top.route = "home" then current = "home"
    if top.route = "library" and top.params <> invalid and top.params.library <> invalid then current = "library:" + urlValue(top.params.library.id)
    if top.route = "search" or top.route = "discover" or top.route = "settings" or top.route = "live" or top.route = "collections" then current = top.route
    ' The requests open from Discover's button.
    if top.route = "requests" then current = "discover"
    if top.route = "grid" and top.params <> invalid and top.params.kind = "playlists" then current = "playlists"
    if top.route = "nowPlaying" then current = "nowPlaying"
    if current = "" and top.hasField("railEntry") then current = top.railEntry
    if current = "" then current = m.rail.current
    if not top.hasField("railEntry") then top.addFields({ railEntry: current })
    m.rail.current = current
    m.rail.home = m.stack.Count() = 1
    watchPanel(top)
end sub

' The side panel of the page on top (its child "panel": a row's choices, a
' title's menus, a library's sort and filters) dims the page under it,
' and the rail with it while it shows: the rail is over the pages, out of
' the page's dim. Looked for among the page's own children: findNode goes
' on to the rest of the scene (another page's panel, the rail's own).
sub watchPanel(top as object)
    panel = invalid
    for each child in top.getChildren(-1, 0)
        if child.id = "panel" then panel = child
    end for
    if m.pagePanel <> invalid
        if panel <> invalid and panel.isSameNode(m.pagePanel) then return
        m.pagePanel.unobserveFieldScoped("visible")
    end if
    m.pagePanel = panel
    if panel <> invalid then panel.observeFieldScoped("visible", "onPagePanel")
    onPagePanel()
end sub

sub onPagePanel()
    m.rail.dimmed = m.pagePanel <> invalid and m.pagePanel.visible
end sub

' Left at a page's edge (the page left it), or Back on Home: the rail
' takes the focus, and gives it back where it was.
sub enterRail()
    m.railReturn = focusedNode()
    m.rail.setFocus(true)
end sub

sub onRailLeave()
    if m.stack.Count() = 0 then return
    top = m.stack.Peek()
    node = m.railReturn
    m.railReturn = invalid
    if node <> invalid and railReaches(node, top)
        node.setFocus(true)
    else
        top.setFocus(true)
    end if
end sub

' Whether node is still on screen in top, the page on top.
function railReaches(node as object, top as object) as boolean
    for i = 1 to 40
        if node = invalid then return false
        if node.hasField("visible") and not node.visible then return false
        if node.isSameNode(top) then return true
        node = node.getParent()
    end for
    return false
end function

' An entry chosen: its page, from Home (the pages over Home close), as the
' Android TV app's rail switches pages. Home itself: back to its page.
sub onRailChosen()
    entry = m.rail.chosen
    if entry = invalid then return
    action = entry.action
    nav = invalid
    if action = "search" then nav = { to: "search" }
    if action = "discover" then nav = { to: "discover" }
    if action = "live" then nav = { to: "live" }
    if action = "settings" then nav = { to: "settings" }
    if action = "profiles" then nav = { to: "profiles" }
    if action = "nowPlaying" and m.global.music.state <> "stopped" then nav = { to: "nowPlaying" }
    if action = "library" then nav = { to: "library", params: { library: entry.library } }
    if action = "playlists" then nav = { to: "grid", params: { kind: "playlists", id: 0, title: t("browse.menu.playlists") } }
    if action = "collections" then nav = { to: "collections", params: { libraries: httpArray(m.top.railLibraries) } }
    ' Over Home, the pages before close: the rail switches pages.
    while m.stack.Count() > 1
        closeScreen(m.stack.Pop())
    end while
    home = m.stack.Peek()
    m.railReturn = invalid
    if nav = invalid
        ' Made in a language or theme shown before: made again.
        themeForRoute(home.route, true, false)
        if stale(home)
            home = renew(0)
        else
            home.visible = true
            home.active = true
        end if
        placeRail()
        ' Home put the focus back where it was as it became active: on
        ' the screen itself, nothing would show it, and a key would be lost.
        if not home.isInFocusChain() then home.setFocus(true)
        return
    end if
    show(nav)
end sub
