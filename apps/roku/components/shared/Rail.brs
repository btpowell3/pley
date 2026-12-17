' The shell's rail (Rail.xml): its entries, the current one marked, open
' while it has the focus; Settings at the foot, a row of its own.

sub init()
    m.list = m.top.findNode("list")
    m.panel = m.top.findNode("panel")
    m.settings = m.top.findNode("settings")
    ' Measures the names for the open rail's width.
    m.probe = CreateObject("roSGNode", "Label")
    m.width = 520
    m.opening = m.top.findNode("opening")
    m.closing = m.top.findNode("closing")
    ' The list's entries and their keys; Settings apart (invalid while the
    ' entries have none).
    m.keys = []
    m.entries = []
    m.settingsEntry = invalid
    m.open = false
    ' Not in a list: closed until the rail opens.
    m.settings.listHasFocus = false
    ' Whether the list's rows are told the rail is open: only while
    ' Settings's row has the focus, the list's own focus telling them
    ' otherwise (showListOpen).
    m.listOpen = false
    m.list.observeField("itemSelected", "onSelected")
    m.top.observeField("focusedChild", "onFocus")
    ' Its shadow in the theme's shade (the scene makes it in the theme).
    m.top.findNode("shadow").blendColor = uiColors().shade
end sub

sub onSidebar()
    sidebar = m.top.findNode("sidebar")
    sidebar.uri = m.top.sidebar
    sidebar.visible = m.top.sidebar <> ""
end sub

' Dimmed as the page under a side panel is, by the screens' own dim (the
' theme's shade at half): the rail is over the pages, out of the dim's
' reach.
sub onDimmed()
    veil = m.top.findNode("dim")
    if m.top.dimmed
        shade = themeShade(uiColors(), 0.5)
        veil.blendColor = Left(shade, 8) + "FF"
        veil.opacity = Val(Right(shade, 2), 16) / 255
    end if
    veil.visible = m.top.dimmed
end sub

' An entry's key: its action, a library's with its id.
function railKey(entry as object) as string
    if entry.action = "library" and entry.library <> invalid then return "library:" + urlValue(entry.library.id)
    return entry.action
end function

' The entries as nodes, the current one marked, Settings in its own row;
' while it is open, the focus stays on its entry as others come or go
' above it (Discover once the requests' summary comes, Live TV, libraries).
sub onEntries()
    focusedKey = ""
    focused = m.list.itemFocused
    if focused >= 0 and focused < m.keys.Count() then focusedKey = m.keys[focused]
    entries = httpArray(m.top.entries)
    m.entries = []
    m.settingsEntry = invalid
    m.keys = []
    items = []
    for each entry in entries
        key = railKey(entry)
        item = {}
        item.Append(entry)
        item.Delete("library")
        item.current = key = m.top.current
        item.open = m.listOpen
        if key = "settings"
            m.settingsEntry = item
            showSettings()
        else
            m.entries.Push(entry)
            m.keys.Push(key)
            items.Push(item)
        end if
    end for
    m.settings.visible = m.settingsEntry <> invalid
    fitEntries(entries.Count(), openWidth(entries))
    m.list.content = nodesContent(items)
    ' Closed, it shows the current entry as it would once closed.
    if not m.open
        showClosed()
        return
    end if
    if onSettings() then return
    if focusedKey = "" then focusedKey = m.top.current
    at = navMenuFocus(m.keys, focusedKey, focused)
    if at > 0 then m.list.jumpToItem = at
end sub

' Every entry in view: 80 tall 8 apart from y = 60 while they fit
' (eleven), then 72 and 64 tall 4 apart from y = 48 (thirteen, fourteen);
' past that the entries above Settings scroll. Settings is at the foot
' whatever comes above it (Discover, Live TV, the libraries), as Android
' TV's. count: the entries, Settings with them; width: the open rail's
' (openWidth).
sub fitEntries(count as integer, width as integer)
    top = 60
    height = 80
    gap = 8
    for each size in [[72, 4], [64, 4]]
        if count * (height + gap) - gap <= 1080 - 2 * top then exit for
        top = 48
        height = size[0]
        gap = size[1]
    end for
    if m.list.itemSize[0] <> width or m.list.itemSize[1] <> height
        m.list.itemSize = [width, height]
        m.list.itemSpacing = [0, gap]
    end if
    m.list.translation = [0, top]
    ' The rows above Settings's.
    m.list.numRows = Int((1080 - 2 * top + gap) / (height + gap)) - 1
    m.settings.setFields({ translation: [0, 1080 - top - height], width: width, height: height })
    if width = m.width then return
    m.width = width
    m.top.findNode("back").width = width
    m.top.findNode("sidebar").width = width
    m.top.findNode("shadow").translation = [width, 0]
