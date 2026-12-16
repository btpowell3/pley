' How the text subtitles the app draws look (docs/ROKU.md, "Audio and
' subtitles"), as on the other TVs: a size, a background (none, or a dark
' box), how high above the bottom they sit, and how bright their words
' are. Kept on this Roku, in the registry's playback section, where the
' player's Style view and Settings both read and write them. section is a
' roRegistrySection, or a stand-in with the same methods in tests.
'
' Or the Roku draws them, in the caption style set in its own Settings, for
' whoever would rather have that one (subUsesRoku).

' Whether text subtitles are the Roku's to draw, in its own caption style:
' as chosen, else when that style was changed on the Roku (rokuStyled,
' subRokuStyled's) and none of Pley's was chosen, since it may be there for
' someone who can't read the subtitles otherwise.
function subUsesRoku(section as object, rokuStyled as boolean) as boolean
    if section.Exists("subtitleStyle")
        chosen = LCase(httpString(section.Read("subtitleStyle")))
        if chosen = "roku" then return true
        if chosen = "pley" then return false
    end if
    for each kind in subKinds()
        if section.Exists(subKey(kind)) then return false
    end for
    return rokuStyled
end function

function subUseRoku(section as object, on as boolean) as boolean
    chosen = "pley"
    if on then chosen = "roku"
    if not section.Write("subtitleStyle", chosen) then return false
    return section.Flush()
end function

' What makes up the Roku's caption style, as GetCaptionsOption names it.
function subRokuOptions() as object
    return ["Text/Font", "Text/Effect", "Text/Size", "Text/Color", "Text/Opacity", "Background/Color", "Background/Opacity", "Window/Color", "Window/Opacity"]
end function

' Whether the Roku's caption style was changed: one of its options (values,
' as GetCaptionsOption has them) says something else than Default.
function subRokuStyled(values as object) as boolean
    for each value in values
        said = LCase(httpString(value))
        if said <> "" and said <> "default" then return true
    end for
    return false
end function

function subUsesRokuHere(section as object) as boolean
    info = CreateObject("roDeviceInfo")
    values = []
    for each option in subRokuOptions()
        values.Push(info.GetCaptionsOption(option))
    end for
    return subUsesRoku(section, subRokuStyled(values))
end function

function subSizes() as object
    return ["small", "normal", "large", "largest"]
end function

function subBackgrounds() as object
    return ["none", "box"]
end function

function subPositions() as object
    return ["bottom", "raised", "higher", "highest"]
end function

' The words' brightness, in percent of white: the outline and the box stay
' as they are.
function subBrightnesses() as object
    return [100, 85, 70, 55]
end function

' The settings in the Style view's order, each with its registry key.
function subKinds() as object
    return ["size", "background", "position", "brightness"]
end function

function subKey(kind as string) as string
    keys = { size: "subtitleSize", background: "subtitleBackground", position: "subtitlePosition", brightness: "subtitleBrightness" }
    key = keys[kind]
    if key = invalid then return ""
    return key
end function

function subChoices(kind as string) as object
    if kind = "size" then return subSizes()
    if kind = "background" then return subBackgrounds()
    if kind = "position" then return subPositions()
    if kind = "brightness" then return subBrightnesses()
    return []
end function

function subDefault(kind as string) as dynamic
    return subChoices(kind)[subDefaultAt(kind)]
end function

' Normal, none, the bottom and full white.
function subDefaultAt(kind as string) as integer
    if kind = "size" then return 1
    return 0
end function

' The style kept: { size, background, position, brightness }. A setting
' never chosen follows the Roku's own caption settings where they say one
' (roku: { size, background }, subRokuStyle's), else Pley's default, so a
' Roku whose captions were made large shows Pley's large too. A value this
' app doesn't know reads as the default; a brightness, as the nearest
' level.
function subStyle(section as object, roku = invalid as dynamic) as object
    style = {}
    for each kind in subKinds()
        value = invalid
        key = subKey(kind)
        if section.Exists(key) then value = subRead(kind, section.Read(key))
        if value = invalid and GetInterface(roku, "ifAssociativeArray") <> invalid and roku.DoesExist(kind) then value = subRead(kind, roku[kind])
        if value = invalid then value = subDefault(kind)
        style[kind] = value
    end for
    return style
end function

