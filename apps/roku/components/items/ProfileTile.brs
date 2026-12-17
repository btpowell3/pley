sub init()
    m.c = uiColors()
    uiRecolor(m.top, m.c)
    m.ring = m.top.findNode("ring")
    m.face = m.top.findNode("face")
    m.initial = m.top.findNode("initial")
    m.picture = m.top.findNode("picture")
    m.name = m.top.findNode("name")
    m.needs = m.top.findNode("needs")
    ' Pley's type where the markup names Roku's (a list's items are made
    ' after the scene restyled the screen).
    uiRestyle(m.top)
end sub

sub onContent()
    profile = m.top.itemContent
    if profile = invalid then return
    ' The profile's own colors (Avatar.brs), whatever the theme.
    m.face.blendColor = profile.color
    m.initial.color = profile.ink
    m.initial.font = uiFontFor(profile.initial, "bold", 56)
    m.initial.text = profile.initial
    m.name.text = profile.title
    m.needs.text = profile.subtitle
    ' A name in Chinese has a font with its characters.
    m.nameFonts = [uiFontFor(profile.title, "medium", 28), uiFontFor(profile.title, "bold", 28)]
    ' The scene's agent carries the token, which a household's pictures need.
    m.picture.setHttpAgent(m.top.getScene().getHttpAgent())
    m.picture.uri = profile.image
    onFocus()
end sub

sub onFocus()
    focused = m.top.itemHasFocus and m.top.gridHasFocus
    m.ring.visible = focused
    if m.nameFonts = invalid then return
    if focused
        m.name.font = m.nameFonts[1]
    else
        m.name.font = m.nameFonts[0]
    end if
end sub
