sub init()
    m.c = uiColors()
    uiRecolor(m.top, m.c)
    m.pill = m.top.findNode("pill")
    m.mark = m.top.findNode("mark")
    m.icon = m.top.findNode("icon")
    m.name = m.top.findNode("name")
    m.sub = m.top.findNode("sub")
    m.countRing = m.top.findNode("countRing")
    m.countBack = m.top.findNode("countBack")
    m.count = m.top.findNode("count")
    m.avatar = m.top.findNode("avatar")
    m.initial = m.top.findNode("initial")
    m.frame = m.top.findNode("frame")
    m.picture = m.top.findNode("picture")
    m.current = false
    m.railOpen = false
    m.danger = false
    m.countBoxWidth = 36
end sub

sub onContent()
    entry = m.top.itemContent
    if entry = invalid then return
    m.name.text = entry.title
    ' The profile: its avatar, where the others have an icon; its picture
    ' over its initial on its color, which shows while the picture loads,
    ' or when it fails, in the profile's colors whatever the theme. Its
    ' place stays empty until the server says who it is.
    profile = entry.hasField("avatar") and entry.avatar = true
    initial = ""
    if entry.hasField("initial") then initial = entry.initial
    picture = ""
    if initial <> ""
        m.avatar.blendColor = entry.color
        m.initial.color = entry.ink
        picture = entry.image
    end if
    if picture <> m.picture.uri
        ' The scene's agent carries the token, which the picture needs.
        if picture <> "" then m.picture.setHttpAgent(m.top.getScene().getHttpAgent())
        m.picture.uri = picture
    end if
    m.frame.visible = picture <> ""
    ' Set with each entry, so a language that changed the family of type
    ' (the rail's entries come again in it) shows in its fonts; a library's
    ' or a profile's name in Chinese has a font with its characters.
    m.name.font = uiFontFor(entry.title, "medium", 28)
    m.initial.font = uiFontFor(initial, "bold", 32)
    m.count.font = uiType("badge")
    m.avatar.visible = initial <> ""
    m.initial.visible = initial <> ""
    m.icon.visible = not profile
    m.initial.text = initial
    if not profile then m.icon.uri = "pkg:/images/ui/icon-" + entry.icon + "-40.png"
    ' Open, the profile's name is over Switch profile, as Android TV's.
    subtitle = ""
    if profile and entry.hasField("subtitle") and entry.title <> "" then subtitle = entry.subtitle
    m.sub.text = subtitle
    m.sub.visible = subtitle <> ""
    if subtitle <> "" then m.sub.font = uiFontFor(subtitle, "medium", 26)
    m.current = entry.hasField("current") and entry.current = true
    m.railOpen = entry.hasField("open") and entry.open = true
    count = 0
    if entry.hasField("count") then count = entry.count
    m.danger = entry.hasField("danger") and entry.danger = true
    for each node in [m.count, m.countBack, m.countRing]
        node.visible = count > 0
    end for
    if count > 0
        text = count.ToStr()
        if count > 99 then text = "99+"
        m.count.text = text
        m.count.width = 0
        boxWidth = m.count.boundingRect().width + 20
        if boxWidth < 36 then boxWidth = 36
        m.countBoxWidth = Int(boxWidth)
    end if
    onHeight()
    onWidth()
    onFocus()
end sub

' The pill as tall as the entry, the icon, the circle, the mark and the
' number in its middle; the profile's name and Switch profile a line
' each around it.
sub onHeight()
    h = m.top.height
    if h <= 0 then h = 80
    m.pill.height = h
    m.mark.translation = [8, (h - 40) / 2]
    m.icon.translation = [52, (h - 40) / 2]
    m.avatar.translation = [44, (h - 56) / 2]
    m.initial.translation = [44, (h - 56) / 2]
    m.frame.translation = [44, (h - 56) / 2]
    if m.sub.visible
        top = (h - 64) / 2
        m.name.translation = [124, top]
        m.name.height = 34
        m.sub.translation = [124, top + 34]
    else
        m.name.translation = [124, 0]
        m.name.height = h
    end if
    ' The number's ring astride the icon's upper right, inside the entry.
    y = (h - 40) / 2 - 24
    if y < 0 then y = 0
    m.countRing.translation = [66, y]
    m.countBack.translation = [70, y + 4]
    m.count.translation = [70, y + 4]
end sub

' The names as wide as the open rail lets them be.
sub onWidth()
    w = m.top.width
    if w <= 0 then w = 520
    m.name.width = w - 180
    m.sub.width = w - 180
    m.count.width = m.countBoxWidth
    m.countBack.width = m.countBoxWidth
    m.countRing.width = m.countBoxWidth + 8
end sub

' Open while the rail is, its focus in the list or in Settings's row
' (railOpen); focused only where the focus is.
sub onFocus()
    open = m.top.listHasFocus or m.railOpen
    focused = m.top.itemHasFocus and m.top.listHasFocus
    m.name.opacity = 0
    if open then m.name.opacity = 1
    m.sub.opacity = m.name.opacity
    m.mark.visible = m.current and not open
    w = m.top.width
    if w <= 0 then w = 520
    if focused
        m.pill.visible = true
        m.pill.blendColor = m.c.accent
        m.pill.width = w - 48
        m.pill.translation = [24, 0]
        m.icon.blendColor = m.c.accentFg
        m.name.color = m.c.accentFg
        m.sub.color = m.c.accentFg
    else if m.current and open
        m.pill.visible = true
        m.pill.blendColor = m.c.surface3
        m.pill.width = w - 48
        m.pill.translation = [24, 0]
        m.icon.blendColor = m.c.fg
        m.name.color = m.c.fg
        m.sub.color = m.c.muted
    else
        m.pill.visible = false
        m.name.color = m.c.fg
        m.sub.color = m.c.muted
        if m.current
            m.icon.blendColor = m.c.fg
        else
            m.icon.blendColor = m.c.muted
        end if
    end if
    ' On the accent pill, an accent number is dark instead.
    m.countRing.blendColor = m.c.bg
    if m.danger
        m.countBack.blendColor = m.c.danger
        m.count.color = m.c.dangerFg
    else if focused
        m.countBack.blendColor = m.c.accentFg
        m.count.color = m.c.accentHover
    else
        m.countBack.blendColor = m.c.accent
        m.count.color = m.c.accentFg
    end if
end sub
