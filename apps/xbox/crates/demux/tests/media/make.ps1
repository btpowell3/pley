# Remakes the clips pley-demux's tests read, with ffmpeg's test pictures and tones, and beside
# each what ffprobe says of its packets (stream, time, size, flags). Needs ffmpeg 8 or newer with
# x264, x265, libvpx, SVT-AV1, LAME, Opus and Vorbis on the PATH:
#   powershell -File apps/xbox/crates/demux/tests/media/make.ps1 [-Only mkv-h264]
param([string]$Only = '')

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$picture = 'testsrc2=size=128x72:rate=24000/1001:duration=3'
$tone = 'sine=frequency=440:sample_rate=48000:duration=3'
$surround = 'sine=frequency=440:sample_rate=48000:duration=3,pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0'
$quiet = @('-hide_banner', '-loglevel', 'error', '-y', '-fflags', '+bitexact')
$exact = @('-map_metadata', '-1', '-flags:v', '+bitexact', '-flags:a', '+bitexact')
$x264 = @('-c:v', 'libx264', '-preset', 'medium', '-crf', '40', '-g', '12', '-bf', '2', '-pix_fmt', 'yuv420p')
$hdr10 = 'repeat-headers=0:hdr10=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:' +
    'master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400:' +
    'keyint=12:min-keyint=12:open-gop=0:log-level=none:info=0'
$x265 = @('-c:v', 'libx265', '-crf', '40', '-pix_fmt', 'yuv420p10le', '-x265-params', $hdr10,
    '-color_primaries', 'bt2020', '-color_trc', 'smpte2084', '-colorspace', 'bt2020nc')

function Make([string]$file, [string[]]$arguments) {
    $name = [IO.Path]::GetFileNameWithoutExtension($file)
    if ($Only -and $name -notlike $Only) { return }
    $folder = Split-Path $file
    if ($folder) { New-Item -ItemType Directory -Force $folder | Out-Null }
    & ffmpeg @quiet @arguments $file
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed on $file" }
    $packets = & ffprobe -v error -show_entries packet=stream_index,pts_time,size,flags -of csv=p=0 $file
    [IO.File]::WriteAllText("$PSScriptRoot\$file.txt", (($packets | ForEach-Object { $_.TrimEnd(',') }) -join "`n") + "`n")
}

$av = @('-f', 'lavfi', '-i', $picture, '-f', 'lavfi', '-i', $tone)
$aac = @('-c:a', 'aac', '-b:a', '32k', '-ac', '1')

# Matroska: B-frames, a language, a title and a subtitle that comes once.
[IO.File]::WriteAllText("$PSScriptRoot\once.srt", "1`n00:00:01,000 --> 00:00:02,000`nOnce`n")
Make 'mkv-h264.mkv' ($av + @('-i', 'once.srt', '-map', '0', '-map', '1', '-map', '2') + $x264 + $aac + $exact +
    @('-c:s', 'srt', '-metadata:s:a:0', 'language=fre', '-metadata:s:a:0', 'title=Commentary'))
Remove-Item once.srt
Make 'mkv-front.mkv' ($av + $x264 + $aac + $exact + @('-cues_to_front', '1'))
# As a recorder writes it: no sizes, no index, no length.
Make 'mkv-live.mkv' ($av + $x264 + $aac + $exact + @('-live', '1', '-cluster_time_limit', '700', '-f', 'matroska'))
Make 'mkv-hdr10.mkv' (@('-f', 'lavfi', '-i', $picture, '-f', 'lavfi', '-i', $surround) + $x265 + $exact +
    @('-c:a', 'eac3', '-b:a', '96k'))
$videos = @('-f', 'lavfi', '-i', 'testsrc2=size=128x72:rate=25:duration=0.6')
Make 'mkv-videos.mkv' ($videos + @('-map', '0', '-map', '0', '-map', '0', '-map', '0', '-map', '0', '-map', '0') + $exact +
    @('-pix_fmt', 'yuv420p', '-g', '8', '-b:v', '20k',
        '-c:v:0', 'libvpx', '-c:v:1', 'libvpx-vp9', '-c:v:2', 'libsvtav1', '-c:v:3', 'mpeg2video', '-c:v:4', 'mpeg4',
        '-c:v:5', 'libx264', '-x264-params:v:5', 'tff=1:log-level=none'))
