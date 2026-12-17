sub init()
    m.dim = m.top.findNode("dim")
    m.card = m.top.findNode("card")
    m.back = m.top.findNode("back")
    m.title = m.top.findNode("title")
    m.lines = m.top.findNode("lines")
    m.clip = m.top.findNode("buttonsClip")
    m.buttons = m.top.findNode("buttons")
    ' The keyboard or the PIN pad, whether it shows (until it closes), and
    ' which of the keyboard and the buttons had the focus last.
    m.entry = invalid
    m.shown = false
    m.inside = invalid
    ' Drawn in the players' colors (see onOpen).
    m.dark = false
    ' A column of buttons too tall for the screen: how many show, and the
    ' first of them.
    m.rows = 0
    m.first = 0
    m.top.visible = false
    m.buttons.observeField("buttonSelected", "onButton")
    m.buttons.observeField("buttonFocused", "onButtonFocused")
    m.top.observeField("focusedChild", "onFocusChanged")
end sub

' Android TV's dialog at the Roku's scale (its dp doubled): 48 inside the
' card, 16 between the title and each paragraph, 48 above the buttons, 24
' between them in a row, and at most 1120 wide, unless the keyboard is
' wider; the screen's title-safe height for the whole card.
function dialogSizes() as object
    return { pad: 48, gap: 16, entryGap: 32, buttonsGap: 48, rowGap: 24, columnGap: 16, button: 72, buttonWidth: 240, least: 544, most: 1024, height: 960 }
end function

' Shown by the scene: laid out for what it holds, in the theme's colors
' (the player's over a player), the focus on the keyboard or the pad, else
' on the button it starts on. A card that holds the keyboard or the pad is
' in the player's colors too, as Roku's keyboards are (MainScene's
' showTheme): only dark keys hide the black line Roku draws between them.
sub onOpen()
    if not m.top.open or m.shown then return
    m.shown = true
    kind = m.top.kind
    m.dark = m.top.dark or kind = "keyboard" or kind = "pin"
    c = uiColorsOf(m.dark)
    m.dim.color = themeShade(c, 0.5)
    m.back.color = c.surface2
    layOut(c)
    m.top.visible = true
    if m.entry <> invalid
        m.entry.setFocus(true)
    else
        focusButtons()
    end if
end sub

sub layOut(c as object)
    size = dialogSizes()
    kind = m.top.kind
    if kind = "keyboard" or kind = "pin" then makeEntry(kind, c)
    entryWidth = 0
    entryHeight = 0
    if m.entry <> invalid
        bounds = m.entry.boundingRect()
        entryWidth = bounds.width
        entryHeight = bounds.height
        ' Not measured yet: Roku's sizes at 1080 lines, its keys and its
        ' text box.
        if entryWidth <= 0 or entryHeight <= 0
            entryWidth = 1395
            entryHeight = 453
            if kind = "pin"
                entryWidth = 408
                entryHeight = 468
            end if
        end if
    end if

    ' The buttons, before they're measured: a row unless a menu or too wide.
    labels = m.top.buttons
    if labels = invalid then labels = []
    m.buttons.dark = m.dark
    m.buttons.dangerButton = m.top.dangerButton
    column = m.top.menu
    m.buttons.minWidth = size.buttonWidth
    m.buttons.layoutDirection = "horiz"
    m.buttons.itemSpacings = [size.rowGap]
    m.buttons.buttons = labels
    rowWidth = m.buttons.boundingRect().width
    if rowWidth > size.most and labels.Count() > 1 then column = true

    ' As wide as its words, its buttons or its keyboard, within the least
    ' and the most; the words wrap past that.
    titleFont = uiFontFor(m.top.title, "bold", 32)
    widest = textWidth(m.top.title, titleFont)
    ' The paragraphs ({ words, font, color }), the address last.
    texts = []
    color = c.muted
    if m.top.problem then color = c.danger
    lines = m.top.message
    if lines = invalid then lines = []
    for each words in lines
        texts.Push({ words: words, font: uiFontFor(words, "regular", 28), color: color })
    end for
    if m.top.link <> "" then texts.Push({ words: m.top.link, font: uiFontFor(m.top.link, "bold", 32), color: c.accent })
    for each text in texts
        widest = maxOf(widest, textWidth(text.words, text.font))
    end for
    if column
        for each words in labels
            widest = maxOf(widest, textWidth(words, uiFontFor(words, "medium", 28)) + 64)
        end for
    else
        widest = maxOf(widest, rowWidth)
    end if
    width = minOf(maxOf(widest, size.least), size.most)
    width = Int(maxOf(width, entryWidth) + 0.5)

    y = size.pad
    m.title.update({ font: titleFont, color: c.fg, text: m.top.title, width: width, lineSpacing: 6, translation: [size.pad, y] })
    y = y + m.title.boundingRect().height
    m.lines.removeChildrenIndex(m.lines.getChildCount(), 0)
    for each text in texts
        y = y + size.gap
        ' A long one (a server's error) is cut at a word, after six lines.
        label = m.lines.createChild("Label")
        label.update({ font: text.font, color: text.color, text: text.words, width: width, wrap: true, maxLines: 6, ellipsizeOnBoundary: true, lineSpacing: 6, translation: [size.pad, y] })
        y = y + label.boundingRect().height
    end for
    ' The keyboard as wide as the card's inside; the PIN pad, narrower,
    ' in its middle.
    if m.entry <> invalid
        y = y + size.entryGap
        m.entry.translation = [size.pad + Int((width - entryWidth) / 2), y]
        y = y + entryHeight
    end if

    m.rows = 0
    m.first = 0
    if labels.Count() > 0
        y = y + size.buttonsGap
        if column
            m.buttons.update({ layoutDirection: "vert", itemSpacings: [size.columnGap], minWidth: width })
            m.clip.translation = [size.pad, y]
            ' A column taller than the screen leaves room scrolls.
            room = size.height - y - size.pad
            pitch = size.button + size.columnGap
            shown = labels.Count()
            if shown * pitch - size.columnGap > room
                m.rows = Int((room + size.columnGap) / pitch)
                if m.rows < 1 then m.rows = 1
                shown = m.rows
            end if
            height = shown * pitch - size.columnGap
            m.clip.clippingRect = [0, 0, width, height]
            y = y + height
        else
            m.clip.translation = [size.pad + width - rowWidth, y]
            ' The row's own room and some around it: a Roku draws nothing
            ' inside a clippingRect of [0, 0, 0, 0], where brs-node draws all.
            m.clip.clippingRect = [-12, -12, rowWidth + 24, size.button + 24]
            y = y + size.button
        end if
        m.buttons.translation = [0, 0]
    end if
    height = y + size.pad
    m.back.width = width + size.pad * 2
    m.back.height = height
    m.card.translation = [Int((1920 - m.back.width) / 2), Int((1080 - height) / 2)]
