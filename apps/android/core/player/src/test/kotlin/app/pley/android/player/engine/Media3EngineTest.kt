package app.pley.android.player.engine

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.SurfaceTexture
import android.media.AudioManager
import android.os.Looper
import android.os.SystemClock
import android.view.Surface
import androidx.media3.common.C
import androidx.media3.common.MimeTypes
import androidx.media3.common.Player
import androidx.media3.test.utils.FakeClock
import androidx.media3.test.utils.robolectric.RobolectricUtil
import androidx.media3.test.utils.robolectric.ShadowMediaCodecConfig
import androidx.media3.test.utils.robolectric.TestPlayerRunHelper
import androidx.test.core.app.ApplicationProvider
import app.pley.android.caps.CapsDetails
import app.pley.android.caps.CapsSnapshot
import app.pley.android.caps.DecoderPolicy
import app.pley.android.caps.DisplayModeInfo
import app.pley.android.caps.DisplayState
import app.pley.android.caps.MatchContent
import app.pley.android.common.DeviceProfile
import app.pley.android.common.FormFactor
import app.pley.android.common.Tier
import app.pley.android.model.DynamicRange
import app.pley.android.model.MediaStream
import app.pley.android.model.StreamKind
import app.pley.android.model.caps.ClientCaps
import app.pley.android.model.caps.DolbyVisionCaps
import app.pley.android.player.EngineSource
import app.pley.android.player.music.EngineMusicOutput
import app.pley.android.player.music.MusicOutput
import app.pley.android.player.music.OutputError
import app.pley.android.player.music.TrackInfo
import app.pley.android.player.session.EngineError
import app.pley.android.player.session.Media3EngineLink
import app.pley.android.testing.network.asked
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockResponseBody
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import mockwebserver3.SocketEffect
import okhttp3.Headers
import okhttp3.OkHttpClient
import okio.Buffer
import okio.BufferedSink
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import java.io.File
import java.nio.ByteBuffer
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.runBlocking

@RunWith(RobolectricTestRunner::class)
class Media3EngineTest {
    @get:Rule
    val codecs: ShadowMediaCodecConfig = ShadowMediaCodecConfig.withNoDefaultSupportedCodecs()

    private val context: Context = ApplicationProvider.getApplicationContext()
    private val engines = mutableListOf<Media3Engine>()

    private val phone = DeviceProfile(FormFactor.Phone, fireTv = false, tier = Tier.T2, model = "Pixel 7a", totalRamBytes = 8L shl 30, lowRam = false)
    private val tv = DeviceProfile(FormFactor.Tv, fireTv = false, tier = Tier.T2, model = "Google TV Streamer", totalRamBytes = 4L shl 30, lowRam = false)

    /** The fixture server's 20 s clip: H.264 High 1080p24 8-bit SDR, AAC stereo. */
    private val clip: ByteArray by lazy {
        javaClass.classLoader!!.getResourceAsStream("app/pley/android/fixtures/media/sample-1080p.mp4")!!.use { it.readBytes() }
    }

    private class MemoryFrameRate(var timeouts: Int = 0) : FrameRateMemory {
        val turnedOff = mutableMapOf<String, Set<Int>>()

        override suspend fun timeouts(displayKey: String) = timeouts

        override suspend fun setTimeouts(displayKey: String, count: Int) = Unit

        override suspend fun turnedOffHdrTypes(displayKey: String) = turnedOff[displayKey].orEmpty()

        override suspend fun setTurnedOffHdrTypes(displayKey: String, types: Set<Int>) {
            turnedOff[displayKey] = types
        }

        override suspend fun takeHint() = false
    }

    /** A display that switches at once, then shows the mode's HDR types, less those [turnedOff] in the system's settings. */
    private class FakeHost(var display: DisplayState, private val turnedOff: Set<Int> = emptySet()) : DisplayModeHost {
        val requested = mutableListOf<Int>()

        override val displayKey = "0:HDMI"

        override fun read() = display

        override fun request(modeId: Int) {
            requested += modeId
        }

        override suspend fun awaitMode(modeId: Int, timeoutMs: Long): Boolean {
            val shows = display.modes.firstOrNull { it.id == modeId }?.hdrTypes?.let { it - turnedOff }
            display = display.copy(activeModeId = modeId, hdrCapabilities = shows ?: display.hdrCapabilities)
            return true
        }
    }

