sub init()
    m.c = uiColors()
    uiRecolor(m.top, m.c)
    m.fill = m.top.findNode("fill")
    m.number = m.top.findNode("number")
    m.playing = m.top.findNode("playing")
    m.title = m.top.findNode("title")
    m.subtitle = m.top.findNode("subtitle")
    m.duration = m.top.findNode("duration")
    m.isCurrent = false
    ' Pley's type where the markup names Roku's (a list's items are made
    ' after the scene restyled the screen).
    uiRestyle(m.top)
    m.title.font = uiType("bodyLarge")
    m.subtitle.font = uiType("body")
    m.number.font = uiType("body")
    m.duration.font = uiType("body")
end sub

sub onContent()
    track = m.top.itemContent
    if track = invalid then return
    m.isCurrent = track.hasField("current") and track.current = true
    m.number.text = track.number
    m.number.visible = not m.isCurrent
    m.playing.visible = m.isCurrent
    m.title.text = track.title
    m.subtitle.text = track.subtitle
    m.duration.text = track.duration
    onFocus()
end sub

' As Android TV's: the track playing on a wash of the words' color and in
' the accent (a light theme's surface, white, would outshine the focused
' one); focused, the accent fills the row and the words go dark on it.
sub onFocus()
    focused = m.top.itemHasFocus and m.top.listHasFocus
    m.fill.visible = focused or m.isCurrent
    if focused
        words = m.c.accentFg
        m.fill.blendColor = m.c.accent
        m.title.color = words
        m.subtitle.color = themeAlpha(words, "CC")
        m.number.color = words
        m.duration.color = words
        m.playing.blendColor = words
        return
    end if
    m.fill.blendColor = themeAlpha(m.c.fg, "0F")
    m.title.color = m.c.fg
    if m.isCurrent then m.title.color = m.c.accent
    m.subtitle.color = m.c.muted
    m.number.color = m.c.subtle
    m.duration.color = m.c.muted
    m.playing.blendColor = m.c.accent
end sub

' As wide as the list's items, the duration at the right, 28 px in.
sub onWidth()
    w = m.top.width
    if w <= 0 then return
    m.fill.width = w
    m.duration.translation = [w - 28 - m.duration.width, 0]
    m.title.width = w - 112 - 28 - m.duration.width - 16
    m.subtitle.width = m.title.width
end sub