end sub

' Roku's keyboard or PIN pad, with its text box, in the card's colors.
sub makeEntry(kind as string, c as object)
    if kind = "pin"
        m.entry = m.card.createChild("DynamicPinPad")
    else
        m.entry = m.card.createChild("DynamicKeyboard")
    end if
    ' The keys a step above the card, as its text box is.
    palette = uiPalette(c)
    keys = palette.colors
    keys.KeyboardColor = c.surface3
    palette.colors = keys
    m.entry.palette = palette
    field = m.entry.textEditBox
    if kind = "pin"
        ' PINs are 4 to 8 digits: the pad takes 4 unless told (its own
        ' field on a Roku, its text box's in brs-node).
        if m.entry.hasField("maxTextLength") then m.entry.maxTextLength = 8
        if field <> invalid then field.maxTextLength = 8
        m.entry.observeField("text", "onPinTyped")
        return
    end if
    m.entry.text = m.top.text
    if field <> invalid
        field.hintText = m.top.hint
        ' Words given before (a name to change) are typed on from their end.
        field.cursorPosition = Len(m.top.text)
    end if
    m.entry.observeField("text", "onTyped")
end sub

sub onTyped()
    m.top.text = m.entry.text
end sub

sub onPinTyped()
    m.top.pin = m.entry.text
end sub

' The focus on the buttons, on the one it starts on.
sub focusButtons()
    count = m.buttons.buttons.Count()
    if count = 0
        m.top.setFocus(true)
        return
    end if
    at = m.top.focusButton
    if at < 0 or at >= count then at = 0
    m.buttons.focusButton = at
    m.buttons.setFocus(true)
    scrollTo(at)
end sub

' A button pressed: what was typed is in text or pin as its screen reads
' them.
sub onButton(event as object)
    if not m.shown then return
    if m.top.kind = "pin"
        onPinTyped()
    else if m.entry <> invalid
        onTyped()
    end if
    m.top.buttonSelected = event.getData()
end sub

sub onButtonFocused(event as object)
    at = event.getData()
    m.top.buttonFocused = at
    scrollTo(at)
end sub

' A column that scrolls keeps the focused button in sight.
sub scrollTo(at as integer)
    if m.rows <= 0 then return
    if at < m.first then m.first = at
    if at > m.first + m.rows - 1 then m.first = at - m.rows + 1
    size = dialogSizes()
    m.buttons.translation = [0, -m.first * (size.button + size.columnGap)]
end sub

' The focus taken elsewhere while it shows (a page placing its own as an
' answer came): the scene notes where, and it takes the focus back where it
' was in the card.
sub onFocusChanged()
    if not m.shown then return
    if m.top.isInFocusChain()
        m.inside = m.buttons
        if m.entry <> invalid and m.entry.isInFocusChain() then m.inside = m.entry
        return
    end if
    m.top.focusLost = true
    if m.inside <> invalid then m.inside.setFocus(true)
end sub

sub onClose()
    if not m.top.close or not m.shown then return
    m.shown = false
    m.top.visible = false
    m.top.wasClosed = true
end sub

' Left and Right go along a row of buttons, Up and Down along a column, and
' between the keyboard and the buttons; OK presses; Back closes it. Nothing
' behind it hears a key while it shows.
function onKeyEvent(key as string, press as boolean) as boolean
    if not m.shown then return false
    if not press then return true
    if key = "back"
        m.top.close = true
    else if m.entry <> invalid
        if key = "down" and m.entry.isInFocusChain()
            focusButtons()
        else if key = "up" and m.buttons.isInFocusChain()
            m.entry.setFocus(true)
        end if
    end if
    return true
end function

' Words on one line, as wide as they are.
function textWidth(words as string, font as object) as float
    if m.measure = invalid then m.measure = CreateObject("roSGNode", "Label")
    m.measure.font = font
    m.measure.text = words
    return m.measure.boundingRect().width
end function

function maxOf(a as float, b as float) as float
    if a > b then return a
    return b
end function

function minOf(a as float, b as float) as float
    if a < b then return a
    return b
end function