    private fun snapshot(policy: DecoderPolicy) = CapsSnapshot(ClientCaps(), emptyList(), CapsDetails(policy = policy))

    private fun engine(
        profile: DeviceProfile = phone,
        caps: CapsSnapshot? = null,
        client: OkHttpClient = OkHttpClient(),
        host: DisplayModeHost? = null,
        settings: EngineSettings = EngineSettings(),
        music: Boolean = false,
        now: () -> Long = SystemClock::elapsedRealtime,
        memory: FrameRateMemory = MemoryFrameRate(),
    ): Media3Engine = Media3Engine(
        context = context,
        profile = profile,
        music = music,
        caps = { caps },
        mediaClient = { client },
        settings = { settings },
        frameRateMemory = memory,
        focusPort = if (music) null else AndroidFocusPort(context),
        sdk = 34,
        now = now,
        hostFor = { host ?: WindowModeHost(it) },
        // Moves on by itself whenever the player's threads wait, even while a file is really being read, so a
        // test that waits for READY prepares paused: Media3's stuck-buffering check could reach 10 minutes first.
        playerClock = FakeClock(true),
    ).also { engines += it }

    @After
    fun releaseAll() = engines.forEach { it.release() }

    private fun file(): String {
        val f = File.createTempFile("clip", ".mp4").apply { deleteOnExit() }
        f.writeBytes(clip)
        return f.toURI().toString()
    }

    @Test
    fun aBundledMp4ReachesReadyAndPlaysOnAPhone() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine()
        engine.player.setVideoSurface(Surface(SurfaceTexture(1)))
        engine.prepare(EngineSource(file(), hls = false, mimeType = "video/mp4"), startMs = 0, playWhenReady = false)

        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        engine.player.play()
        assertTrue("audio focus granted", engine.player.playWhenReady)
        TestPlayerRunHelper.run(engine.player).untilPositionAtLeast(2_000)

