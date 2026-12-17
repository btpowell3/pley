sub init()
    quickInit()
end sub

' Up and Down: the row before or after, past the rows to pass over.
function quickMove(key as string) as boolean
    content = m.top.content
    if content = invalid then return false
    delta = 0
    if key = "down" then delta = 1
    if key = "up" then delta = -1
    if delta = 0 then return false
    count = content.getChildCount()
    target = m.top.itemFocused + delta
    while target >= 0 and target < count and quickPassedOver(target)
        target = target + delta
    end while
    if target < 0 or target >= count then return false
    m.top.jumpToItem = target
    return true
end function

function quickPassedOver(index as integer) as boolean
    rows = m.top.passOver
    if rows = invalid then return false
    for each row in rows
        if row = index then return true
    end for
    return false
end function