end sub

' The open rail as wide as its longest name needs, as Android TV's: 520 at
' the least, 640 at the most, past which a name is cut. The names start
' 124 from its edge and end 56 short of it, inside the focused entry.
function openWidth(entries as object) as integer
    widest = 0
    for each entry in entries
        for each words in [[entry.title, "medium", 28], [entry.subtitle, "medium", 26]]
            text = words[0]
            if text <> invalid and text <> ""
                m.probe.font = uiFontFor(text, words[1], words[2])
                m.probe.text = text
                width = m.probe.boundingRect().width
                if width > widest then widest = width
            end if
        end for
    end for
    width = Int(widest) + 2 + 180
    if width < 520 then width = 520
    if width > 640 then width = 640
    return width
end function

sub onCurrent()
    content = m.list.content
    if content = invalid then return
    for i = 0 to m.keys.Count() - 1
        node = content.getChild(i)
        if node <> invalid then node.current = m.keys[i] = m.top.current
    end for
    showSettings()
    if not m.open then showClosed()
end sub

' Settings's row, current as the rail's entry says (a row reads its
' content as it comes: a new node each time).
sub showSettings()
    item = m.settingsEntry
    if item = invalid then return
    item.current = m.top.current = "settings"
    m.settings.itemContent = nodesContent([item]).getChild(0)
end sub

' The list's rows drawn open while Settings's row has the focus: theirs
' is the list's focus, which they lose then. Only on those moves, so
' opening and closing the rail updates no row.
sub showListOpen(open as boolean)
    if open = m.listOpen then return
    m.listOpen = open
    content = m.list.content
    if content = invalid then return
    for i = 0 to content.getChildCount() - 1
        content.getChild(i).open = open
    end for
end sub

' Closed, the rail shows from its top, or as far down as the current
' entry needs (one of a long list of libraries), whatever was looked at
' while it was open. One jump: of two in a row the Roku keeps the last,
' scrolled as little as it needs.
sub showClosed()
    at = 0
    for i = 0 to m.keys.Count() - 1
        if m.keys[i] = m.top.current then at = i
    end for
    if at < m.list.numRows then at = 0
    if m.list.itemFocused <> at then m.list.jumpToItem = at
end sub

sub onSelected(event as object)
    at = event.getData()
    if at >= 0 and at < m.entries.Count() then m.top.chosen = m.entries[at]
end sub

' Whether Settings's row has the focus.
function onSettings() as boolean
    return m.settings.hasFocus()
end function

' Settings's row takes the focus (true) or gives it to the list's last
' entry; its look follows. The list takes the focus before it jumps: a
' Roku gives a list its own last focused row back as it takes the focus,
' which, the rail having opened on Settings, was the profile's at the top.
sub focusSettings(take as boolean)
    if take
        m.settings.setFocus(true)
    else
        m.list.setFocus(true)
        last = m.keys.Count() - 1
        if last >= 0 and m.list.itemFocused <> last then m.list.jumpToItem = last
    end if
    m.settings.itemHasFocus = take
    showListOpen(take)
end sub

' Open while it has the focus: on the current entry as it comes.
sub onFocus()
    ' The scene focuses the rail itself: its current entry takes the
    ' focus, in the list or Settings's row.
    if m.top.hasFocus()
        if m.top.current = "settings" and m.settingsEntry <> invalid
            focusSettings(true)
        else
            m.list.setFocus(true)
        end if
    end if
    open = m.top.isInFocusChain()
    if open = m.open then return
    m.open = open
    m.settings.listHasFocus = open
    if open
        for i = 0 to m.keys.Count() - 1
            if m.keys[i] = m.top.current then m.list.jumpToItem = i
        end for
        m.closing.control = "stop"
        m.opening.control = "start"
    else
        m.settings.itemHasFocus = false
        showListOpen(false)
        m.opening.control = "stop"
        m.closing.control = "start"
        showClosed()
    end if
end sub

function onKeyEvent(key as string, press as boolean) as boolean
    if not press then return false
    ' Back on Home's rail leaves the app (the scene's Back on its first
    ' screen); elsewhere it goes back to the page, as Right does.
    if key = "back" and m.top.home then return false
    if key = "right" or key = "back"
        m.top.leave = true
        return true
    end if
    ' Down past the list's last entry is Settings; Up from it, that entry.
    if onSettings()
        if key = "OK" then m.top.chosen = m.settingsEntry
        if key = "up" and m.keys.Count() > 0 then focusSettings(false)
        return true
    end if
    if key = "down" and m.settingsEntry <> invalid
        focusSettings(true)
        return true
    end if
    ' Left at the screen's edge stays, as Up at the top does.
    return key = "left" or key = "up"
end function