' A stored value as the setting kind has it, invalid for one it doesn't
' know ("" or another word); a brightness from 0 to 100, as the nearest of
' its levels.
function subRead(kind as string, stored as dynamic) as dynamic
    text = LCase(httpString(stored).Trim())
    if kind = "brightness"
        if text = "" then return invalid
        number = CreateObject("roRegex", "^[0-9]+(\.[0-9]+)?$", "")
        if not number.IsMatch(text) then return invalid
        return subNearestBrightness(Val(text))
    end if
    for each choice in subChoices(kind)
        if choice = text then return choice
    end for
    return invalid
end function

' The level nearest percent (the brighter of two as near); 100 above it.
function subNearestBrightness(percent as dynamic) as integer
    best = 100
    bestGap = 1000
    for each level in subBrightnesses()
        gap = Abs(percent - level)
        if gap < bestGap
            best = level
            bestGap = gap
        end if
    end for
    return best
end function

' Keeps value for the setting kind; false for a value it doesn't take or a
' registry that couldn't be written.
function subStyleSet(section as object, kind as string, value as dynamic) as boolean
    key = subKey(kind)
    if key = "" then return false
    if kind = "brightness"
        if GetInterface(value, "ifInt") = invalid and GetInterface(value, "ifFloat") = invalid then return false
        stored = subNearestBrightness(value).ToStr()
    else
        stored = subRead(kind, value)
        if stored = invalid then return false
    end if
    if not section.Write(key, stored) then return false
    return section.Flush()
end function

' The choice after (delta 1) or before (-1) current; at either end it stays
' there, unless wrap, as OK steps on from the last to the first.
function subStep(kind as string, current as dynamic, delta as integer, wrap = false as boolean) as dynamic
    choices = subChoices(kind)
    at = -1
    for i = 0 to choices.Count() - 1
        if choices[i] = current then at = i
    end for
    if at < 0 then at = subDefaultAt(kind)
    at = at + delta
    if wrap
        at = (at + choices.Count()) mod choices.Count()
    else if at < 0
        at = 0
    else if at >= choices.Count()
        at = choices.Count() - 1
    end if
    return choices[at]
end function

' Where a setting's value stands among its choices: whether there is one
' before and after it, for the stepper's arrows.
function subEnds(kind as string, value as dynamic) as object
    choices = subChoices(kind)
    return { first: choices[0] = value, last: choices[choices.Count() - 1] = value }
end function

' The style on this Roku: kept in section, else as its caption settings
' say, else Pley's.
function subStyleHere(section as object) as object
    info = CreateObject("roDeviceInfo")
    return subStyle(section, subRokuStyle(info.GetCaptionsOption("Text/Size"), info.GetCaptionsOption("Background/Opacity")))
end function

' What the Roku's own caption settings say of the size and background,
' as roDeviceInfo's GetCaptionsOption has them ("Large", "Off", "75%");
' Default says nothing.
function subRokuStyle(textSize as dynamic, backgroundOpacity as dynamic) as object
    style = {}
    sizes = { small: "small", medium: "normal", large: "large" }
    size = sizes[LCase(httpString(textSize))]
    if size <> invalid then style.size = size
    opacity = LCase(httpString(backgroundOpacity))
    if opacity = "off"
        style.background = "none"
    else if Right(opacity, 1) = "%"
        style.background = "box"
    end if
    return style
end function

' --- Words ---

' A setting's name in the Style view ("Size"), or Settings' ("Subtitle
' size") when long.
function subKindLabel(kind as string, long = false as boolean) as string
    if long then return t("settings.subtitleStyle." + kind)
    return t("player.style." + kind)
end function

' A value's words: "Normal", "Dark box", "Raised", "85 %".
function subValueLabel(kind as string, value as dynamic) as string
    if kind = "brightness" then return t("format.percent", { n: i18nNumber(value) })
    if kind = "size" then return t("player.style.sizes." + value)
    if kind = "background" then return t("player.style.backgrounds." + value)
    return t("player.style.positions." + value)
end function

' Settings' choices of a setting, its value checked.
function subSettingChoices(kind as string, style as object) as object
    choice = { title: subKindLabel(kind, true), labels: [], values: [], hints: [], current: 0 }
    for each value in subChoices(kind)
        if value = style[kind] then choice.current = choice.values.Count()
        choice.labels.Push(subValueLabel(kind, value))
        choice.values.Push(value)
    end for
    return choice
