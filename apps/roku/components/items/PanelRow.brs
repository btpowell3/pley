sub init()
    ' The pages' colors, a player's once its content says it is in one.
    m.c = uiColors()
    m.name = m.top.findNode("name")
    m.note = m.top.findNode("note")
    m.value = m.top.findNode("value")
    m.check = m.top.findNode("check")
    m.before = m.top.findNode("before")
    m.fill = m.top.findNode("fill")
    m.switch = m.top.findNode("switch")
    m.track = m.top.findNode("track")
    m.thumb = m.top.findNode("thumb")
    m.name.font = uiType("label")
    m.note.font = uiType("caption")
    m.value.font = uiType("caption")
    m.content = invalid
    m.opens = false
    m.stepper = false
    m.rowWidth = 608
    m.rowHeight = 88
end sub

' The row's size, the list's: the words between 32 px either side and the
' check, the check (or the switch) in the middle at the right.
sub onLayout()
    if m.top.width > 0 then m.rowWidth = m.top.width
    if m.top.height > 0 then m.rowHeight = m.top.height
    m.fill.width = m.rowWidth
    m.fill.height = m.rowHeight
    m.note.width = m.rowWidth - 120
    m.value.height = m.rowHeight
    m.check.translation = [m.rowWidth - 72, (m.rowHeight - 40) / 2]
    m.switch.translation = [m.rowWidth - 112, (m.rowHeight - 44) / 2]
    placeWords()
end sub

sub onContent()
    entry = m.top.itemContent
    if entry = invalid then return
    m.c = uiItemColors(entry)
    ' A stepper's value changes in place, as Left and Right step it.
    if m.content = invalid or not m.content.isSameNode(entry)
        if m.content <> invalid and m.stepper then m.content.unobserveFieldScoped("value")
        m.stepper = entry.hasField("stepper") and entry.stepper = true
        if m.stepper then entry.observeFieldScoped("value", "onStepped")
    end if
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
    if m.stepper
        m.check.uri = "pkg:/images/ui/icon-chevron-right-40.png"
    else if arrow = "up"
        m.check.uri = "pkg:/images/ui/icon-arrow-up-narrow-wide-40.png"
    else if arrow = "down"
        m.check.uri = "pkg:/images/ui/icon-arrow-down-wide-narrow-40.png"
    else if m.opens
        m.check.uri = "pkg:/images/ui/icon-chevron-right-40.png"
    else
        m.check.uri = "pkg:/images/ui/icon-check-40.png"
    end if
    m.switch.visible = entry.hasField("switch") and entry.switch = true
    m.check.visible = not m.switch.visible and (arrow <> "" or m.opens or m.stepper or (entry.hasField("checked") and entry.checked = true))
    m.before.visible = m.stepper
    placeWords()
    onFocus()
end sub

' A stepper's new value, its chevrons with it.
sub onStepped()
    if m.content = invalid then return
    m.value.text = m.content.value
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
    if m.switch.visible then m.name.width = m.rowWidth - 112 - 24 - 32
    if not m.value.visible then return
    right = m.rowWidth - 32
    if m.check.visible then right = m.rowWidth - 88
    if m.stepper
        ' The value centered between the chevrons, as far apart as the
        ' widest of its choices needs, so they stay put as it steps.
        valueWidth = stepperWidth()
        right = m.rowWidth - 76
        m.value.translation = [right - valueWidth, 0]
        m.value.width = valueWidth
        m.value.horizAlign = "center"
        m.before.translation = [right - valueWidth - 44, (m.rowHeight - 40) / 2]
        m.name.width = right - valueWidth - 44 - 24 - 32
        return
    end if
    m.value.horizAlign = "right"
    m.value.width = 0
    valueWidth = Int(m.value.boundingRect().width) + 2
    ' The name keeps a third of the row, a long value cut short instead.
    most = right - 32 - 24 - Int(m.rowWidth / 3)
    if valueWidth > most then valueWidth = most
    m.value.translation = [right - valueWidth, 0]
    m.value.width = valueWidth
    m.name.width = right - valueWidth - 24 - 32
end sub

' The widest of a stepper's choices (its content's choices, else its
' value), as the value's label draws them.
function stepperWidth() as integer
    shown = m.value.text
    choices = [shown]
    if m.content <> invalid and m.content.hasField("choices") and GetInterface(m.content.choices, "ifArray") <> invalid then choices = m.content.choices
    widest = 0
    m.value.width = 0
    for each choice in choices
        m.value.text = choice
        width = Int(m.value.boundingRect().width) + 2
        if width > widest then widest = width
    end for
    m.value.text = shown
    return widest
end function

sub onFocus()
    focused = m.top.itemHasFocus and m.top.listHasFocus
    m.fill.visible = focused
    m.fill.blendColor = m.c.accent
    if m.switch.visible then paintSwitch(focused)
    if m.stepper
        ' The value in the words' color, the chevrons quieter, one at its
        ' end quieter still.
        m.name.color = m.c.fg
        m.value.color = m.c.fg
        chevrons = m.c.subtle
        if focused
            m.name.color = m.c.accentFg
            m.value.color = m.c.accentFg
            chevrons = m.c.accentFg
        end if
        m.before.blendColor = chevrons
        m.check.blendColor = chevrons
        m.before.opacity = 1
        m.check.opacity = 1
        if m.content <> invalid and m.content.hasField("first") and m.content.first = true then m.before.opacity = 0.3
        if m.content <> invalid and m.content.hasField("last") and m.content.last = true then m.check.opacity = 0.3
        return
    end if
    m.check.opacity = 1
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

' The switch as Settings' rows have it: the accent track with its thumb at
' the right when on; on the accent row, dark instead.
sub paintSwitch(focused as boolean)
    on = m.content <> invalid and m.content.hasField("checked") and m.content.checked = true
    if on
        m.thumb.translation = [42, 6]
        m.track.blendColor = m.c.accent
        m.thumb.blendColor = m.c.accentFg
        if focused
            m.track.blendColor = m.c.accentFg
            m.thumb.blendColor = m.c.accent
        end if
        return
    end if
    m.thumb.translation = [6, 6]
    m.track.blendColor = m.c.surface3
    m.thumb.blendColor = m.c.muted
    if focused
        m.track.blendColor = themeAlpha(m.c.accentFg, "66")
        m.thumb.blendColor = m.c.accentFg
    end if
end sub
