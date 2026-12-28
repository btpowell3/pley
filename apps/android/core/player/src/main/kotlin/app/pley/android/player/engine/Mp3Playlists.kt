package app.pley.android.player.engine

import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.hls.playlist.DefaultHlsPlaylistParserFactory
import androidx.media3.exoplayer.hls.playlist.HlsMediaPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParserFactory
import androidx.media3.exoplayer.upstream.ParsingLoadable

/**
 * Media3's HLS playlist parsers, given MP3 by the name they know. The
 * server's master playlists say `mp4a.40.34` (MPEG-4 audio's object type 34),
 * the name AVPlayer asks for. Media3 takes every `mp4a.40` for AAC, and a
 * playlist's word over the stream's own: it would look for an AAC decoder
 * that there is none of, and play no sound. It reads MP3 from `mp4a.6B`.
 */
@OptIn(markerClass = [UnstableApi::class])
class Mp3Playlists : HlsPlaylistParserFactory {
    private val media3 = DefaultHlsPlaylistParserFactory()

    override fun createPlaylistParser(): ParsingLoadable.Parser<HlsPlaylist> {
        val parser = media3.createPlaylistParser()
        return ParsingLoadable.Parser { uri, playlist ->
            parser.parse(uri, playlist.readBytes().decodeToString().replace("mp4a.40.34", "mp4a.6B", ignoreCase = true).byteInputStream())
        }
    }

    /** A media playlist names no codecs. */
    override fun createPlaylistParser(
        multivariantPlaylist: HlsMultivariantPlaylist,
        previousMediaPlaylist: HlsMediaPlaylist?,
    ): ParsingLoadable.Parser<HlsPlaylist> = media3.createPlaylistParser(multivariantPlaylist, previousMediaPlaylist)
}