end function

' --- How they are drawn ---

' The words' color: white times the brightness ("0xD9D9D9FF" at 85 %).
function subTextColor(brightness as dynamic) as string
    level = Int(255 * subNearestBrightness(brightness) / 100 + 0.5)
    hex = StrI(level, 16)
    if Len(hex) < 2 then hex = "0" + hex
    hex = UCase(hex)
    return "0x" + hex + hex + hex + "FF"
end function

' The words' height, as a share of the screen's, as the Android TV app's.
function subSizeShare(size as string) as float
    shares = { small: 0.038, normal: 0.048, large: 0.06, largest: 0.076 }
    share = shares[size]
    if share = invalid then share = shares.normal
    return share
end function

' Raised above the usual place by this share of the screen's height (%),
' as the web's and the other TVs'.
function subLiftPercent(position as string) as integer
    lifts = { bottom: 0, raised: 5, higher: 10, highest: 16 }
    lift = lifts[position]
    if lift = invalid then lift = 0
    return lift
end function

' How the style draws on a screen screenHeight high (1080 for the player):
' { px, fill, box, lift, margin, top, lineHeight, gap, outline, diagonal,
' padding }. px is the font's size; the words stand margin + lift above the
' screen's bottom, or top below its top (a cue placed at the top); each
' line is lineHeight high, gap apart. The outline is eight copies in black
' outline px away (diagonal on the slants), as the other TVs' text shadow;
' the box, black at 66 %, pads the words padding px either side. lift and
' margin follow screenHeight (a preview is smaller); px and what goes with
' it are the player's own, as the subtitles show on the screen.
function subLook(style as object, screenHeight = 1080 as integer) as object
    px = Int(1080 * subSizeShare(style.size) + 0.5)
    scale = screenHeight / 1080
    outline = Int(px * 0.05 + 0.5)
    if outline < 2 then outline = 2
    diagonal = Int(px * 0.036 + 0.5)
    if diagonal < 1 then diagonal = 1
    return {
        px: px,
        fill: subTextColor(style.brightness),
        box: style.background = "box",
        lift: Int(screenHeight * subLiftPercent(style.position) / 100 + 0.5),
        margin: Int(80 * scale + 0.5),
        top: Int(54 * scale + 0.5),
        lineHeight: Int(px * 1.25 + 0.5),
        gap: 4,
        outline: outline,
        diagonal: diagonal,
        padding: Int(px * 0.28 + 0.5)
    }
end function

' --- The player's menu ---

' What the Subtitles panel shows above the tracks: Subtitle sync while
' there are text subtitles to move or pictures drawn here, then Style while
' the subtitles shown are text whose style can be chosen (styled: pictures
' keep their own look, Off has none, and text in a script the app's font
' lacks is always the Roku's to draw).
function subPanelExtras(textTracks as integer, pictureIndex as integer, styled as boolean) as object
    extras = []
    if textTracks > 0 or pictureIndex >= 0 then extras.Push("sync")
    if styled then extras.Push("style")
    return extras
end function

' The address of the text track at index among a session's subtitles; ""
' for none, or for pictures, which have no text to ask for.
function subTextUrl(subtitles as dynamic, index as integer) as string
    if index < 0 then return ""
    for each entry in httpArray(subtitles)
        track = httpObject(entry)
        if track <> invalid and httpNumber(track.index, -1) = index then return httpString(track.url)
    end for
    return ""
end function

' The Style view's rows: the Roku's own style, a switch ({ kind: "roku",
' title, switch, checked }), then Pley's settings while it is off: { kind,
' title, value, choices, stepper, first, last }, choices the words of every
' value, which the row makes room for.
function subStyleRows(style as object, usesRoku = false as boolean) as object
    rows = [{ kind: "roku", title: t("player.style.system"), switch: true, checked: usesRoku }]
    if usesRoku then return rows
    for each kind in subKinds()
        ends = subEnds(kind, style[kind])
        choices = []
        for each value in subChoices(kind)
            choices.Push(subValueLabel(kind, value))
        end for
        rows.Push({ kind: kind, title: subKindLabel(kind), value: subValueLabel(kind, style[kind]), choices: choices, stepper: true, first: ends.first, last: ends.last })
    end for
    return rows
end function
