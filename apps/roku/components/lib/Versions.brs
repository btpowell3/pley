' Which of a title's versions (its files) plays, as the other TVs choose
' it (packages/tv/src/caps/policy.ts's bestFile and player/plan.ts's
' chooseFile, held to packages/tv/test/fixtures/tracks.json's versions):
' the one asked for; else the one that plays best on this Roku, of the cut
' the profile prefers when it prefers one. Whether a file plays as it is
' follows the server's rules for the caps (docs/API.md, "Version 2"),
' from the report capsBuild makes (Caps.brs).

' Profiles both ffprobe and the TVs name the same way: missing from a
' decoder's list, they refuse a stream.
function versionKnownProfiles() as object
    return [
        "main", "main 10", "main still picture", "rext", "baseline", "constrained baseline", "high", "high 10",
        "high 4:2:2", "high 4:4:4 predictive", "profile 0", "profile 1", "profile 2", "profile 3", "professional"
    ]
end function

' The file to play: the one with requested's id; else the one that plays
' best here, of the preferred version's cut when there is one
' (versionBest); else, without caps, the preferred one, else the first.
function versionChoose(item as object, requested as dynamic, caps as dynamic) as dynamic
    wanted = httpNumber(requested, -1)
    if wanted >= 0
        asked = versionFind(item, wanted)
        if asked <> invalid then return asked
    end if
    preferred = versionPreferred(item)
    if httpObject(caps) <> invalid
        best = versionBest(item, caps, preferred)
        if best <> invalid then return best
    end if
    if preferred <> invalid then return preferred
    for each file in httpArray(item.files)
        if httpObject(file) <> invalid then return file
    end for
    return invalid
end function

' The version a profile prefers: the one it picked last, else the movie's
' default; invalid when neither is one of the item's files.
function versionPreferred(item as object) as dynamic
    id = httpNumber(item.picked_file_id, -1)
    if id < 0 then id = httpNumber(item.default_file_id, -1)
    if id < 0 then return invalid
    return versionFind(item, id)
end function

function versionFind(item as object, id as dynamic) as dynamic
    for each file in httpArray(item.files)
        if httpObject(file) <> invalid and httpNumber(file.id, -2) = id then return file
    end for
    return invalid
end function

' The version of item that plays best here: the one that plays as it is,
' then one no bigger than the screen, then the tallest, then (playing as
' they are) the richest dynamic range, then the highest bitrate.
'
' With a preferred version (the profile's pick, else the movie's
' default), the preference picks the cut and this Roku the copy: it plays
' when it plays as it is and fits the screen, else the best of the copies
' of its edition, so a 4K default on a 1080p screen plays the 1080p copy
' of the same cut, never another cut.
function versionBest(item as object, caps as object, preferred = invalid as dynamic) as dynamic
    screen = -1
    display = httpObject(caps.display)
    if display <> invalid
        screen = httpNumber(display.width, 0)
        height = httpNumber(display.height, 0)
        if height < screen then screen = height
    end if
    if preferred <> invalid and versionDecide(preferred, caps) = "direct" and versionFitsScreen(preferred, screen) then return preferred
    best = invalid
    bestKey = invalid
    for each file in httpArray(item.files)
        ' Files without an edition are a cut of their own.
        if httpObject(file) <> invalid and (preferred = invalid or versionSameEdition(file, preferred))
            decision = versionDecide(file, caps)
            fits = 1
            if versionFitsScreen(file, screen) then fits = 0
            range = 0
            if decision = "direct" then range = versionRangeRank(versionRange(versionVideo(file)))
            key = [versionRank(decision), fits, -versionHeight(file), -range, -httpNumber(file.bitrate, 0)]
            ' The first of equals, as a stable sort keeps them.
            if best = invalid or versionBefore(key, bestKey)
                best = file
                bestKey = key
            end if
        end if
    end for
    return best
end function

' Whether key a comes before key b, compared from their first number.
function versionBefore(a as object, b as object) as boolean
    for i = 0 to a.Count() - 1
        if a[i] < b[i] then return true
        if a[i] > b[i] then return false
    end for
    return false
end function

function versionSameEdition(a as object, b as object) as boolean
    named = GetInterface(a.edition, "ifString") <> invalid
    if named <> (GetInterface(b.edition, "ifString") <> invalid) then return false
    if not named then return true
    return a.edition = b.edition
end function

' The file's height: its video's, else the file's, else 0.
function versionHeight(file as object) as dynamic
    height = -1
    video = versionVideo(file)
    if video <> invalid then height = httpNumber(video.height, -1)
    if height < 0 then height = httpNumber(file.height, 0)
    return height
end function

' screen: the shorter side of the display, -1 when unknown.
function versionFitsScreen(file as object, screen as dynamic) as boolean
    return screen < 0 or versionHeight(file) <= screen
end function

function versionRank(decision as string) as integer
    if decision = "direct" then return 0
    if decision = "remux_base_layer" then return 1
    if decision = "server_tone_maps" then return 2
    return 3
end function

function versionRangeRank(range as string) as integer
    ranks = { dolby_vision: 4, hdr10plus: 3, hdr10: 2, hlg: 1 }
    if ranks.DoesExist(range) then return ranks[range]
    return 0
end function

' The main video stream of a file: its default one, else the first;
' invalid for none.
function versionVideo(file as object) as dynamic
    first = invalid
    for each stream in httpArray(file.streams)
        if httpObject(stream) <> invalid and httpString(stream.kind) = "video"
            if httpTrue(stream.default) then return stream
            if first = invalid then first = stream
        end if
    end for
    return first
end function

' The video's dynamic range, as the server reads it.
function versionRange(video as dynamic) as string
    if video = invalid then return "sdr"
    range = httpString(video.dynamic_range)
    if range <> "" then return range
    if httpNumber(video.dv_profile, -1) >= 0 then return "dolby_vision"
    return "sdr"