        // The first frame itself is checked on a device (EngineOnDeviceTest).
        val state = engine.state.value
        assertNull(state.needsServerHelp)
        assertEquals(1920, state.stats.width)
        assertEquals("SDR", state.stats.dynamicRange)
        assertNotNull(state.stats.videoDecoder)
    }

    /** Another stream of the same video (a quality chosen, the next episode) plays on the decoder that is there. */
    @Test
    fun theDecodersAreStillNamedOnceAnotherStreamPlaysOnThem() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine()
        engine.player.setVideoSurface(Surface(SurfaceTexture(1)))
        val source = EngineSource(file(), hls = false, mimeType = "video/mp4")
        engine.prepare(source, startMs = 0, playWhenReady = false)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        engine.player.play()
        TestPlayerRunHelper.run(engine.player).untilPositionAtLeast(1_000)
        val before = engine.state.value.stats
        assertNotNull(before.videoDecoder)
        assertNotNull(before.audioDecoder)

        engine.prepare(source, startMs = 0, playWhenReady = false)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        engine.player.play()
        TestPlayerRunHelper.run(engine.player).untilPositionAtLeast(1_000)
        val after = engine.state.value.stats
        assertEquals(before.videoDecoder, after.videoDecoder)
        assertEquals(before.videoDecoderMime, after.videoDecoderMime)
        assertEquals(before.audioDecoder, after.audioDecoder)
    }

    @Test
    fun musicPlaysTheAudioAloneAndMissesNothing() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine(music = true)
        engine.prepare(EngineSource(file(), hls = false), startMs = 0, playWhenReady = false)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        engine.player.play()
        TestPlayerRunHelper.run(engine.player).untilPositionAtLeast(1_000)
        assertNull(engine.state.value.needsServerHelp)
        assertNull("no video decoder for music", engine.state.value.stats.videoDecoder)
        assertNotNull(engine.state.value.stats.audioDecoder)
        assertTrue(engine.player.trackSelectionParameters.audioOffloadPreferences.audioOffloadMode != 0)
    }

    @Test
    fun videoWithoutAnAllowedDecoderNeedsTheServer() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine()
        engine.prepare(EngineSource(file(), hls = false), startMs = 0, playWhenReady = false)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        assertEquals(NeedsServerHelp(video = true, audio = false), engine.state.value.needsServerHelp)
    }

    @Test
    fun theMediaClientCarriesTheTokenAndTheFileArrivesInRanges() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val server = MockWebServer()
        server.dispatcher = RangeDispatcher(clip, token = "Bearer secret", mediaTrickles = true)
        server.start()
        try {
            val client = OkHttpClient.Builder()
                .addInterceptor { chain -> chain.proceed(chain.request().newBuilder().header("Authorization", "Bearer secret").build()) }
                .build()
            val engine = engine(client = client)
            assertEquals(0L, engine.received)
            engine.prepare(EngineSource(server.url("/api/files/1/stream").toString(), hls = false), startMs = 5_000, playWhenReady = false)
            TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
            // A resume starts at the key frame before its place (the clip's are 2 s apart).
            assertEquals(4_000L, engine.player.currentPosition)
            // What the server sent is counted: how a live channel is known to come still (LivePlayback).
            assertTrue(engine.received > 0)
            // The header, then from the 5 s point on.
            assertEquals(null, server.asked().headers["Range"])
            assertTrue(server.asked().headers["Range"]!!.startsWith("bytes="))
        } finally {
            server.close()
        }
    }

    /**
     * A resume starts at the key frame before its place, so no frame is
     * decoded only to be dropped; once a frame shows, seeks are exact. The
     * clip's key frames are 2 s apart.
     */
    @Test
    fun aResumeStartsAtAKeyFrameAndSeeksStayExact() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine()
        engine.player.setVideoSurface(Surface(SurfaceTexture(1)))
        engine.prepare(EngineSource(file(), hls = false, mimeType = "video/mp4"), startMs = 5_000, playWhenReady = false)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        assertEquals(4_000L, engine.player.currentPosition)

        engine.player.play()
        TestPlayerRunHelper.run(engine.player).untilPositionAtLeast(4_500)
        engine.player.pause()
        engine.player.seekTo(7_000)
        TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
        assertEquals(7_000L, engine.player.currentPosition)

        // From the start: nothing to move.
        val fresh = engine()
        fresh.prepare(EngineSource(file(), hls = false, mimeType = "video/mp4"), startMs = 0, playWhenReady = false)
        TestPlayerRunHelper.run(fresh.player).untilState(Player.STATE_READY)
        assertEquals(0L, fresh.player.currentPosition)
    }

    @Test
    fun aDroppedLinkIsWaitedForAndPlaybackGoesOn() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        // More than the five tries an answer that is an error gets.
        val drops = AtomicInteger(7)
        val ranges = RangeDispatcher(clip, token = "Bearer secret")
        val server = MockWebServer()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse =
                if (drops.getAndDecrement() > 0) MockResponse.Builder().onResponseStart(SocketEffect.CloseSocket()).build() else ranges.dispatch(request)
        }
        server.start()
        try {
            val client = OkHttpClient.Builder()
                .addInterceptor { chain -> chain.proceed(chain.request().newBuilder().header("Authorization", "Bearer secret").build()) }
                .build()
            // The retries' 90 s on the wall clock: the player's own clock races on while a request is really out.
            val engine = engine(client = client, now = { System.nanoTime() / 1_000_000 })
            engine.prepare(EngineSource(server.url("/api/files/1/stream").toString(), hls = false), startMs = 0, playWhenReady = false)
            RobolectricUtil.runMainLooperUntil { engine.state.value.reconnecting }
            // The failed loads aren't an error: the engine tries again until the server answers.
            TestPlayerRunHelper.run(engine.player).ignoringNonFatalErrors().untilState(Player.STATE_READY)
            RobolectricUtil.runMainLooperUntil { !engine.state.value.reconnecting }
            assertEquals(8, server.requestCount)
        } finally {
            server.close()
        }
    }

    /** What music's output told its listener, in order. */
    private class Told : MusicOutput.Listener {
        val said = mutableListOf<String>()

        override fun onPlayingChanged(playing: Boolean) = Unit

        override fun onEnded() {
            said += "ended"
        }

        override fun onNext() {
            said += "next"
        }

        override fun onError(error: OutputError) {
            said += "error $error"
        }
    }

    @Test
    fun musicPlaysOnToTheTrackPutAfterItAndLetsGoOfTheOneBefore() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine(music = true)
        val output = EngineMusicOutput(engine, MainScope()) { null }
        val told = Told()
        output.setListener(told)
        output.load(EngineSource(file(), hls = false), startMs = 15_000, play = true, info = TrackInfo("One", null, null, null, id = 1))
        output.setNext(EngineSource(file(), hls = false), TrackInfo("Two", null, null, null, id = 2))
        assertEquals(2, engine.player.mediaItemCount)

        RobolectricUtil.runMainLooperUntil { "next" in told.said }
        // The track before is let go; the one playing is described as the next one was.
        assertEquals(1, engine.player.mediaItemCount)
        assertEquals("Two", engine.player.mediaMetadata.title)
        assertEquals(2L, engine.player.currentMediaItem?.mediaMetadata?.extras?.getLong(EngineMusicOutput.TRACK_ID))
        RobolectricUtil.runMainLooperUntil { "ended" in told.said }
        assertEquals(listOf("next", "ended"), told.said)
    }

    @Test
    fun theMusicsPlayerBuffersAsMusicAndVideosAsTheDevice() {
        assertEquals(BufferPlan.of(phone, music = true), engine(music = true).bufferPlan)
        assertEquals(BufferPlan.PHONE, engine().bufferPlan)
        assertEquals(BufferPlan.of(tv), engine(profile = tv).bufferPlan)
    }

    @Test
    fun onlyAVideoIsWokenEverySecondToCountItsFrames() {
        assertFalse(engine(music = true).samplesFrames)
        assertTrue(engine().samplesFrames)
        assertTrue(engine(profile = tv).samplesFrames)
    }

    @Test
    fun musicFetchesNoCoverOfItsOwnWhenTheSessionReadsThemFromTheLibrary() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val asked = mutableListOf<String>()
        val one = TrackInfo("One", null, null, "http://192.0.2.1/api/items/1/images/poster?w=480", id = 1)
        val two = TrackInfo("Two", null, null, "http://192.0.2.1/api/items/2/images/poster?w=480", id = 2)

        // The app's: the session names each cover by address (the music library), and the output asks for none.
        val app = EngineMusicOutput(engine(music = true), MainScope())
        app.load(EngineSource(file(), hls = false), startMs = 0, play = false, info = one)
        app.setNext(EngineSource(file(), hls = false), two)
        shadowOf(Looper.getMainLooper()).idle()
        assertNull(app.player.mediaMetadata.artworkData)

        // Without a library: each track's cover, and the next one's, is fetched for the session.
        val alone = EngineMusicOutput(engine(music = true), MainScope()) { url -> asked += url; null }
        alone.load(EngineSource(file(), hls = false), startMs = 0, play = false, info = one)
        alone.setNext(EngineSource(file(), hls = false), two)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(one.artUrl, two.artUrl), asked)
    }

    @Test
    fun aNextTrackThatCantBeReadFailsAsItselfOnceTheTrackBeforeHasPlayed() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val server = MockWebServer()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse.Builder().code(404).build()
        }
        server.start()
        try {
            val engine = engine(music = true)
            val output = EngineMusicOutput(engine, MainScope()) { null }
            val told = Told()
            output.setListener(told)
            output.load(EngineSource(file(), hls = false), startMs = 15_000, play = true, info = TrackInfo("One", null, null, null, id = 1))
            output.setNext(EngineSource(server.url("/api/files/602/stream").toString(), hls = false), TrackInfo("Two", null, null, null, id = 2))

            RobolectricUtil.runMainLooperUntil { told.said.any { it.startsWith("error") } }
            // Media3 holds the next item's failure until it plays it: the track playing plays to its end, and the music
            // takes the failure as the next track's, as for any track asked for as it comes.
            assertEquals(listOf("next", "error Gone"), told.said)
            assertEquals(2L, engine.player.currentMediaItem?.mediaMetadata?.extras?.getLong(EngineMusicOutput.TRACK_ID))
        } finally {
            server.close()
        }
    }

    @Test
    fun aMissingSessionFailsAtOnceRatherThanRetrying() {
        val server = MockWebServer()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse.Builder().code(404).build()
        }
        server.start()
        try {
            val engine = engine()
            // Not playing: the player's clock moves by itself while the request is really out, and
            // playing, Media3's stuck-buffering check would reach its 10 minutes before a slow 404 came.
            engine.prepare(EngineSource(server.url("/api/playback/s1/index.m3u8").toString(), hls = true), startMs = 0, playWhenReady = false)
            val error = TestPlayerRunHelper.run(engine.player).untilPlayerError()
            assertTrue(MediaRetries.isFinal(error))
            assertEquals(1, server.requestCount)
        } finally {
            server.close()
        }
    }

    /** The server copies an old file's MP3 into its stream, and its master playlist names it as AVPlayer asks. */
    @Test
    fun aStreamsMp3PlaysAsMp3() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AAC, ShadowMediaCodecConfig.CODEC_INFO_MPEG)
        val master = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=160000,CODECS=\"mp4a.40.34\"\nindex.m3u8\n"
        val media = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:2.0,\n0.ts\n#EXT-X-ENDLIST\n"
        val server = MockWebServer()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse = when (request.url.pathSegments.last()) {
                "master.m3u8" -> MockResponse.Builder().body(master).build()
                "index.m3u8" -> MockResponse.Builder().body(media).build()
                else -> MockResponse.Builder().body(Buffer().write(Mp3Segment.of(seconds = 2))).build()
            }
        }
        server.start()
        try {
            val engine = engine()
            engine.prepare(EngineSource(server.url("/api/playback/s1/master.m3u8").toString(), hls = true), startMs = 0, playWhenReady = false)
            TestPlayerRunHelper.run(engine.player).untilState(Player.STATE_READY)
            assertNull(engine.state.value.needsServerHelp)
            val track = engine.player.currentTracks.groups.single { it.type == C.TRACK_TYPE_AUDIO }
            assertEquals(MimeTypes.AUDIO_MPEG, track.getTrackFormat(0).sampleMimeType)
            assertTrue("its decoder takes it", track.isTrackSupported(0) && track.isTrackSelected(0))
        } finally {
            server.close()
        }
    }

    /** What [Media3EngineLink] makes of the error of a direct play of [body], resumed at [startMs]. */
    private fun errorOf(body: ByteArray, startMs: Long): EngineError {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val server = MockWebServer()
        server.dispatcher = RangeDispatcher(body, token = null)
        server.start()
        try {
            val engine = engine()
            engine.prepare(EngineSource(server.url("/api/files/1/stream").toString(), hls = false), startMs, playWhenReady = false)
            return Media3EngineLink.errorOf(TestPlayerRunHelper.run(engine.player).untilPlayerError())
        } finally {
            server.close()
        }
    }

    @Test
    fun aFileCutShortIsReadPastItsEnd() {
        // Its index, which comes first, still lists the media that is gone: the server answers 416 there.
        val error = errorOf(clip.copyOf(clip.size / 2), startMs = 18_000)
        assertEquals(EngineError.Http(416, error.detail), error)
    }

    @Test
    fun aDownloadCutShortIsReadPastItsEnd() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val short = File.createTempFile("short", ".mp4").apply { deleteOnExit() }
        short.writeBytes(clip.copyOf(clip.size / 2))
        val engine = engine()
        engine.prepare(EngineSource(short.toURI().toString(), hls = false), startMs = 18_000, playWhenReady = false)
        val error = Media3EngineLink.errorOf(TestPlayerRunHelper.run(engine.player).untilPlayerError())
        assertEquals(EngineError.Http(416, error.detail), error)
    }

    @Test
    fun aTvWaitsForItsDisplayModeBeforePlaying() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val host = FakeHost(ModeChoiceTest.STREAMER.copy(matchContent = MatchContent.Always))
        val engine = engine(profile = tv, caps = snapshot(DecoderPolicy(tv = true, allowSoftware = true)), host = host)
        val film = MediaStream(index = 0, kind = StreamKind.Video, codec = "h264", frameRate = 23.976, dynamicRange = DynamicRange.Sdr)
        engine.prepare(EngineSource(file(), hls = false, video = film, durationMs = 2 * 60 * 60 * 1000L), startMs = 0, playWhenReady = true)
        // Pressed play at tap time: it buffers, but waits for the window to choose a mode.
        assertFalse(engine.player.playWhenReady)

        val window = Robolectric.buildActivity(Activity::class.java).setup().get().window
        engine.attachWindow(window)
        assertEquals(listOf(46), host.requested)
        assertTrue(engine.state.value.switchingDisplayMode)
        assertEquals("the screen says which rate", 23.976f, engine.state.value.switchingToHz!!, 0.01f)
        assertFalse(engine.player.playWhenReady)

        // Play pressed again while switching: still waits.
        engine.player.play()
        assertFalse(engine.player.playWhenReady)

        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(FrameRateController.SETTLE_MS))
        assertFalse(engine.state.value.switchingDisplayMode)
        assertNull(engine.state.value.switchingToHz)
        assertTrue(engine.player.playWhenReady)
        assertEquals(46, engine.state.value.stats.displayModeId)

        engine.detachWindow()
        assertEquals("the mode goes back to the system's choice", listOf(46, 0), host.requested)
    }

    @Test
    fun aTvPlaysOnThroughTheHdmiDropOfItsOwnModeChange() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val host = FakeHost(ModeChoiceTest.STREAMER.copy(matchContent = MatchContent.Always))
        val engine = engine(profile = tv, caps = snapshot(DecoderPolicy(tv = true, allowSoftware = true)), host = host)
        val film = MediaStream(index = 0, kind = StreamKind.Video, codec = "h264", frameRate = 23.976, dynamicRange = DynamicRange.Sdr)
        engine.prepare(EngineSource(file(), hls = false, video = film, durationMs = 2 * 60 * 60 * 1000L), startMs = 0, playWhenReady = true)
        engine.attachWindow(Robolectric.buildActivity(Activity::class.java).setup().get().window)
        val looper = shadowOf(Looper.getMainLooper())

        // As a Fire TV does while the mode changes: its HDMI audio goes, and Android says the output became noisy.
        context.sendBroadcast(Intent(AudioManager.ACTION_HDMI_AUDIO_PLUG).putExtra(AudioManager.EXTRA_AUDIO_PLUG_STATE, 0))
        context.sendBroadcast(Intent(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        looper.idle()
        assertFalse(engine.player.playWhenReady)

        looper.idleFor(Duration.ofMillis(FrameRateController.SETTLE_MS))
        assertTrue("the resume plays once the mode settles", engine.player.playWhenReady)

        // The drop's late news doesn't pause it either...
        context.sendBroadcast(Intent(AudioManager.ACTION_HDMI_AUDIO_PLUG).putExtra(AudioManager.EXTRA_AUDIO_PLUG_STATE, 0))
        looper.idle()
        assertTrue(engine.player.playWhenReady)

        // ...but the HDMI output going later still does.
        looper.idleFor(Duration.ofMillis(Media3Engine.SWITCH_QUIET_MS))
        context.sendBroadcast(Intent(AudioManager.ACTION_HDMI_AUDIO_PLUG).putExtra(AudioManager.EXTRA_AUDIO_PLUG_STATE, 0))
        looper.idle()
        assertFalse(engine.player.playWhenReady)
    }

    @Test
    fun aLiveChannelGoesQuietForAnotherAppsSoundAndPlaysOn() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val engine = engine()
        val channel = EngineSource(file(), hls = false, mimeType = "video/mp4", live = true)
        engine.prepare(channel, startMs = 0, playWhenReady = true)
        val looper = shadowOf(Looper.getMainLooper())
        looper.idle()

        // Another app plays: the channel doesn't pause (its player would play it again, taking the focus back).
        shadowOf(context.getSystemService(AudioManager::class.java)).lastAudioFocusRequest.listener.onAudioFocusChange(AudioManager.AUDIOFOCUS_LOSS)
        looper.idle()
        assertTrue(engine.player.playWhenReady)
        assertEquals(0f, engine.player.volume, 0f)

        // The next channel tuned, playing on, asks for the sound again.
        engine.prepare(channel, startMs = 0, playWhenReady = true)
        looper.idle()
        assertTrue(engine.player.playWhenReady)
        assertEquals(1f, engine.player.volume, 0f)
    }

    @Test
    fun aTvLeavesTheModeForShortItemsAndPhonesNeverWait() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val host = FakeHost(ModeChoiceTest.STREAMER.copy(matchContent = MatchContent.Always))
        val film = MediaStream(index = 0, kind = StreamKind.Video, codec = "h264", frameRate = 23.976)
        val trailer = engine(profile = tv, caps = snapshot(DecoderPolicy(tv = true, allowSoftware = true)), host = host)
        trailer.prepare(EngineSource(file(), hls = false, video = film, durationMs = 150_000), startMs = 0, playWhenReady = true)
        assertTrue(trailer.player.playWhenReady)

        val off = engine(profile = tv, caps = snapshot(DecoderPolicy(tv = true, allowSoftware = true)), host = host, settings = EngineSettings(refreshRate = RefreshRateMatching.Off))
        off.prepare(EngineSource(file(), hls = false, video = film, durationMs = 7_200_000), startMs = 0, playWhenReady = true)
        assertTrue(off.player.playWhenReady)

        val onPhone = engine()
        onPhone.prepare(EngineSource(file(), hls = false, video = film, durationMs = 7_200_000), startMs = 0, playWhenReady = true)
        assertTrue(onPhone.player.playWhenReady)
        assertEquals(emptyList<Int>(), host.requested)
    }

    /** A TV that shows Dolby Vision at 23.976 Hz but not in its 60 Hz home screen mode. */
    private val dolbyVisionAt24 = DisplayState(
        modes = listOf(
            DisplayModeInfo(1, 3840, 2160, 60f, hdrTypes = listOf(ModeChoice.HDR_HDR10)),
            DisplayModeInfo(2, 3840, 2160, 23.976f, hdrTypes = listOf(ModeChoice.HDR_DOLBY_VISION, ModeChoice.HDR_HDR10)),
        ),
        activeModeId = 1,
        hdrCapabilities = listOf(ModeChoice.HDR_HDR10),
        matchContent = MatchContent.Always,
    )
    private val dolbyVisionTv = CapsSnapshot(
        ClientCaps(),
        emptyList(),
        CapsDetails(
            policy = DecoderPolicy(tv = true),
            screenHdrTypes = listOf(DynamicRange.Hdr10, DynamicRange.DolbyVision),
            dolbyVisionProfiles = listOf(DolbyVisionCaps(profile = 8)),
        ),
    )
    private val dolbyVisionFilm = MediaStream(
        index = 0,
        kind = StreamKind.Video,
        codec = "hevc",
        frameRate = 23.976,
        dynamicRange = DynamicRange.DolbyVision,
        dvProfile = 8,
        dvBlCompat = 1,
    )
    private val twoHours = 2 * 60 * 60 * 1000L

    @Test
    fun dolbyVisionIsJudgedForTheModeTheVideoPlaysIn() = runBlocking {
        val memory = MemoryFrameRate()
        val engine = engine(profile = tv, caps = dolbyVisionTv, host = FakeHost(dolbyVisionAt24), memory = memory)
        engine.attachWindow(Robolectric.buildActivity(Activity::class.java).setup().get().window)
        assertEquals("a film switches to 23.976 Hz, which shows it", true, engine.dolbyVisionShown(dolbyVisionFilm, twoHours))
        assertEquals("a trailer stays in the 60 Hz mode", false, engine.dolbyVisionShown(dolbyVisionFilm, 150_000))
        assertEquals("so does a frame rate unknown", false, engine.dolbyVisionShown(dolbyVisionFilm.copy(frameRate = null), twoHours))
        memory.timeouts = FrameRateController.GIVE_UP_AFTER
        assertEquals("and a film where Auto gave up", false, engine.dolbyVisionShown(dolbyVisionFilm, twoHours))
        val off = engine(profile = tv, caps = dolbyVisionTv, host = FakeHost(dolbyVisionAt24), settings = EngineSettings(refreshRate = RefreshRateMatching.Off))
        off.attachWindow(Robolectric.buildActivity(Activity::class.java).setup().get().window)
        assertEquals("matching turned off", false, off.dolbyVisionShown(dolbyVisionFilm, twoHours))
    }

    @Test
    fun dolbyVisionTurnedOffShowsInTheFilmsModeAndIsRemembered() {
        codecs.addDecoders(ShadowMediaCodecConfig.CODEC_INFO_AVC, ShadowMediaCodecConfig.CODEC_INFO_AAC)
        val memory = MemoryFrameRate()
        val host = FakeHost(dolbyVisionAt24, turnedOff = setOf(ModeChoice.HDR_DOLBY_VISION))
        val engine = engine(profile = tv, caps = dolbyVisionTv, host = host, memory = memory)
        engine.attachWindow(Robolectric.buildActivity(Activity::class.java).setup().get().window)
        // The home screen's mode doesn't list Dolby Vision, so it can't say it is turned off.
        assertEquals(true, runBlocking { engine.dolbyVisionShown(dolbyVisionFilm, twoHours) })

        val source = EngineSource(file(), hls = false, video = dolbyVisionFilm, durationMs = twoHours, dolbyVision = true)
        engine.prepare(source, startMs = 0, playWhenReady = false)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(FrameRateController.SETTLE_MS))
        assertEquals(listOf(2), host.requested)
        assertEquals("seen in the film's mode", setOf(ModeChoice.HDR_DOLBY_VISION), memory.turnedOff[host.displayKey])
        assertEquals(false, runBlocking { engine.dolbyVisionShown(dolbyVisionFilm, twoHours) })
    }

    /**
     * Serves [body] with ranges, as the server's /stream does, to requests carrying [token] only (to all without one).
     *
     * With [mediaTrickles], the answer to a request for the whole file sends the file's index at once and its media a
     * byte at a time until a range is asked for, as a film's media is still on its way when its player goes to where
     * it resumes. The clip is small enough to come whole before a busy machine's player gets there, which then finds
     * its place in what it has and asks for nothing more.
     */
    private class RangeDispatcher(private val body: ByteArray, private val token: String?, private val mediaTrickles: Boolean = false) : Dispatcher() {
        private val rangeAsked = CountDownLatch(1)

        override fun dispatch(request: RecordedRequest): MockResponse {
            if (token != null && request.headers["Authorization"] != token) return MockResponse.Builder().code(401).build()
            val range = request.headers["Range"]?.removePrefix("bytes=")?.split('-')
            if (range != null) rangeAsked.countDown()
            val start = range?.getOrNull(0)?.toLongOrNull() ?: 0L
            if (start >= body.size) return MockResponse.Builder().code(416).setHeader("Content-Range", "bytes */${body.size}").build()
            val end = range?.getOrNull(1)?.toLongOrNull() ?: (body.size - 1L)
            val slice = body.copyOfRange(start.toInt(), end.toInt() + 1)
            val headers = Headers.Builder()
                .add("Content-Type", "video/mp4")
                .add("Accept-Ranges", "bytes")
                .apply { if (range != null) add("Content-Range", "bytes $start-$end/${body.size}") }
                .build()
            return MockResponse.Builder()
                .code(if (range != null) 206 else 200)
                .headers(headers)
                .apply { if (range == null && mediaTrickles) body(trickling()) else body(Buffer().write(slice)) }
                .build()
        }

        /** The whole file: its index, then a byte every [TRICKLE_MS] until a range is asked for, then the rest. */
        private fun trickling() = object : MockResponseBody {
            override val contentLength = body.size.toLong()

            override fun writeTo(sink: BufferedSink) {
                var sent = indexEnd()
                sink.write(body, 0, sent).flush()
                // Each byte ends a read the player has given up, so it asks for its range without waiting for the
                // read's own limit. A player that never asks is trickled to until its connection closes.
                while (sent < body.size && !rangeAsked.await(TRICKLE_MS, TimeUnit.MILLISECONDS)) {
                    sink.writeByte(body[sent++].toInt()).flush()
                }
                sink.write(body, sent, body.size - sent)
            }
        }

        /** Where the file's index ends: its `moov` box, which comes before the media. */
        private fun indexEnd(): Int {
            var at = 0
            var type: String
            do {
                type = String(body, at + 4, 4, Charsets.US_ASCII)
                at += ByteBuffer.wrap(body, at, 4).int
            } while (type != "moov")
            return at
        }

        private companion object {
            const val TRICKLE_MS = 50L
        }
    }
}
