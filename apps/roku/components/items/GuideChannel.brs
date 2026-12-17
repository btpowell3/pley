sub init()
    m.c = uiColors()
    m.back = m.top.findNode("back")
    m.plate = m.top.findNode("plate")
    m.initials = m.top.findNode("initials")
    m.logo = m.top.findNode("logo")
    m.number = m.top.findNode("number")
    m.star = m.top.findNode("star")
    m.name = m.top.findNode("name")
    m.back.blendColor = m.c.surface3
    ' The logo's plate has a tile's corners, the theme's.
    m.plate.uri = uiShapes().r8
    m.plate.blendColor = m.c.surface3
    m.initials.color = m.c.muted
    m.number.color = m.c.subtle
    m.star.color = m.c.accent
    m.initials.font = uiFont("medium", 28)
    m.number.font = uiFont("medium", 26)
    m.star.font = uiFont("bold", 22)
    m.item = invalid
    m.focused = false
    ' Logos are often see-through: the plate's words only where none shows.
    m.logo.observeField("loadStatus", "onLogo")
end sub

sub onItemContent()
    m.top.content = m.top.itemContent
end sub

sub onContent()
    if m.item <> invalid then m.item.unobserveFieldScoped("rowFocused")
    item = m.top.content
    m.item = item
    if item = invalid then return
    number = ""
    if item.hasField("number") then number = item.number
    name = item.title
    if item.hasField("name") then name = item.name
    m.number.text = number
    m.star.visible = item.hasField("favorite") and item.favorite = true
    m.name.font = uiFontFor(name, "medium", 28)
    m.name.text = name
    if number <> "" then m.initials.text = number else m.initials.text = Left(name, 3)
    m.logo.setHttpAgent(m.top.getScene().getHttpAgent())
    m.logo.uri = item.hdSmallIconUrl
    onLogo()
    m.focused = item.hasField("rowFocused") and item.rowFocused = true
    if item.hasField("rowFocused") then item.observeFieldScoped("rowFocused", "onRowFocused")
    onLayout()
    onLook()
end sub

sub onLogo()
    m.initials.visible = m.logo.uri = "" or m.logo.loadStatus = "failed"
end sub

sub onRowFocused()
    m.focused = m.item <> invalid and m.item.rowFocused = true
    onLook()
end sub

sub onLook()
    m.back.visible = m.focused
    if m.focused then m.name.color = m.c.fg else m.name.color = m.c.muted
end sub

' Android TV's ChannelCell doubled: 20 px in, the 112 × 68 plate (the logo
' 16 px inside it), 20 px, then the number over the name, 16 px from the
' right; the focused fill 8 px short of the row's top and bottom.
sub onLayout()
    w = m.top.width
    h = m.top.height
    if w <= 0 or h <= 0 then return
    m.back.translation = [0, 4]
    m.back.width = w
    m.back.height = h - 8
    plateY = Int((h - 68) / 2)
    m.plate.translation = [20, plateY]
    m.initials.translation = [28, plateY]
    m.logo.translation = [36, plateY + 16]
    textX = 152
    textWidth = w - textX - 16
    m.number.translation = [textX, Int(h / 2) - 32]
    m.number.width = 0
    numberWidth = 0
    if m.number.text <> "" then numberWidth = Int(m.number.boundingRect().width)
    m.number.width = numberWidth + 2
    m.star.translation = [textX + numberWidth + 4, Int(h / 2) - 32]
    ' The name alone in the middle where there's no number or star.
    if m.number.text = "" and not m.star.visible
        m.name.translation = [textX, Int((h - 36) / 2)]
    else
        m.name.translation = [textX, Int(h / 2) - 2]
    end if
    m.name.width = textWidth
end sub
