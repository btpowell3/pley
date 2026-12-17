sub init()
    m.label = m.top.findNode("label")
    m.fill = m.top.findNode("fill")
    m.edge = m.top.findNode("edge")
    m.chevrons = m.top.findNode("chevrons")
    ' A button's corners in the theme's shapes (Sunshine's rounder).
    shapes = uiShapes()
    m.fill.uri = shapes.r8
    m.edge.uri = shapes.edge8
end sub

' The words in Android TV's label type, then 16 px and the chevrons, with
' 36 px either side; grown to the left so its right edge stays where the
' player put it, at x 280.
sub onText()
    m.label.font = uiFontFor(m.top.text, "medium", 28)
    m.label.width = 0
    m.label.text = m.top.text
    words = Int(m.label.boundingRect().width) + 2
    width = 36 + words + 16 + 36 + 36
    x = 280 - width
    m.fill.translation = [x, 0]
    m.fill.width = width
    m.edge.translation = [x, 0]
    m.edge.width = width
    m.label.translation = [x + 36, 0]
    m.label.width = words
    m.chevrons.translation = [x + 36 + words + 16, 18]
end sub

' Keys this button doesn't take go up to its parent, the Video node, and on
' to the player: Back leaves the player as it always does.
function onKeyEvent(key as string, press as boolean) as boolean
    if not m.top.visible then return false
    if key = "OK"
        if press then m.top.pressed = true
        return true
    end if
    if key = "play" or key = "fastforward" or key = "rewind" or key = "replay"
        if press then m.top.playKey = key
        return true
    end if
    return false
end function