$sounds = @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000:duration=0.4,aformat=channel_layouts=stereo')
$every = @('-map', '0') * 14
Make 'mkv-sounds.mka' ($sounds + $every + $exact + @('-strict', '-2', '-b:a', '96k',
        '-c:a:0', 'aac', '-c:a:1', 'ac3', '-c:a:2', 'eac3', '-c:a:3', 'truehd', '-c:a:4', 'dca', '-b:a:4', '320k',
        '-c:a:5', 'flac', '-c:a:6', 'alac', '-c:a:7', 'libmp3lame', '-c:a:8', 'mp2', '-c:a:9', 'libopus', '-b:a:9', '32k',
        '-c:a:10', 'libvorbis', '-c:a:11', 'pcm_s16le', '-ar:a:11', '8000', '-c:a:12', 'pcm_s24le', '-ar:a:12', '8000',
        '-c:a:13', 'pcm_f32le', '-ar:a:13', '8000'))

# MP4: the index in front, then at the end.
Make 'mp4-h264.mp4' ($av + $x264 + $aac + $exact + @('-movflags', '+faststart', '-metadata:s:a:0', 'language=fre'))
Make 'mp4-hdr10.mp4' (@('-f', 'lavfi', '-i', $picture, '-f', 'lavfi', '-i', $surround) + $x265 + $exact +
    @('-c:a', 'ac3', '-b:a', '192k', '-tag:v', 'hvc1'))
Make 'mp4-videos.mp4' ($videos + @('-map', '0', '-map', '0', '-map', '0', '-map', '0', '-map', '0') + $exact +
    @('-pix_fmt', 'yuv420p', '-g', '8', '-b:v', '20k', '-c:v:0', 'libvpx-vp9', '-c:v:1', 'libsvtav1',
        '-c:v:2', 'mpeg2video', '-c:v:3', 'mpeg4', '-c:v:4', 'libx265', '-tag:v:4', 'hev1',
        '-x265-params:v:4', 'log-level=none:info=0:keyint=8'))
Make 'mp4-sounds.mp4' ($sounds + @('-map', '0') * 11 + $exact + @('-strict', '-2', '-b:a', '96k',
        '-c:a:0', 'aac', '-c:a:1', 'ac3', '-c:a:2', 'eac3', '-c:a:3', 'truehd', '-c:a:4', 'dca', '-b:a:4', '320k',
        '-c:a:5', 'flac', '-c:a:6', 'alac', '-c:a:7', 'libmp3lame', '-c:a:8', 'mp2', '-c:a:9', 'libopus', '-b:a:9', '32k',
        '-c:a:10', 'pcm_s16le', '-ar:a:10', '8000'))
Make 'mov-sounds.mov' ($sounds + @('-map', '0') * 6 + $exact + @('-c:a:0', 'pcm_s16le', '-c:a:1', 'pcm_s16be',
        '-c:a:2', 'pcm_s24be', '-c:a:3', 'pcm_f32le', '-c:a:4', 'aac', '-b:a:4', '64k', '-c:a:5', 'alac',
        '-ar', '8000'))
# In fragments: with an index at the front, one at the end, and none.
Make 'fmp4-sidx.mp4' ($av + $x264 + $aac + $exact + @('-movflags', '+frag_keyframe+empty_moov+default_base_moof+global_sidx'))
Make 'fmp4-mfra.mp4' ($av + $x264 + $aac + $exact + @('-movflags', '+frag_keyframe+empty_moov'))
Make 'fmp4-bare.mp4' ($av + $x264 + $aac + $exact +
    @('-movflags', '+frag_keyframe+empty_moov+default_base_moof+skip_trailer+delay_moov'))

