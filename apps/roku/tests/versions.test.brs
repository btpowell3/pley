' The version a title's page shows and Play plays: every case of the rule
' the TV apps share (packages/tv/test/fixtures/tracks.json's versions,
' which the runner gives as pkg:/fixtures/tracks.json), through
' Versions.brs's versionChoose; then a Roku's own report (capsBuild).

function versionsTestFixture() as object
    data = ParseJson(ReadAsciiFile("pkg:/fixtures/tracks.json"))
    if data = invalid
        tkFail("the fixture packages/tv/test/fixtures/tracks.json didn't load")
        return invalid
    end if
    if httpArray(data.versions).Count() = 0 then tkFail("the fixture has no versions cases")
    return data
end function

sub test_versions_shown_as_the_fixture_has_them()
    fixture = versionsTestFixture()
    if fixture = invalid then return
    for each c in fixture.versions
        files = []
        for each name in c.in.files
            files.Push(fixture.version_files[name])
        end for
        item = { files: files, default_file_id: c.in.default_file_id, picked_file_id: c.in.picked_file_id }
        caps = invalid
        if httpString(c.in.caps) <> "" then caps = fixture.version_caps[c.in.caps]
        file = versionChoose(item, c.in.picked, caps)
        shown = invalid
        if file <> invalid then shown = file.id
        tkEqual(shown, c.out.shown, FormatJson(c.in))
    end for
end sub

function versionsTestFile(id as integer, codec as string, width as integer, height as integer, extra as object) as object
    video = { index: 0, kind: "video", codec: codec, default: true, width: width, height: height, frame_rate: 23.976 }
    video.Append(extra)
    return { id: id, container: "mkv", width: width, height: height, video_codec: codec, bitrate: 10000000, streams: [video] }
end function

sub test_versions_on_a_roku_as_it_reports_itself()
    dolbyVision = versionsTestFile(1, "hevc", 3840, 2160, { bit_depth: 10, profile: "Main 10", dynamic_range: "dolby_vision", dv_profile: 8, dv_bl_compat: 1 })
    hdr10 = versionsTestFile(2, "hevc", 3840, 2160, { bit_depth: 10, profile: "Main 10", dynamic_range: "hdr10" })
    hd = versionsTestFile(3, "h264", 1920, 1080, { bit_depth: 8, profile: "High", level: 41 })
    item = { files: [hd, hdr10, dolbyVision] }
    tkEqual(versionChoose(item, invalid, capsBuild(fakeUltra())).id, 1, "a 4K Dolby Vision TV: the richest range")
    tkEqual(versionChoose(item, invalid, capsBuild(fakeExpress())).id, 3, "a 1080p H.264 Roku: the copy it plays")
    tkEqual(versionChoose(item, 2, capsBuild(fakeExpress())).id, 2, "the one chosen on the page, as it is")
    tkEqual(versionChoose(item, invalid, invalid).id, 3, "without caps, the first")
    item.default_file_id = 2
    tkEqual(versionChoose(item, invalid, capsBuild(fakeUltra())).id, 2, "the default, which plays as it is")
    tkEqual(versionChoose(item, invalid, invalid).id, 2, "without caps, the default")
    tkEqual(versionDecide(dolbyVision, capsBuild(fakeExpress())), "server_tone_maps", "no HDR on the screen")
    tkInvalid(versionChoose({ files: [] }, invalid, capsBuild(fakeUltra())))
end sub
