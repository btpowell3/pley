sub init()
    ' The pages' colors, a player's once its content says it is in one.
    m.c = uiColors()
    m.name = m.top.findNode("name")
    m.note = m.top.findNode("note")
    m.value = m.top.findNode("value")
    m.check = m.top.findNode("check")
    m.fill = m.top.findNode("fill")
    m.name.font = uiType("label")
    m.note.font = uiType("caption")
    m.value.font = uiType("caption")
    m.content = invalid
    m.opens = false
    m.rowWidth = 608
    m.rowHeight = 88
end sub

' The row's size, the list's: the words between 32 px either side and the
' check, the check in the middle at the right.
sub onLayout()
    if m.top.width > 0 then m.rowWidth = m.top.width
    if m.top.height > 0 then m.rowHeight = m.top.height
    m.fill.width = m.rowWidth
    m.fill.height = m.rowHeight
    m.note.width = m.rowWidth - 120
    m.value.height = m.rowHeight
    m.check.translation = [m.rowWidth - 72, (m.rowHeight - 40) / 2]
    placeWords()
end sub

sub onContent()
    entry = m.top.itemContent
    if entry = invalid then return
    m.c = uiItemColors(entry)
    m.content = entry
    m.name.text = entry.title
    ' 简体中文 and 繁體中文 among the languages, in a font that has them.
    m.name.font = uiFontFor(entry.title, "medium", 28)
    note = ""
    if entry.description <> invalid then note = entry.description
    m.note.text = note
    m.note.visible = note <> ""
    value = ""
    if entry.hasField("value") then value = entry.value
    m.value.text = value
    m.value.visible = value <> ""
    ' A sort's order shows as its arrow where a check would be: Lucide's
    ' rising and falling bars, as the other apps mark it; a row that opens
    ' another list, a chevron.
    m.opens = entry.hasField("opens") and entry.opens = true
    arrow = ""
    if entry.hasField("arrow") then arrow = entry.arrow
    if arrow = "up"
        m.check.uri = "pkg:/images/ui/icon-arrow-up-narrow-wide-40.png"
    else if arrow = "down"
        m.check.uri = "pkg:/images/ui/icon-arrow-down-wide-narrow-40.png"
    else if m.opens
        m.check.uri = "pkg:/images/ui/icon-chevron-right-40.png"
    else
        m.check.uri = "pkg:/images/ui/icon-check-40.png"
    end if
    m.check.visible = arrow <> "" or m.opens or (entry.hasField("checked") and entry.checked = true)
    placeWords()
    onFocus()
end sub

' With a note, the name sits higher and the note under it. A value ends
' where the check would start, as wide as its words, and the name takes
' the room before it.
sub placeWords()
    if m.note.visible
        m.name.translation = [32, m.rowHeight / 2 - 34]
        m.name.height = 40
        m.note.translation = [32, m.rowHeight / 2 + 4]
    else
        m.name.translation = [32, 0]
        m.name.height = m.rowHeight
    end if
    m.name.width = m.rowWidth - 120
    if not m.value.visible then return
    right = m.rowWidth - 32
    if m.check.visible then right = m.rowWidth - 88
    m.value.width = 0
    valueWidth = Int(m.value.boundingRect().width) + 2
    ' The name keeps a third of the row, a long value cut short instead.
    most = right - 32 - 24 - Int(m.rowWidth / 3)
    if valueWidth > most then valueWidth = most
    m.value.translation = [right - valueWidth, 0]
    m.value.width = valueWidth
    m.name.width = right - valueWidth - 24 - 32
end sub

sub onFocus()
    focused = m.top.itemHasFocus and m.top.listHasFocus
    m.fill.visible = focused
    m.fill.blendColor = m.c.accent
    if focused
        m.name.color = m.c.accentFg
        m.note.color = themeAlpha(m.c.accentFg, "CC")
        m.value.color = themeAlpha(m.c.accentFg, "CC")
        m.check.blendColor = m.c.accentFg
    else
        m.name.color = m.c.fg
        m.note.color = m.c.muted
        m.value.color = m.c.muted
        ' A chevron as Settings' rows have it; a check in the accent.
        m.check.blendColor = m.c.accent
        if m.opens then m.check.blendColor = m.c.subtle
    end if
end sub
