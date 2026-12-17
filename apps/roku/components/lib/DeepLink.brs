' Deep links (docs/ROKU.md, "Deep links"): Roku, or a tool that sends
' one, launches Pley with a contentId and a mediaType, or sends them while
' it runs (an roInputEvent), and Pley plays what they name as a cast from
' the user's remote would (Cast.brs), where its Play starts it. The
' contentId is a title's id on the server signed in to, a Live TV
' channel's for a live mediaType.

' The mediaTypes that name a title: a movie, an episode, a short video or
' a TV special plays; a show or a season plays its next episode.
function deepLinkTitleTypes() as object
    return ["movie", "episode", "shortformvideo", "tvspecial", "series", "season"]
end function

' The mediaTypes that name a live channel.
function deepLinkLiveTypes() as object
    return ["livefeed", "sportsevent"]
end function

' What a deep link asks for (args: the launch's parameters or the input
' event's, their keys in any case, as Roku sends them), in castAction's
' shape: { act: "item", itemId, ... } where Play starts, with the user's
' own tracks; { act: "channel", channelId }; or { act: "none" } for a
' link without both, an id that isn't one (a whole number from 1, nine
' digits at most) or a mediaType Pley doesn't play, which leaves Pley
' where it is.
function deepLinkAction(args as dynamic) as object
    none = { act: "none" }
    if GetInterface(args, "ifAssociativeArray") = invalid then return none
    contentId = httpString(args.Lookup("contentid"))
    mediaType = LCase(httpString(args.Lookup("mediatype")))
    if not CreateObject("roRegex", "^[0-9]{1,9}$", "").IsMatch(contentId) then return none
    id = contentId.ToInt()
    if id <= 0 then return none
    if deepLinkHas(deepLinkLiveTypes(), mediaType) then return { act: "channel", channelId: id }
    if deepLinkHas(deepLinkTitleTypes(), mediaType)
        return { act: "item", itemId: id, startMs: -1, shuffle: false, audioIndex: -2, subtitleIndex: -2 }
    end if
    return none
end function

' Whether the deep link waiting (link: { action, server }, the server the
' one it came for, "" when none was chosen yet) plays now: "wait" until
' the app has started, casts are taken (Cast.brs's castTakes: past the
' sign-in and "Who's watching?"), the profile is known (a request made
' before it is goes unanswered), no cast is switching profiles and the
' server answers (the screen on top isn't "unreachable"); then "drop" for
' a link that came for another server than the one now, whose titles have
' other ids; else "play". now: { booted, taken, profileId, switching,
' server, route: the screen on top's }.
function deepLinkNow(link as dynamic, now as object) as string
    if link = invalid then return "wait"
    if not now.booted or not now.taken or now.profileId <= 0 or now.switching or now.route = "unreachable" then return "wait"
    if link.server <> "" and link.server <> now.server then return "drop"
    return "play"
end function

' What follows a deep link's request that failed (error: the API task's):
' "unreachable", the server doesn't answer: its screen shows, and the link
' waits for Try again; "again", the sign-in ended or the profile changed:
' the link waits until Pley may play it again; "drop", anything else (a
' title the server doesn't have): it is said, as for a cast, and the link
' goes.
function deepLinkFailed(error as dynamic) as string
    error = httpString(error)
    if error = "network" then return "unreachable"
    if error = "signed_out" or error = "profile_changed" then return "again"
    return "drop"
end function

function deepLinkHas(list as object, value as string) as boolean
    for each entry in list
        if entry = value then return true
    end for
    return false
end function
