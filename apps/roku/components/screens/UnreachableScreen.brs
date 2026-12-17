sub init()
    m.title = m.top.findNode("title")
    m.text = m.top.findNode("text")
    m.buttons = m.top.findNode("buttons")
    m.buttons.buttons = [t("common.actions.tryAgain"), t("signin.unreachable.switchServer")]
    m.buttons.observeField("buttonSelected", "onButton")
    m.top.observeField("active", "onActive")
end sub

sub onActive()
    if not m.top.active then return
    session = m.global.session
    m.title.text = t("signin.unreachable.title", { name: session.serverName })
    ' Another device at the address (a server set up anew answers with new
    ' keys): what to do, rather than to check that the server is on.
    words = "signin.unreachable.body"
    if httpString(m.top.params.reason) = "another" then words = "signin.unreachable.another"
    m.text.text = t(words, { address: urlDisplayAddress(session.server) })
    m.buttons.setFocus(true)
    uiLaunched()
end sub

sub onButton(event as object)
    if event.getData() = 1
        uiNavigate({ to: "servers", reset: true })
        return
    end if
    retry = m.top.params.retry
    if retry = invalid or httpString(retry.to) = "" then retry = { to: "home", params: {} }
    uiNavigate({ to: retry.to, params: retry.params, replace: true })
end sub