# MPEG-TS, and a Blu-ray's.
$ts = @('-mpegts_flags', '+resend_headers')
Make 'ts-h264.ts' ($av + $x264 + $aac + $exact + $ts + @('-metadata:s:a:0', 'language=fre'))
Make 'ts-hevc.ts' (@('-f', 'lavfi', '-i', $picture, '-f', 'lavfi', '-i', $surround) + $x265 + $exact + $ts +
    @('-c:a', 'eac3', '-b:a', '96k'))
Make 'ts-mpeg2.ts' ($av + $exact + $ts +
    @('-c:v', 'mpeg2video', '-qscale:v', '31', '-g', '12', '-bf', '2', '-c:a', 'mp2', '-b:a', '32k', '-ac', '1'))
Make 'ts-sounds.ts' ($sounds + @('-map', '0') * 6 + $exact + $ts + @('-strict', '-2', '-b:a', '64k', '-c:a:0', 'aac',
        '-c:a:1', 'ac3', '-c:a:2', 'dca', '-b:a:2', '320k', '-c:a:3', 'libmp3lame', '-c:a:4', 'mp2', '-c:a:5', 'eac3'))
Make 'ts-latm.ts' ($sounds + $exact + @('-c:a', 'aac', '-b:a', '64k', '-mpegts_flags', '+latm'))
Make 'bluray.m2ts' ($sounds + @('-map', '0') * 4 + $exact + @('-strict', '-2', '-c:a:0', 'truehd', '-c:a:1', 'pcm_bluray',
        '-c:a:2', 'dca', '-b:a:2', '320k', '-c:a:3', 'ac3', '-b:a:3', '96k', '-mpegts_m2ts_mode', '1', '-t', '0.15'))

# Makes a file whose container has no time for each picture, or for none: those in the list beside
# it are taken from a Matroska file of the same pictures.
function MakeUntimed([string]$file, [string[]]$video, [string[]]$sound) {
    $name = [IO.Path]::GetFileNameWithoutExtension($file)
    if ($Only -and $name -notlike $Only) { return }
    & ffmpeg @quiet -f lavfi -i $picture @video @exact pictures.mkv
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed on the pictures of $file" }
    & ffmpeg @quiet @av @video @sound @exact $file
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed on $file" }
    $times = @(& ffprobe -v error -show_entries packet=pts_time -of csv=p=0 pictures.mkv | ForEach-Object {
            [double]$_.Trim(',') })
    Remove-Item pictures.mkv
    $entries = 'packet=stream_index,pts_time,size,flags'
    $packets = @(& ffprobe -v error -show_entries $entries -of csv=p=0 $file)
    # A program stream's first picture has a time, an AVI's is at 0.
    $first = if ($file -like '*.avi') { 0 } else { [double](($packets -like '0,*')[0] -split ',')[1] }
    $n = 0
    $packets = $packets | ForEach-Object {
        if ($_ -like '0,*') {
            $time = ($first + $times[$n] - $times[0]).ToString('F6', [cultureinfo]::InvariantCulture)
            $_ -replace '^0,[^,]*', "0,$time"
            $n++
        } else { $_ }
    }
    [IO.File]::WriteAllText("$PSScriptRoot\$file.txt", (($packets | ForEach-Object { $_.TrimEnd(',') }) -join "`n") + "`n")
}

# On one thread: FFmpeg cuts a picture into a slice for each, and Windows' decoder garbles a B-frame
# of several.
$mpeg4 = @('-c:v', 'mpeg4', '-threads:v', '1', '-qscale:v', '31', '-g', '12', '-bf', '2')
MakeUntimed 'avi-mpeg4.avi' $mpeg4 @('-vtag', 'xvid', '-c:a', 'libmp3lame', '-b:a', '32k', '-ac', '1')
MakeUntimed 'avi-h264.avi' $x264 @('-c:a', 'ac3', '-b:a', '64k', '-ac', '1')
MakeUntimed 'avi-mpeg2.avi' @('-c:v', 'mpeg2video', '-qscale:v', '31', '-g', '12', '-bf', '2') @('-c:a', 'mp2', '-b:a',
    '32k', '-ac', '1')
