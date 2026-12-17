' Deep links (DeepLink.brs): what a launch's or an input event's
' contentId and mediaType ask the app to play.

function deepLinkTestItem(id as integer) as object
    return { act: "item", itemId: id, startMs: -1, shuffle: false, audioIndex: -2, subtitleIndex: -2 }
end function

' Every mediaType of a title plays the title where its Play starts it; a
' show's or a season's plays its next episode (Cast.brs's castItemPlay).
sub test_deep_link_titles()
    tkEqual(deepLinkAction({ contentId: "42", mediaType: "movie" }), deepLinkTestItem(42))
    tkEqual(deepLinkAction({ contentId: "43", mediaType: "episode" }), deepLinkTestItem(43))
    tkEqual(deepLinkAction({ contentId: "44", mediaType: "series" }), deepLinkTestItem(44))
    tkEqual(deepLinkAction({ contentId: "45", mediaType: "season" }), deepLinkTestItem(45))
    tkEqual(deepLinkAction({ contentId: "46", mediaType: "shortFormVideo" }), deepLinkTestItem(46))
    tkEqual(deepLinkAction({ contentId: "47", mediaType: "tvSpecial" }), deepLinkTestItem(47))
end sub

sub test_deep_link_live_channels()
    tkEqual(deepLinkAction({ contentId: "7", mediaType: "livefeed" }), { act: "channel", channelId: 7 })
    tkEqual(deepLinkAction({ contentId: "8", mediaType: "sportsEvent" }), { act: "channel", channelId: 8 })
end sub

' The keys come in lowercase from main.brs, and in any case from anywhere
' else; mediaTypes too.
sub test_deep_link_in_any_case()
    tkEqual(deepLinkAction({ contentid: "42", mediatype: "movie" }), deepLinkTestItem(42), "as main.brs passes them")
    tkEqual(deepLinkAction({ CONTENTID: "42", MEDIATYPE: "MOVIE" }), deepLinkTestItem(42))
end sub

' A launch's other parameters are left: a link is its contentId and its
' mediaType.
sub test_deep_link_with_the_launch_parameters()
    args = { action: "display", contentid: "42", instant_on_run_mode: "foreground", isexternal: true, mediatype: "episode", source: "hs-search", splashTime: "0" }
    tkEqual(deepLinkAction(args), deepLinkTestItem(42))
end sub

' Anything else leaves the app where it is: a launch from the Home screen,
' a link without both, an id that isn't one, a mediaType Pley doesn't play.
sub test_deep_link_that_names_nothing()
    none = { act: "none" }
    tkEqual(deepLinkAction({ source: "homescreen" }), none, "a launch from the Home screen")
    tkEqual(deepLinkAction({}), none)
    tkEqual(deepLinkAction(invalid), none)
    tkEqual(deepLinkAction("contentId=42"), none, "not the parameters")
    tkEqual(deepLinkAction({ contentId: "42" }), none, "no mediaType")
    tkEqual(deepLinkAction({ mediaType: "movie" }), none, "no contentId")
    tkEqual(deepLinkAction({ contentId: "", mediaType: "movie" }), none)
    tkEqual(deepLinkAction({ contentId: "0", mediaType: "movie" }), none, "no title is 0")
    tkEqual(deepLinkAction({ contentId: "-4", mediaType: "movie" }), none)
    tkEqual(deepLinkAction({ contentId: "4.5", mediaType: "movie" }), none)
    tkEqual(deepLinkAction({ contentId: " 42", mediaType: "movie" }), none)
    tkEqual(deepLinkAction({ contentId: "series=myShow|Season=1|Episode=1", mediaType: "episode" }), none, "another app's shape")
    tkEqual(deepLinkAction({ contentId: "1234567890", mediaType: "movie" }), none, "past nine digits")
    tkEqual(deepLinkAction({ contentId: 42, mediaType: "movie" }), none, "Roku sends text")
    tkEqual(deepLinkAction({ contentId: "42", mediaType: "game" }), none, "a mediaType Pley doesn't play")
end sub

sub test_deep_link_largest_id()
    tkEqual(deepLinkAction({ contentId: "999999999", mediaType: "movie" }), deepLinkTestItem(999999999))
    tkEqual(deepLinkAction({ contentId: "000000042", mediaType: "movie" }), deepLinkTestItem(42), "leading zeros")
end sub

' A link waiting on server s, and the app ready to play it unless changed.
function deepLinkTestWaiting(server as string) as object
    return { action: deepLinkTestItem(42), server: server }
end function

function deepLinkTestNow(fields as object) as object
    now = { booted: true, taken: true, profileId: 3, switching: false, server: "https://pley.example", route: "home" }
    now.Append(fields)
    return now
end function

sub test_deep_link_plays_once_the_app_is_ready()
    link = deepLinkTestWaiting("https://pley.example")
    tkEqual(deepLinkNow(link, deepLinkTestNow({})), "play")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ route: "details" })), "play", "over any screen")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ route: "player" })), "play", "in place of what plays")
    tkEqual(deepLinkNow(invalid, deepLinkTestNow({})), "wait", "none waiting")
end sub

' It waits for the start, the sign-in and "Who's watching?", and for the
' profile to be known: a request made before it is goes unanswered.
sub test_deep_link_waits_for_the_sign_in_and_the_profile()
    link = deepLinkTestWaiting("https://pley.example")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ booted: false, taken: false, profileId: 0, route: "" })), "wait", "before the first screen")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ taken: false, profileId: 0, route: "link" })), "wait", "signing in")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ taken: false, route: "profiles" })), "wait", "who's watching")
    tkEqual(deepLinkNow(link, deepLinkTestNow({ profileId: 0 })), "wait", "Home before the profile is known")
end sub

sub test_deep_link_waits_for_a_casts_switch_of_profiles()
    tkEqual(deepLinkNow(deepLinkTestWaiting("https://pley.example"), deepLinkTestNow({ switching: true })), "wait")
end sub

' A server that doesn't answer isn't asked again until Try again leaves
' its screen.
sub test_deep_link_waits_while_the_server_does_not_answer()
    tkEqual(deepLinkNow(deepLinkTestWaiting("https://pley.example"), deepLinkTestNow({ route: "unreachable" })), "wait")
end sub

' Another server's titles have other ids. A link that came before a
' server was chosen plays on the one then signed in to.
sub test_deep_link_is_dropped_on_another_server()
    tkEqual(deepLinkNow(deepLinkTestWaiting("https://other.example"), deepLinkTestNow({})), "drop")
    tkEqual(deepLinkNow(deepLinkTestWaiting(""), deepLinkTestNow({})), "play", "launched at Choose your server")
    tkEqual(deepLinkNow(deepLinkTestWaiting("https://other.example"), deepLinkTestNow({ taken: false, route: "servers" })), "wait", "decided once it could play")
end sub

' A link's own request that failed: the server not answering shows its
' screen and the link waits for Try again; a sign-in that ended or a
' profile that changed leaves it waiting; anything else drops it.
sub test_deep_link_after_a_failed_request()
    tkEqual(deepLinkFailed("network"), "unreachable")
    tkEqual(deepLinkFailed("signed_out"), "again")
    tkEqual(deepLinkFailed("profile_changed"), "again")
    tkEqual(deepLinkFailed("not_found"), "drop", "a title the server doesn't have")
    tkEqual(deepLinkFailed("forbidden"), "drop")
    tkEqual(deepLinkFailed(invalid), "drop")
end sub