end function

' The stream's bit depth, else from its pixel format ("yuv420p10le") or
' profile ("Main 10").
function versionBitDepth(video as object) as integer
    depth = httpNumber(video.bit_depth, 0)
    if depth > 0 then return depth
    match = CreateObject("roRegex", "(1[02])(le|be)$", "").Match(httpString(video.pix_fmt))
    if match.Count() > 1 then return match[1].ToInt()
    if Instr(1, httpString(video.profile), "10") > 0 then return 10
    return 8
end function

function versionListed(list as object, value as string) as boolean
    for each entry in list
        if LCase(httpString(entry)) = value then return true
    end for
    return false
end function

' What the server will do with file for caps: "direct" (it plays as it
' is), "remux_base_layer" (Dolby Vision this Roku can't decode, on an
' HDR10 screen: the HDR10 base layer), "server_tone_maps" (the screen
' can't show its HDR) or "unsupported".
function versionDecide(file as object, caps as object) as string
    video = versionVideo(file)
    if video = invalid then return "direct"
    types = httpArray(caps.hdr_types)
    range = versionRange(video)
    codec = httpString(video.codec)
    if range = "dolby_vision" then return versionDolbyVision(video, caps)
    if range = "hdr10" or range = "hdr10plus" or range = "hlg"
        shown = versionListed(types, "hdr10")
        if range = "hlg" then shown = versionListed(types, "hlg")
        if range = "hdr10plus" then shown = versionListed(types, "hdr10plus") or versionListed(types, "hdr10")
        if not shown then return "server_tone_maps"
        return versionFits(video, codec, caps, true)
    end if
    return versionFits(video, codec, caps, false)
end function

function versionDolbyVision(video as object, caps as object) as string
    profile = httpNumber(video.dv_profile, -1)
    types = httpArray(caps.hdr_types)
    decoded = invalid
    for each entry in httpArray(caps.dolby_vision_profiles)
        if decoded = invalid and httpObject(entry) <> invalid and httpNumber(entry.profile, -1) = profile then decoded = entry
    end for
    if versionListed(types, "dolby_vision") and decoded <> invalid
        level = httpNumber(video.dv_level, -1)
        most = httpNumber(decoded.max_level, -1)
        if level >= 0 and most >= 0 and level > most then return "unsupported"
        return "direct"
    end if
    codec = httpString(video.codec)
    base = codec
    if profile = 9
        base = "h264"
    else if profile = 10
        base = "av1"
    else if codec = "dvhe" or codec = "dvh1"
        base = "hevc"
    end if
    if profile = 5 then return "server_tone_maps"
    if profile = 7
        if versionListed(types, "hdr10") then return "remux_base_layer"
        return "server_tone_maps"
    end if
    ' The base layer's kind (1 HDR10, 2 SDR, 4 HLG); unsaid, profile 8's
    ' is HDR10, and so is the Blu-ray's id (6) in profile 8 (a profile 7
    ' converted elsewhere).
    compat = httpNumber(video.dv_bl_compat, -1)
    if profile = 8 and (compat = 6 or compat < 0) then compat = 1
    if compat = 1
        if versionListed(types, "hdr10") then return versionFits(video, base, caps, true)
        return "server_tone_maps"
    end if
    if compat = 4
        if versionListed(types, "hlg") then return versionFits(video, base, caps, true)
        return "server_tone_maps"
    end if
    if compat = 2 then return versionFits(video, base, caps, false)
    return "server_tone_maps"
end function

function versionFits(video as object, codec as string, caps as object, hdr as boolean) as string
    entries = []
    for each entry in httpArray(caps.video)
        if httpObject(entry) <> invalid and LCase(httpString(entry.codec)) = LCase(codec) then entries.Push(entry)
    end for
    if entries.Count() = 0 then return "unsupported"
    depth = versionBitDepth(video)
    if hdr
        tenBit = false
        for each entry in entries
            if httpTrue(entry.hardware) and httpNumber(entry.max_bit_depth, 8) >= 10 then tenBit = true
        end for
        if not tenBit then return "unsupported"
    end if
    for each entry in entries
        if versionTakes(entry, video, depth) then return "direct"
    end for
    return "unsupported"
end function

' Whether the decoder entry takes the video as it is.
function versionTakes(entry as object, video as object, depth as integer) as boolean
    w = httpNumber(video.width, -1)
    h = httpNumber(video.height, -1)
    maxW = httpNumber(entry.max_width, -1)
    maxH = httpNumber(entry.max_height, -1)
    if w >= 0 and h >= 0 and maxW >= 0 and maxH >= 0
        asIs = w <= maxW and h <= maxH
        turned = h <= maxW and w <= maxH
        if not asIs and not turned then return false
    end if
    fps = httpNumber(video.frame_rate, -1)
    maxRate = httpNumber(entry.max_fps, -1)
    if fps >= 0 and maxRate >= 0 and fps > maxRate + 0.01 then return false
    maxDepth = httpNumber(entry.max_bit_depth, -1)
    if maxDepth >= 0 and depth > maxDepth then return false
    level = httpNumber(video.level, 0)
    maxLevel = httpNumber(entry.max_level, -1)
    if level > 0 and maxLevel >= 0 and level > maxLevel then return false
    profile = LCase(httpString(video.profile))
    listed = httpArray(entry.profiles)
    if profile <> "" and listed.Count() > 0 and not versionListed(listed, profile)
        if versionListed(versionKnownProfiles(), profile) then return false
    end if
    if listed.Count() > 0 and httpString(video.codec) = "hevc" and depth >= 10 and not versionListed(listed, "main 10") and not versionListed(listed, "rext") then return false
    return true
end function