Make 'avi-sounds.avi' ($sounds + @('-map', '0') * 8 + $exact + @('-strict', '-2', '-b:a', '64k', '-c:a:0', 'libmp3lame',
        '-c:a:1', 'ac3', '-c:a:2', 'aac', '-c:a:3', 'mp2', '-c:a:4', 'dca', '-b:a:4', '320k', '-c:a:5', 'pcm_s16le',
        '-ar:a:5', '8000', '-c:a:6', 'pcm_s24le', '-ar:a:6', '8000', '-c:a:7', 'pcm_f32le', '-ar:a:7', '8000'))

# MPEG's program stream: MPEG-1's, MPEG-2's with the sounds of a DVD, and H.264.
MakeUntimed 'ps-mpeg1.mpg' @('-c:v', 'mpeg1video', '-qscale:v', '31', '-g', '12', '-bf', '2') @('-f', 'mpeg', '-c:a',
    'mp2', '-b:a', '32k', '-ac', '1')
MakeUntimed 'ps-mpeg2.mpg' @('-c:v', 'mpeg2video', '-qscale:v', '31', '-g', '12', '-bf', '2') @('-f', 'vob', '-c:a',
    'ac3', '-b:a', '64k', '-ac', '1')
MakeUntimed 'ps-h264.mpg' $x264 @('-f', 'vob', '-c:a', 'mp2', '-b:a', '32k', '-ac', '1')
Make 'ps-sounds.mpg' ($sounds + @('-map', '0') * 5 + $exact + @('-f', 'vob', '-strict', '-2', '-b:a', '96k',
        '-c:a:0', 'mp2', '-c:a:1', 'ac3', '-c:a:2', 'dca', '-b:a:2', '320k', '-c:a:3', 'pcm_dvd',
        '-c:a:4', 'libmp3lame'))

# HLS as the server cuts it, in segments of two keyframes: MPEG-TS, and fragments of MP4.
$hls = @('-f', 'hls', '-hls_time', '1', '-hls_playlist_type', 'vod', '-hls_flags', '+independent_segments')
Make 'hls-ts/index.m3u8' ($av + $x264 + $aac + $exact + $hls + @('-hls_segment_filename', 'hls-ts/%d.ts'))
Make 'hls-fmp4/index.m3u8' (@('-f', 'lavfi', '-i', $picture, '-f', 'lavfi', '-i', $surround) + $x265 + $exact + $hls +
    @('-c:a', 'eac3', '-b:a', '96k', '-tag:v', 'hvc1', '-hls_segment_type', 'fmp4', '-hls_segment_filename',
        'hls-fmp4/%d.m4s'))

# Songs: an MP3 of even and one of uneven bitrate with LAME's notes, and one without any.
$song = @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=44100:duration=3.1') + $exact
Make 'song.flac' ($song + @('-c:a', 'flac', '-ar', '16000'))
Make 'song.mp3' ($song + @('-c:a', 'libmp3lame', '-b:a', '32k', '-metadata', 'title=Song'))
Make 'song-uneven.mp3' ($song + @('-c:a', 'libmp3lame', '-q:a', '9'))
Make 'song-bare.mp3' ($song + @('-c:a', 'libmp3lame', '-b:a', '32k', '-write_xing', '0'))
Make 'song.aac' ($song + @('-c:a', 'aac', '-b:a', '32k'))
Make 'song.opus' ($song + @('-c:a', 'libopus', '-b:a', '16k', '-page_duration', '200000'))
Make 'song.ogg' ($song + @('-c:a', 'libvorbis', '-q:a', '0', '-page_duration', '200000'))
Make 'song.oga' ($song + @('-c:a', 'flac', '-ar', '8000', '-page_duration', '200000'))
Make 'song.wav' ($song + @('-c:a', 'pcm_s16le', '-ar', '8000', '-t', '0.5'))
