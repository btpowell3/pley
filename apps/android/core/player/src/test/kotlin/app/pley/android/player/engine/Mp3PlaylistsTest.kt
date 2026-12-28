package app.pley.android.player.engine

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.hls.playlist.DefaultHlsPlaylistParserFactory
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParserFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** The names a master playlist gives its codecs, as Media3 gets them. That MP3 then plays is Media3EngineTest's. */
@RunWith(RobolectricTestRunner::class)
@OptIn(markerClass = [UnstableApi::class])
class Mp3PlaylistsTest {
    private val uri = Uri.parse("http://nas:7539/api/playback/s1/master.m3u8")

    private fun parse(text: String, parsers: HlsPlaylistParserFactory = Mp3Playlists()) =
        parsers.createPlaylistParser().parse(uri, text.byteInputStream()) as HlsMultivariantPlaylist

    /** A variant for each of [codecs], each at an address of its own: Media3 makes one of those that share theirs. */
    private fun master(vararg codecs: String?): String {
        val variants = codecs.mapIndexed { i, names ->
            val attribute = if (names == null) "" else ",CODECS=\"$names\""
            "#EXT-X-STREAM-INF:BANDWIDTH=2000000,AVERAGE-BANDWIDTH=1500000$attribute,RESOLUTION=640x480,FRAME-RATE=25.000\n$i.m3u8\n"
        }
        return "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n" + variants.joinToString("")
    }

    @Test
    fun mp3IsNamedAsMedia3KnowsIt() {
        val playlist = parse(master("avc1.64001E,mp4a.40.34", "mp4a.40.34", "avc1.64001E,MP4A.40.34"))
        assertEquals(listOf("avc1.64001E,mp4a.6B", "mp4a.6B", "avc1.64001E,mp4a.6B"), playlist.variants.map { it.format.codecs })
        for (variant in playlist.variants) assertEquals(MimeTypes.AUDIO_MPEG, MimeTypes.getAudioMediaMimeType(variant.format.codecs))
    }

    @Test
    fun everyOtherCodecKeepsItsName() {
        // What the server writes (apps/transcoder/src/hls.rs), and MP3's other names.
        val names = listOf(
            "avc1.64001E,mp4a.40.2", "mp4a.40.5", "mp4a.40.29", "hvc1.2.4.L153.B0,ec-3", "ac-3", "avc1.640028,Opus", "fLaC",
            "dvh1.08.06,ec-3", "vp09.02.51.10,Opus", "av01.0.08M.10", "mp4a.6B", "mp4a.69", "mp4a.40.3", "avc1.640028",
        )
        val text = master(*names.toTypedArray())
        assertEquals(names, parse(text).variants.map { it.format.codecs })
        assertEquals(parse(text, DefaultHlsPlaylistParserFactory()).variants.map { it.format }, parse(text).variants.map { it.format })
        assertNull(parse(master(null)).variants.single().format.codecs)
    }
}
