sub init()
    m.c = uiPlayerColors()
    uiRecolor(m.top, m.c)
    m.back = m.top.findNode("back")
    m.number = m.top.findNode("number")
    m.plate = m.top.findNode("plate")
    m.initials = m.top.findNode("initials")
    m.logo = m.top.findNode("logo")
    m.title = m.top.findNode("title")
    m.line = m.top.findNode("line")
    m.track = m.top.findNode("track")
    m.fill = m.top.findNode("fill")
    m.star = m.top.findNode("star")
    m.progress = 0.0
    m.current = false
    ' Logos are often see-through: the initials only where none shows.
    m.logo.observeField("loadStatus", "onLogo")
    ' Pley's type where the markup names Roku's (a list's items are made
    ' after the scene restyled the screen).
    uiRestyle(m.top)
end sub

sub onLogo()
    m.initials.visible = m.logo.uri = "" or m.logo.loadStatus = "failed"
end sub

sub onContent()
    item = m.top.itemContent
    if item = invalid then return
    m.progress = 0.0
    if item.hasField("progress") then m.progress = item.progress
    m.current = item.hasField("current") and item.current = true
    m.number.text = item.number
    m.title.text = item.title
    m.line.text = item.line
    m.initials.text = Left(item.title, 3)
    m.star.visible = item.favorite = true
    m.logo.setHttpAgent(m.top.getScene().getHttpAgent())
    onLayout()
    m.logo.uri = item.image
    onLogo()
    onFocus()
end sub

sub onLayout()
    w = m.top.width
    h = m.top.height
    if w <= 0 or h <= 0 then return
    m.back.width = w
    m.back.height = h
    m.number.translation = [0, 0]
    m.number.height = h
    plateY = Int((h - 64) / 2)
    m.plate.translation = [88, plateY]
    m.initials.translation = [88, plateY]
    m.logo.translation = [96, plateY + 6]
    textX = 220
    textWidth = w - textX - 52
    ' The name alone in the middle when nothing is on, as Android TV's.
    if m.line.text = ""
        m.title.translation = [textX, 0]
        m.title.height = h
        m.title.vertAlign = "center"
    else
        m.title.translation = [textX, Int(h / 2) - 34]
        m.title.height = 0
        m.title.vertAlign = "top"
    end if
    m.title.width = textWidth
    m.line.translation = [textX, Int(h / 2) + 2]
    m.line.width = textWidth
    m.track.translation = [textX, Int(h / 2) + 32]
    m.track.width = textWidth
    m.fill.translation = [textX, Int(h / 2) + 32]
    m.fill.width = Int(textWidth * m.progress)
    m.track.visible = m.progress > 0
    m.fill.visible = m.progress > 0
    m.star.translation = [w - 48, 0]
    m.star.height = h
end sub

' Focused, the accent fills the row and all on it goes dark, the bar of
' what's on too; the channel playing on a wash of the accent, its name in
' the bright accent.
sub onFocus()
    focused = m.top.itemHasFocus and m.top.listHasFocus
    m.back.visible = focused or m.current
    if focused
        words = m.c.accentFg
        m.back.blendColor = m.c.accent
        m.title.color = words
        m.line.color = themeAlpha(words, "CC")
        m.number.color = words
        m.star.color = words
        m.track.color = themeAlpha(words, "40")
        m.fill.color = words
        return
    end if
    m.back.blendColor = themeAlpha(m.c.accent, "26")
    m.title.color = m.c.fg
    if m.current then m.title.color = m.c.accentHover
    m.line.color = m.c.muted
    m.number.color = m.c.subtle
    m.star.color = m.c.accent
    m.track.color = m.c.surface3
    m.fill.color = m.c.accent
end sub
