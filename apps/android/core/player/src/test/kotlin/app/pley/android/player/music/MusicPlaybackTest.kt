@file:OptIn(ExperimentalCoroutinesApi::class)

package app.pley.android.player.music

import app.pley.android.model.Chapter
import app.pley.android.model.Control
import app.pley.android.model.ItemDetail
import app.pley.android.model.ItemKind
import app.pley.android.model.ItemSummary
import app.pley.android.model.MediaFile
import app.pley.android.model.PlaybackInfo
import app.pley.android.model.PlaybackMethod
import app.pley.android.model.PlaybackMode
import app.pley.android.model.PlaybackRequest
import app.pley.android.model.ProgressReport
import app.pley.android.model.ProgressState
import app.pley.android.model.ServerEvent
import app.pley.android.model.caps.ClientCaps
import app.pley.android.network.ApiException
import app.pley.android.network.OfflineException
import app.pley.android.network.PleyApi
import app.pley.android.player.EngineSource
import app.pley.android.player.MusicError
import app.pley.android.player.MusicRepeat
import app.pley.android.player.music.library.MusicSelection
import app.pley.android.player.session.SessionReporter
import app.pley.android.testing.network.FakePleyApi
import java.io.IOException
import kotlin.random.Random
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The music queue against the server: sessions per track, the reports'
 * cadence, the hand-off from one track to the next, Previous, what
 * happens when a track fails, and a video taking over.
 */
class MusicPlaybackTest {
    private val album = (1..3L).map { track(it) }
    private val api = FakePleyApi()
    private val output = FakeOutput()
    private val events = MutableSharedFlow<ServerEvent>()

    /** What the music told the app, in order (LiveUpdates.playing). */
    private val held = mutableListOf<Boolean>()

    /** The sessions it said it plays, in order (RemoteRepository.here). */
    private val here = mutableListOf<String?>()

    private fun TestScope.music(server: PleyApi = api): MusicPlayback {
        val env = MusicEnvironment(
            api = { server },
            caps = { ClientCaps(containers = listOf("mp4"), audioCodecs = listOf("aac")) },
            clientId = { "android-test-music" },
            reporter = SessionReporter(backgroundScope),
            output = { output },
            events = events,
            playing = { _, playing -> held += playing },
            here = { _, id -> here += id },
        )
        return MusicPlayback(env, backgroundScope, Random(1))
    }

    /**
     * Runs what is due and a second more: the music's work runs in the
     * test's background scope, which advanceUntilIdle doesn't wait for.
     */
    private fun TestScope.settle() {
        runCurrent()
        advanceTimeBy(1_000)
        runCurrent()
    }

    private fun starts(): List<PlaybackRequest> = api.calls("startPlayback").map { it.args[0] as PlaybackRequest }

    private fun reports(): List<ProgressReport> = api.calls("reportProgress").map { it.args[1] as ProgressReport }

    @Test
    fun anAlbumPlaysFromTheTrackChosenWithItsOwnSession() = runTest {
        val music = music()
        music.play(album, startIndex = 1)
        runCurrent()

        val request = starts().single()
        assertEquals(2L, request.itemId)
        assertEquals("android-test-music", request.clientId)
        assertEquals(PlaybackMode.Auto, request.mode)
        assertEquals(listOf("aac"), request.caps.audioCodecs)
        assertEquals("http://127.0.0.1:7539/api/files/601/stream", output.loaded.single().url)
        assertEquals("Track 2", output.info?.title)
        assertEquals("Harbour Lights", output.info?.artist)
        assertTrue(output.info?.artUrl.orEmpty().contains("/api/items/50/images/poster"))

        output.startPlaying()
        val now = music.nowPlaying.value!!
        assertEquals(2L, now.itemId)
        assertTrue(now.playing)
        assertEquals(1, now.index)
        assertEquals(3, now.count)
        assertEquals("Harbour Lights · Deep Water", now.byline)
    }

    @Test
    fun aBookPlaysAtItsSpeedAndMusicAsRecorded() = runTest {
        val music = music()
        music.setBookSpeed(1.5f)
        val parts = listOf(track(1).copy(kind = ItemKind.Part), track(2).copy(kind = ItemKind.Part))
        music.play(parts, startIndex = 1, startMs = 600_000)
        runCurrent()
        assertEquals(1.5f, output.playsAt)
        assertEquals(600_000L, output.startPositions.single())

        music.setBookSpeed(2f)
        assertEquals(2f, output.playsAt)

        // An album after it: as recorded, the book's speed kept for the next book.
        music.play(album)
        runCurrent()
        assertEquals(1f, output.playsAt)
        music.setBookSpeed(1.25f)
        assertEquals(1f, output.playsAt)
        assertEquals(1.25f, music.bookSpeed.value)
    }

    @Test
    fun previousAndNextGoThroughTheChaptersOfABookInOneFile() = runTest {
        val music = music()
        val chapters = listOf(Chapter(0, 60_000, "Opening"), Chapter(60_000, 120_000, null), Chapter(120_000, 180_000, "End"))
        api.answer("item", ItemDetail(id = 1, libraryId = 1, kind = ItemKind.Part, title = "Book", files = listOf(MediaFile(id = 601, path = "book.m4b", chapters = chapters))))
        val parts = listOf(track(1).copy(kind = ItemKind.Part), track(2).copy(kind = ItemKind.Part))
        music.play(parts, startMs = 70_000)
        runCurrent()
        output.position = 70_000
        output.startPlaying()
        val now = music.nowPlaying.value!!
        assertTrue(now.book)
        assertEquals(chapters, now.chapters)
        assertEquals(1, now.chapter)

        // Next: the next chapter of the same file, not the next part.
        music.next()
        assertEquals(120_000L, output.seeks.last())
        assertEquals(2, music.nowPlaying.value!!.chapter)
        assertEquals(1, starts().size)
        // Previous more than 3 seconds in: the chapter's start; within them, the chapter before.
        output.position = 130_000
        music.previous()
        assertEquals(120_000L, output.seeks.last())
        music.previous()
        assertEquals(60_000L, output.seeks.last())
        assertEquals(1, music.nowPlaying.value!!.chapter)

        // The chapter playing is said as the next one starts, at the book's speed.
        music.setBookSpeed(2f)
        advanceTimeBy(5_000)
        output.position = 120_500
        advanceTimeBy(30_000)
        runCurrent()
        assertEquals(2, music.nowPlaying.value!!.chapter)

        // Next from the last chapter: the next part, which has none of its own here.
        api.answer("item", ItemDetail(id = 2, libraryId = 1, kind = ItemKind.Part, title = "Book"))
        music.next()
        runCurrent()
        assertEquals(2L, starts().last().itemId)
        assertEquals(emptyList<Chapter>(), music.nowPlaying.value!!.chapters)
    }

    @Test
    fun beforeTheFirstChapterAndAfterAVideoChaptersStillGoWherePressed() = runTest {
        val music = music()
        // The first mark comes after an intro.
        val chapters = listOf(Chapter(30_000, 90_000, "One"), Chapter(90_000, 180_000, "Two"))
        api.answer("item", ItemDetail(id = 1, libraryId = 1, kind = ItemKind.Part, title = "Book", files = listOf(MediaFile(id = 601, path = "book.m4b", chapters = chapters))))
        music.play(listOf(track(1).copy(kind = ItemKind.Part), track(2).copy(kind = ItemKind.Part)))
        runCurrent()
        output.startPlaying()
        output.position = 5_000
        assertEquals(-1, music.nowPlaying.value!!.chapter)
        assertTrue(music.nowPlaying.value!!.hasNextChapter)
        // Previous in the intro: the part's own rule (its start), no chapter to step back to.
        music.previous()
        assertEquals(0L, output.seeks.last())
        // Next: the first chapter.
        music.next()
        assertEquals(30_000L, output.seeks.last())

        // A video took the session: Next moves the place, and Play starts the part there.
        music.pauseForVideo()
        music.next()
        assertEquals(90_000L, music.position().positionMs)
        music.play()
        runCurrent()
        assertEquals(90_000L, starts().last().startMs)
        assertEquals(1L, starts().last().itemId)
    }

    @Test
    fun seekingByStepsStaysWithinTheTrack() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 10_000
        music.seekBy(-15_000)
        assertEquals(0L, output.seeks.last())
        output.position = 170_000
        music.seekBy(30_000)
        assertEquals(180_000L, output.seeks.last())
    }

    @Test
    fun pauseAndPlayWhileATrackIsAskedForDecideWhetherItPlaysOnceLoaded() = runTest {
        val music = music()
        api.hold()
        music.play(album)
        runCurrent()
        // A car's Pause comes while the server is still asked: the old track isn't played, the new one waits.
        music.pause()
        api.release()
        settle()
        assertEquals(1, output.loaded.size)
        assertFalse(output.wants)

        api.hold()
        music.next()
        runCurrent()
        music.pause()
        music.play()
        api.release()
        settle()
        assertEquals(2, output.loaded.size)
        assertTrue(output.wants)

        api.hold()
        music.next()
        runCurrent()
        music.toggle()
        api.release()
        settle()
        assertFalse(output.wants)
    }

    @Test
    fun progressGoesOutEveryTenSecondsWhilePlayingOnPauseAndEveryThirtyPaused() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 12_000
        advanceTimeBy(25_000)
        runCurrent()
        assertEquals(listOf(ProgressState.Playing, ProgressState.Playing), reports().map { it.state })
        assertEquals("0b6d5e9a2c4f4a7e8d1c3b5a7f9e2d4c", reports().first().sessionId)

        output.position = 31_000
        music.pause()
        runCurrent()
        assertEquals(ProgressState.Paused, reports().last().state)
        assertEquals(31_000, reports().last().positionMs)

        // Paused: every 30 s, so the server keeps the session (it lets one go after 90 s unheard).
        val count = reports().size
        advanceTimeBy(20_000)
        runCurrent()
        assertEquals(count, reports().size)
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(count + 1, reports().size)
        assertEquals(ProgressState.Paused, reports().last().state)
        assertEquals(31_000, reports().last().positionMs)

        // Playing on: at once, and once.
        music.play()
        runCurrent()
        assertEquals(count + 2, reports().size)
        assertEquals(ProgressState.Playing, reports().last().state)
    }

    @Test
    fun aVideoEndsTheMusicsSessionAndPlayStartsANewOneWhereItWas() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 30_000
        music.pauseForVideo()
        settle()
        assertEquals(1, api.calls("stopPlayback").size)
        assertEquals(ProgressState.Stopped, reports().last().state)
        assertEquals(30_000, reports().last().positionMs)
        val now = music.nowPlaying.value!!
        assertFalse(now.playing)
        assertEquals(1L, now.itemId)

        // Nothing keeps a session through the film.
        val asked = api.calls.size
        advanceTimeBy(600_000)
        runCurrent()
        assertEquals(asked, api.calls.size)

        music.toggle()
        settle()
        assertEquals(listOf(1L, 1L), starts().map { it.itemId })
        assertEquals(30_000L, starts().last().startMs)
        assertEquals(30_000L, output.startPositions.last())
        assertTrue(output.playWhenReady)
    }

    @Test
    fun leavingTheTvAppPausesMusicThatPlaysAndItPlaysOnWhereItWas() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 30_000
        music.pauseForLeave(playOnReturn = true)
        settle()
        assertEquals(1, api.calls("stopPlayback").size)
        assertFalse(music.nowPlaying.value!!.playing)

        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L, 1L), starts().map { it.itemId })
        assertEquals(30_000L, starts().last().startMs)
        assertTrue(output.playWhenReady)
    }

    @Test
    fun aTrackStillAskedForWhenTheTvAppIsLeftPlaysOnWhenItIsBack() = runTest {
        val music = music()
        music.play(album)
        // Left before the server answered: nothing was asked for yet.
        music.pauseForLeave(playOnReturn = true)
        settle()
        assertEquals(emptyList<PlaybackRequest>(), starts())

        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L), starts().map { it.itemId })
        assertTrue(output.playWhenReady)
    }

    @Test
    fun musicPausedWhileItBuffersStaysPausedAfterTheTvAppIsLeft() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        music.pause()
        output.buffer()
        assertTrue(music.nowPlaying.value!!.loading)

        music.pauseForLeave(playOnReturn = true)
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(0, api.calls("stopPlayback").size)
        assertEquals(1, starts().size)
        assertFalse(output.playWhenReady)
    }

    @Test
    fun musicPlayedAndPausedAgainWhileAwayStaysPaused() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = true)
        settle()
        // A media key on the TV's home screen plays it, then pauses it.
        music.play()
        settle()
        output.startPlaying()
        music.pause()

        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(2, starts().size)
        assertFalse(output.playWhenReady)
    }

    @Test
    fun leavingWhileTheNextTrackIsAskedForPlaysItFromItsStart() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 83_000
        music.next()
        // Left before the server answered for track 2: the output is still at track 1's place.
        music.pauseForLeave(playOnReturn = true)
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertNull(starts().last().startMs)
        assertEquals(0L, output.startPositions.last())
        assertTrue(output.playWhenReady)
    }

    @Test
    fun theNextTrackPausedWhileItIsAskedForStaysPausedAfterTheTvAppIsLeft() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.next()
        // Paused before the server answered for track 2: it comes in to wait paused.
        music.pause()
        music.pauseForLeave(playOnReturn = true)
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertFalse(output.playWhenReady)
    }

    @Test
    fun anotherTrackChosenWhileAwayIsLeftAsItIs() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = true)
        settle()
        // The remote's Next, through the media session, on the TV's home screen: it plays.
        music.next()
        settle()
        output.startPlaying()
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertTrue(output.playWhenReady)
    }

    @Test
    fun theOutputFailingWhileAwayStartsNoSessionAndTheMusicStillPlaysOn() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 30_000
        music.pauseForLeave(playOnReturn = true)
        settle()
        // Its last fetch, from the session that just ended.
        output.fail(OutputError.Network)
        settle()
        assertEquals(1, starts().size)
        assertNull(music.nowPlaying.value!!.error)

        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(listOf(1L, 1L), starts().map { it.itemId })
        assertEquals(30_000L, starts().last().startMs)
        assertTrue(output.playWhenReady)
    }

    @Test
    fun pausePressedWhileAwayKeepsTheMusicPaused() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = true)
        // The remote's Pause, through the media session, on the TV's home screen.
        music.pause()
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(1, starts().size)
    }

    @Test
    fun theLastBackAVideoOrAWatchNextProgramLeaveTheMusicPaused() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = false)
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(1, starts().size)

        music.play()
        settle()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = true)
        music.pauseForVideo()
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(2, starts().size)

        music.play()
        settle()
        output.startPlaying()
        music.pauseForLeave(playOnReturn = true)
        music.returnAfterLeave(playOn = false)
        // Forgotten: coming back again later doesn't play it either.
        music.returnAfterLeave(playOn = true)
        settle()
        assertEquals(3, starts().size)
        assertFalse(output.playWhenReady)
    }

    @Test
    fun aTrackEndsWithStoppedThenTheNextOneStartsItsOwnSession() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 3_427_000
        output.end()
        settle()

        val names = api.calls.map { it.method }
        val stopped = names.indexOf("stopPlayback")
        val second = names.lastIndexOf("startPlayback")
        assertTrue("the first session ends before the second starts: $names", stopped in 0 until second)
        val end = reports().last { it.state == ProgressState.Stopped }
        assertEquals(3_427_000, end.positionMs)
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertEquals(2, output.loaded.size)
        assertEquals(1, music.nowPlaying.value?.index)
    }

    @Test
    fun nextIsAskedForAtOnceWhileTheReportsBeforeItAreSlowAndTheyStillGoOutInOrder() = runTest {
        // Reports hang on a slow network; the server's other answers come at once.
        val slow = CompletableDeferred<Unit>()
        val server = object : PleyApi by api {
            override suspend fun reportProgress(itemId: Long, report: ProgressReport) {
                slow.await()
                api.reportProgress(itemId, report)
            }
        }
        val music = music(server)
        val parts = listOf(track(1).copy(kind = ItemKind.Part), track(2).copy(kind = ItemKind.Part))
        music.play(parts)
        runCurrent()
        output.startPlaying()
        output.position = 120_000

        // Next: the part after is asked for without waiting on the reports of the one before.
        music.next()
        advanceTimeBy(MusicPlayback.FLUSH_WAIT_MS + 1)
        runCurrent()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertTrue(api.calls("reportProgress").isEmpty())

        // Once they go out, they are in the order they were made: the part before stopped where it was (its place in
        // the book), its session deleted, then the part after.
        slow.complete(Unit)
        output.startPlaying()
        advanceTimeBy(10_000)
        runCurrent()
        val sent = api.calls.filter { it.method == "reportProgress" || it.method == "stopPlayback" }
        assertEquals("reportProgress" to 1L, sent[0].method to sent[0].args[0])
        assertEquals(ProgressState.Stopped, (sent[0].args[1] as ProgressReport).state)
        assertEquals(120_000L, (sent[0].args[1] as ProgressReport).positionMs)
        assertEquals("stopPlayback", sent[1].method)
        assertEquals("reportProgress" to 2L, sent[2].method to sent[2].args[0])
    }

    /** Plays the album to 20 s before its first track's end, the next one's session answered as [next]. */
    private fun TestScope.nearTheFirstTracksEnd(music: MusicPlayback, next: PlaybackInfo = nextInfo()) {
        output.takes = true
        music.play(album)
        runCurrent()
        output.startPlaying()
        api.answer("startPlayback", next)
        output.position = 100_000
        advanceTimeBy(10_000)
        runCurrent()
        // 80 s left: nothing asked ahead yet.
        assertEquals(1, starts().size)
        output.position = 160_000
        advanceTimeBy(10_000)
        runCurrent()
    }

    @Test
    fun theNextTrackIsAskedForAheadAndPlaysOnWithoutAGap() = runTest {
        val music = music()
        nearTheFirstTracksEnd(music)

        // Asked for beside the track playing, which plays on, and put after it in the output.
        val ahead = starts().last()
        assertEquals(2L, ahead.itemId)
        assertEquals(true, ahead.keepPrevious)
        assertEquals(true, ahead.ahead)
        assertNull(ahead.startMs)
        assertEquals("http://127.0.0.1:7539/api/files/602/stream", output.next?.url)
        assertEquals("Track 2", output.nextInfo?.title)
        assertEquals(DIRECT_SESSION, here.last())

        // The output goes on to it: no new session asked for, nothing loaded, the first session ended at its length.
        output.goOn()
        settle()
        assertEquals(2, starts().size)
        assertEquals(1, output.loaded.size)
        val now = music.nowPlaying.value!!
        assertEquals(2L, now.itemId)
        assertEquals(1, now.index)
        assertTrue(now.playing)
        assertFalse(now.loading)
        assertEquals(listOf(DIRECT_SESSION), api.calls("stopPlayback").map { it.args[0] })
        // The next one says it plays, then the one before ends at its length: the server lists one or the other.
        val (started, ended) = reports().takeLast(2)
        assertEquals("next" to ProgressState.Playing, started.sessionId to started.state)
        assertEquals(DIRECT_SESSION to ProgressState.Stopped, ended.sessionId to ended.state)
        assertEquals(3_427_000L, ended.positionMs)
        assertEquals("next", here.last())
        // Its progress goes out on the next track's session.
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals("next", reports().last().sessionId)
    }

    @Test
    fun whatChangesTheTrackToComeLetsGoOfTheOneAskedAhead() = runTest {
        val music = music()
        nearTheFirstTracksEnd(music)
        assertEquals(2L, starts().last().itemId)

        // Repeat on the track: the same track comes next. The one asked ahead is deleted, never reported as played.
        api.answer("startPlayback", nextInfo(id = "again", fileId = 601))
        music.setRepeat(MusicRepeat.One)
        runCurrent()
        assertEquals(listOf("next"), api.calls("stopPlayback").map { it.args[0] })
        assertTrue(api.calls("reportProgress").none { it.args[0] == 2L })
        assertEquals(listOf(1L, 2L, 1L), starts().map { it.itemId })
        assertEquals("http://127.0.0.1:7539/api/files/601/stream", output.next?.url)

        // Next pressed: the one asked ahead is let go, and the next is asked for as it comes.
        music.next()
        settle()
        assertTrue("again" in api.calls("stopPlayback").map { it.args[0] })
        assertNull(output.next)
        assertEquals(null, starts().last().keepPrevious)
        assertEquals(2L, starts().last().itemId)
    }

    @Test
    fun aTrackAskedAheadIsLetGoPausedAWhileOrSoughtFarFromTheEnd() = runTest {
        val music = music()
        nearTheFirstTracksEnd(music)
        assertTrue(output.next != null)

        // A seek a little back keeps it.
        music.seekTo(140_000)
        assertTrue(output.next != null)
        // Far back, it goes: the server would forget a session it doesn't hear from.
        music.seekTo(30_000)
        runCurrent()
        assertNull(output.next)
        assertEquals(listOf("next"), api.calls("stopPlayback").map { it.args[0] })

        // Near the end again, and paused: kept a while, then let go as the paused report goes out.
        music.seekTo(165_000)
        runCurrent()
        assertTrue(output.next != null)
        music.pause()
        advanceTimeBy(20_000)
        runCurrent()
        assertTrue(output.next != null)
        advanceTimeBy(10_000)
        runCurrent()
        assertNull(output.next)
        // Played again: asked for again.
        music.play()
        output.startPlaying()
        runCurrent()
        assertTrue(output.next != null)
    }

    @Test
    fun aNextTrackRefusedAheadOrFailingOnceItPlaysIsAskedForAsAnyTrack() = runTest {
        val music = music()
        nearTheFirstTracksEnd(music)
        // The output goes on to it, and it fails (the player says so only once it plays it): asked for again where it
        // is, as any track that fails, the session asked ahead ended.
        output.goOn()
        output.fail(OutputError.Gone)
        settle()
        assertEquals(listOf(1L, 2L, 2L), starts().map { it.itemId })
        assertNull(starts().last().keepPrevious)
        assertEquals(listOf(DIRECT_SESSION, "next"), api.calls("stopPlayback").map { it.args[0] })
        assertEquals(2L, music.nowPlaying.value!!.itemId)

        // No transcode free beside the track playing: refused, not asked again for this track, and the next track is
        // asked for as it comes.
        api.reset()
        api.fail("startPlayback", ApiException(503, "transcode_limit", "No transcode is free"))
        output.startPlaying()
        output.position = 165_000
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(listOf(true), starts().map { it.keepPrevious })
        assertNull(output.next)
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(1, starts().size)
        api.reset()
        output.end()
        settle()
        assertEquals(listOf(3L), starts().map { it.itemId })
        assertNull(starts().single().keepPrevious)
    }

    @Test
    fun aNextTrackAskedAheadOutOfTheServersReachIsAskedAgainAtTheNextReport() = runTest {
        val music = music()
        output.takes = true
        music.play(album)
        runCurrent()
        output.startPlaying()
        // A tunnel as the next track is asked for ahead: nothing waits after the track playing.
        api.fail("startPlayback", OfflineException(IOException("tunnel")))
        output.position = 160_000
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertNull(output.next)

        // Back in reach: asked again at the next report, and it waits after the track playing, to play on without a gap.
        api.reset()
        api.answer("startPlayback", nextInfo())
        output.position = 170_000
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(listOf(2L), starts().map { it.itemId })
        assertEquals(true, starts().single().ahead)
        assertEquals("http://127.0.0.1:7539/api/files/602/stream", output.next?.url)
    }

    @Test
    fun theLastTrackAsksForNothingAheadUntilTheQueueRepeats() = runTest {
        val music = music()
        output.takes = true
        music.play(album, startIndex = 2)
        runCurrent()
        output.startPlaying()
        output.position = 170_000
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(1, starts().size)
        assertNull(output.next)

        // Repeat on the queue: the first track comes after the last.
        music.setRepeat(MusicRepeat.All)
        runCurrent()
        assertEquals(listOf(3L, 1L), starts().map { it.itemId })
        output.goOn()
        settle()
        assertEquals(0, music.nowPlaying.value!!.index)
    }

    @Test
    fun theLastTrackEndingStopsAndPlayStartsItAgain() = runTest {
        val music = music()
        music.play(album, startIndex = 2)
        runCurrent()
        output.startPlaying()
        output.end()
        settle()
        val now = music.nowPlaying.value!!
        assertTrue(now.ended)
        assertFalse(now.playing)
        assertEquals(1, starts().size)

        music.toggle()
        settle()
        assertEquals(listOf(3L, 3L), starts().map { it.itemId })
        assertFalse(music.nowPlaying.value!!.ended)
    }

    @Test
    fun previousRestartsAfterThreeSecondsElseGoesBack() = runTest {
        val music = music()
        music.play(album, startIndex = 1)
        runCurrent()
        output.startPlaying()
        output.position = 45_000
        music.previous()
        runCurrent()
        assertEquals(0L, output.seeks.last())
        assertEquals(1, starts().size)

        output.position = 2_000
        music.previous()
        settle()
        assertEquals(listOf(2L, 1L), starts().map { it.itemId })
        // The track left ends where it was.
        assertEquals(2_000, reports().last { it.state == ProgressState.Stopped }.positionMs)
    }

    @Test
    fun aTrackTheDeviceCantDecodeIsAskedForAgainAsATranscode() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 20_000
        output.fail(OutputError.Decode)
        settle()

        val again = starts().last()
        assertEquals(PlaybackMode.Transcode, again.mode)
        assertEquals(20_000L, again.startMs)
        assertEquals(20_000L, output.startPositions.last())

        // A transcode failing too is the end of it.
        api.answer("startPlayback", transcodeInfo())
        output.fail(OutputError.Decode)
        settle()
        assertEquals(MusicError.Unplayable, music.nowPlaying.value?.error)
    }

    @Test
    fun aTrackThatCantBePlayedSaysSoThenTheNextOnePlaysByItself() = runTest {
        val music = music()
        api.fail("startPlayback", RuntimeException("the server can't open the file"))
        music.play(album)
        runCurrent()
        assertEquals(MusicError.Unplayable, music.nowPlaying.value?.error)
        assertEquals(MusicPlayback.SKIP_AFTER_S, music.nowPlaying.value?.nextIn)
        advanceTimeBy(2_000)
        runCurrent()
        assertEquals(MusicPlayback.SKIP_AFTER_S - 2, music.nowPlaying.value?.nextIn)
        assertEquals(listOf(1L), starts().map { it.itemId })

        // The server can open the next one (reset forgets the calls before with the failure).
        api.reset()
        advanceTimeBy(3_000)
        runCurrent()
        val now = music.nowPlaying.value!!
        assertEquals(2L, now.itemId)
        assertNull(now.error)
        assertNull(now.nextIn)
        assertEquals(listOf(2L), starts().map { it.itemId })
    }

    @Test
    fun pausedTheTrackThatCantBePlayedWaitsAndPlayTriesItAgain() = runTest {
        val music = music()
        api.fail("startPlayback", RuntimeException("the server can't open the file"))
        music.play(album)
        runCurrent()
        // Counting down, Play/Pause shows Pause, and the button (toggle) pauses: it doesn't ask for the track again.
        assertTrue(music.nowPlaying.value!!.wantsPlay)
        music.toggle()
        assertNull(music.nowPlaying.value?.nextIn)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        advanceTimeBy(10_000)
        runCurrent()
        assertEquals(1L, music.nowPlaying.value?.itemId)
        assertEquals(MusicError.Unplayable, music.nowPlaying.value?.error)

        assertEquals(listOf(1L), starts().map { it.itemId })

        // Paused, the button plays: the track is tried again.
        api.reset()
        music.toggle()
        settle()
        assertEquals(listOf(1L), starts().map { it.itemId })
        assertNull(music.nowPlaying.value?.error)
    }

    @Test
    fun noTrackPlaysByItselfOutOfTheServersReachAtTheQueuesEndOrRoundAQueueNoneOfPlays() = runTest {
        val music = music()
        // Out of reach, the next track would fail the same way.
        api.fail("startPlayback", OfflineException(IOException("refused")))
        music.play(album)
        runCurrent()
        assertEquals(MusicError.Offline, music.nowPlaying.value?.error)
        assertNull(music.nowPlaying.value?.nextIn)

        // The queue's last track: nothing comes after it.
        api.fail("startPlayback", RuntimeException("the server can't open the file"))
        music.play(album, startIndex = 2)
        runCurrent()
        assertEquals(MusicError.Unplayable, music.nowPlaying.value?.error)
        assertNull(music.nowPlaying.value?.nextIn)

        // A queue that repeats, none of whose tracks plays: each is tried once, then it stops there.
        music.setRepeat(MusicRepeat.All)
        music.play(album)
        advanceTimeBy(60_000)
        runCurrent()
        assertEquals(listOf(1L, 2L, 3L), starts().takeLast(3).map { it.itemId })
        assertEquals(3L, music.nowPlaying.value?.itemId)
        assertNull(music.nowPlaying.value?.nextIn)
    }

    @Test
    fun anExpiredSessionIsStartedAgainWhereItWasThreeTimesAtMost() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 90_000
        repeat(3) {
            output.fail(OutputError.Gone)
            settle()
        }
        assertEquals(4, starts().size)
        assertTrue(starts().drop(1).all { it.startMs == 90_000L && it.mode == PlaybackMode.Auto })
        assertNull(music.nowPlaying.value?.error)

        output.fail(OutputError.Gone)
        settle()
        assertEquals(4, starts().size)
        assertEquals(MusicError.Unplayable, music.nowPlaying.value?.error)
    }

    @Test
    fun aFailureThePlayerCantNameAsksTheServer() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 15_000
        // The session goes on: the track is at fault, asked for once more as a transcode.
        output.fail(OutputError.Other)
        settle()
        assertEquals(1, api.calls("playbackStatus").size)
        assertEquals(PlaybackMode.Transcode, starts().last().mode)
        assertEquals(15_000L, starts().last().startMs)

        // The server out of reach: a new session where it was, three times in a row, then it says so.
        api.answer("startPlayback", transcodeInfo())
        api.fail("playbackStatus", OfflineException(IOException("refused")))
        repeat(MusicPlayback.MAX_RECREATES) {
            output.fail(OutputError.Other)
            settle()
        }
        assertEquals(5, starts().size)
        assertNull(music.nowPlaying.value?.error)
        output.fail(OutputError.Other)
        settle()
        assertEquals(5, starts().size)
        assertEquals(MusicError.Offline, music.nowPlaying.value?.error)
    }

    @Test
    fun aFailureThePlayerCantNameIsTheServersStopWhenItSaysSo() = runTest {
        api.fail("playbackStatus", ApiException(410, "session_stopped", "Stopped by Ann."))
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 8_000
        output.fail(OutputError.Other)
        settle()
        assertEquals(MusicError.Stopped, music.nowPlaying.value?.error)
        assertEquals(1, starts().size)
        assertTrue(api.calls("stopPlayback").isEmpty())
        // Where it was is kept, and nothing is deleted.
        assertEquals(ProgressState.Stopped, reports().last().state)
        assertEquals(8_000, reports().last().positionMs)
    }

    @Test
    fun aSessionStoppedByTheServerStaysStopped() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.fail(OutputError.Stopped)
        settle()
        assertEquals(1, starts().size)
        assertEquals(MusicError.Stopped, music.nowPlaying.value?.error)
        assertTrue(api.calls("stopPlayback").isEmpty())

        // Play starts it again, with a new session; then the event stops that one.
        music.play()
        settle()
        assertEquals(2, starts().size)
        assertNull(music.nowPlaying.value?.error)
        events.emit(ServerEvent.SessionStopped(sessionId = DIRECT_SESSION, byAdmin = true))
        runCurrent()
        assertEquals(MusicError.Stopped, music.nowPlaying.value?.error)
        assertEquals(2, starts().size)
    }

    @Test
    fun musicObeysEveryCommandOfTheRemote() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        assertEquals(MusicPlayback.CONTROLS, starts().single().controls)
        output.startPlaying()
        output.position = 20_000

        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Pause))
        runCurrent()
        assertFalse(output.playWhenReady)
        assertEquals(ProgressState.Paused, reports().last().state)

        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Play))
        runCurrent()
        assertTrue(output.playWhenReady)
        assertEquals(ProgressState.Playing, reports().last().state)

        // A seek stays within the track, a skip goes from where it is; each is reported straight away.
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Seek, positionMs = 400_000))
        runCurrent()
        assertEquals(180_000L, output.seeks.last())
        assertEquals(180_000L, reports().last().positionMs)
        output.position = 60_000
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Skip, offsetMs = -10_000))
        runCurrent()
        assertEquals(50_000L, output.seeks.last())
        assertEquals(50_000L, reports().last().positionMs)
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Skip, offsetMs = -600_000))
        runCurrent()
        assertEquals(0L, output.seeks.last())

        // Previous: more than 3 s in, the start of the same track.
        output.position = 30_000
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Previous))
        runCurrent()
        assertEquals(0L, output.seeks.last())
        assertEquals(0L, reports().last().positionMs)
        assertEquals(1, starts().size)

        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Next))
        settle()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        // Previous at the start of a track goes to the one before.
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Previous))
        settle()
        assertEquals(listOf(1L, 2L, 1L), starts().map { it.itemId })
    }

    @Test
    fun playAndPauseThatChangeNothingAreSaidAgainSoARemoteALittleBehindSettles() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        val before = reports().size
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Play))
        runCurrent()
        assertTrue(output.playWhenReady)
        assertEquals(before + 1, reports().size)
        assertEquals(ProgressState.Playing, reports().last().state)

        music.pause()
        runCurrent()
        val paused = reports().size
        events.emit(ServerEvent.PlayerCommand(DIRECT_SESSION, Control.Pause))
        runCurrent()
        assertFalse(output.playWhenReady)
        assertEquals(paused + 1, reports().size)
        assertEquals(ProgressState.Paused, reports().last().state)
    }

    @Test
    fun anotherSessionsCommandsChangeNothing() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        val count = reports().size
        events.emit(ServerEvent.PlayerCommand("someone-else", Control.Pause))
        events.emit(ServerEvent.PlayerCommand("someone-else", Control.Next))
        settle()
        assertTrue(output.playWhenReady)
        assertEquals(1, starts().size)
        assertEquals(count, reports().size)
        assertTrue(music.nowPlaying.value!!.playing)
    }

    @Test
    fun theEventStreamIsHeldWhileMusicIsUnderWayBetweenTracksToo() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        assertEquals(true, held.last())
        output.end()
        settle()
        // The next track's session starts: never let go in between.
        assertTrue(held.all { it })
        music.pauseForVideo()
        assertEquals(false, held.last())
        music.play()
        settle()
        assertEquals(true, held.last())
        music.stop()
        assertEquals(false, held.last())
    }

    @Test
    fun musicPausedForAWhileLetsTheEventStreamGoUntilItPlaysAgain() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        music.pause()
        runCurrent()
        advanceTimeBy(MusicPlayback.PAUSED_HOLD_MS - 1_000)
        runCurrent()
        assertEquals(true, held.last())
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals(false, held.last())
        // The session is kept all the same: the paused reports go on.
        val count = reports().size
        advanceTimeBy(MusicPlayback.PAUSED_EVERY_MS)
        runCurrent()
        assertEquals(count + 1, reports().size)

        music.play()
        runCurrent()
        assertEquals(true, held.last())
        // Paused again, the wait starts over.
        music.pause()
        advanceTimeBy(MusicPlayback.PAUSED_HOLD_MS / 2)
        music.play()
        advanceTimeBy(MusicPlayback.PAUSED_HOLD_MS)
        runCurrent()
        assertEquals(true, held.last())
    }

    @Test
    fun theRemoteIsToldWhichTracksSessionPlaysHere() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        assertEquals(DIRECT_SESSION, here.last())
        music.stop()
        assertNull(here.last())
    }

    @Test
    fun theServerOutOfReachShowsAsOffline() = runTest {
        api.fail("startPlayback", OfflineException(IOException("refused")))
        val music = music()
        music.play(album)
        settle()
        assertEquals(MusicError.Offline, music.nowPlaying.value?.error)
        assertTrue(output.loaded.isEmpty())
    }

    @Test
    fun stoppingEndsTheSessionAndForgetsTheQueue() = runTest {
        val music = music()
        var stopped = false
        music.onStopped = { stopped = true }
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 7_000
        music.stop()
        settle()
        assertNull(music.nowPlaying.value)
        assertTrue(music.queueState.value.tracks.isEmpty())
        assertTrue(output.released)
        assertTrue(stopped)
        assertEquals(ProgressState.Stopped, reports().last().state)
        assertEquals(1, api.calls("stopPlayback").size)
    }

    @Test
    fun shufflingKeepsTheTrackPlaying() = runTest {
        val music = music()
        music.play((1..10L).map { track(it) }, startIndex = 4)
        runCurrent()
        music.setShuffle(true)
        val queue = music.queueState.value
        assertTrue(queue.shuffle)
        assertEquals(5L, queue.current?.id)
        assertEquals(1, starts().size)
    }

    @Test
    fun repeatingTheQueuePlaysItAgainFromItsStartAndNextAndPreviousGoRoundItsEnds() = runTest {
        val music = music()
        music.play(album, startIndex = 2)
        runCurrent()
        music.setRepeat(MusicRepeat.All)
        assertEquals(MusicRepeat.All, music.queueState.value.repeat)
        // The last track has a next one now: the first.
        assertTrue(music.nowPlaying.value!!.hasNext)
        output.startPlaying()
        output.end()
        settle()
        assertEquals(listOf(3L, 1L), starts().map { it.itemId })
        assertFalse(music.nowPlaying.value!!.ended)
        assertEquals(0, music.nowPlaying.value?.index)

        // Previous on the first track, just started, is the last; Next there, the first again.
        music.previous()
        settle()
        music.next()
        settle()
        assertEquals(listOf(3L, 1L, 3L, 1L), starts().map { it.itemId })
    }

    @Test
    fun repeatingTheTrackPlaysItAgainWithASessionOfItsOwnAndNextStillMovesOn() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        music.setRepeat(MusicRepeat.One)
        output.startPlaying()
        output.position = 180_000
        output.end()
        settle()
        // The same track, from its start, in a new session: the one before ended, as any track's does.
        assertEquals(listOf(1L, 1L), starts().map { it.itemId })
        assertEquals(1, api.calls("stopPlayback").size)
        assertEquals(0L, output.startPositions.last())
        assertEquals(0, music.nowPlaying.value?.index)

        music.next()
        settle()
        assertEquals(listOf(1L, 1L, 2L), starts().map { it.itemId })
    }

    @Test
    fun repeatIsForgottenWithTheQueueAndKeptAsAnotherAlbumPlays() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        music.setRepeat(MusicRepeat.All)
        music.play(album, startIndex = 1)
        runCurrent()
        assertEquals(MusicRepeat.All, music.nowPlaying.value?.repeat)

        music.stop()
        settle()
        music.play(album)
        runCurrent()
        assertEquals(MusicRepeat.Off, music.nowPlaying.value?.repeat)
    }

    @Test
    fun aBookPlaysThroughOnceWhateverRepeatedForTheMusicBeforeIt() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        music.setRepeat(MusicRepeat.One)
        // A book started while the music repeats its track: Now Playing has no Repeat for a book, to turn it off.
        music.play(book, startIndex = 1, startMs = 600_000)
        runCurrent()
        assertEquals(MusicRepeat.Off, music.queueState.value.repeat)
        assertEquals(MusicRepeat.Off, music.nowPlaying.value?.repeat)
        output.startPlaying()
        output.end()
        settle()
        // The part after it, not the same one again.
        assertEquals(listOf(1L, 12L, 13L), starts().map { it.itemId })

        // Asked to repeat or to shuffle while it plays, as a controller can: it does neither.
        music.setRepeat(MusicRepeat.All)
        music.setShuffle(true)
        assertEquals(MusicRepeat.Off, music.queueState.value.repeat)
        assertFalse(music.queueState.value.shuffle)
        assertEquals(listOf(11L, 12L, 13L), music.queueState.value.tracks.map { it.id })
        // Its last part ends it: the book doesn't start over.
        output.startPlaying()
        output.end()
        settle()
        assertTrue(music.nowPlaying.value!!.ended)
        assertEquals(3, starts().size)

        // Music after it doesn't repeat by itself: what repeated ended as the book started, as when music stops.
        music.play(album)
        runCurrent()
        assertEquals(MusicRepeat.Off, music.nowPlaying.value?.repeat)
    }

    @Test
    fun aBookKeptWithRepeatOnComesBackToPlayThroughOnce() = runTest {
        val music = music()
        // Kept as the queue repeated: it waits where it was all the same, and on its last part Next has nowhere to go.
        music.cue(SavedMusic(book, index = 2, positionMs = 60_000, repeat = MusicRepeat.All))
        assertEquals(MusicRepeat.Off, music.queueState.value.repeat)
        assertEquals(13L, music.queueState.value.current?.id)
        assertEquals(60_000L, music.position().positionMs)
        assertFalse(music.nowPlaying.value!!.hasNext)
    }

    @Test
    fun betweenTracksThePositionIsTheNextTracksStartNotWhereTheLastOneWas() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 120_000
        // The server is still asked for the next track: the output holds the last one, two minutes in.
        api.hold()
        music.next()
        runCurrent()
        assertEquals(0L, music.position().positionMs)
        assertEquals(0L, music.position().bufferedMs)
        assertEquals(180_000L, music.position().durationMs)

        // Previous pressed now goes back to the track left: the one coming hasn't played a second.
        music.previous()
        api.release()
        settle()
        assertEquals(0, music.nowPlaying.value?.index)
        assertEquals(1L, starts().last().itemId)
        assertEquals(0L, output.startPositions.last())
    }

    @Test
    fun aTrackThatFailedToStartPlaysFromItsStartNotFromWhereTheLastOneWas() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 120_000
        api.fail("startPlayback", OfflineException(IOException("refused")))
        music.next()
        settle()
        assertEquals(MusicError.Offline, music.nowPlaying.value?.error)

        api.reset()
        music.play()
        settle()
        val again = starts().single()
        assertEquals(2L, again.itemId)
        assertNull(again.startMs)
        assertEquals(0L, output.startPositions.last())
    }

    @Test
    fun whatWasPlayingIsBroughtBackWhereItWas() = runTest {
        val music = music()
        music.setRepeat(MusicRepeat.One)
        music.play(album, startIndex = 2, startMs = 61_000)
        runCurrent()
        val request = starts().single()
        assertEquals(3L, request.itemId)
        assertEquals(61_000L, request.startMs)
        assertEquals(61_000L, output.startPositions.single())
        assertTrue(output.wants)
        assertEquals(MusicRepeat.One, music.nowPlaying.value?.repeat)
    }

    @Test
    fun aSeekWhileATrackIsStillAskedForChangesNothingAndOneAskedForAtAPlaceStartsThere() = runTest {
        val music = music()
        // Sought as soon as it is asked to play, the server not having answered: the output doesn't hold the track
        // yet, and it starts at its start.
        music.play(album)
        music.seekTo(30_000)
        settle()
        assertEquals(listOf<Long?>(null), starts().map { it.startMs })
        assertEquals(listOf(0L), output.startPositions)
        assertEquals(emptyList<Long>(), output.seeks)
        assertEquals(0L, music.position().positionMs)

        // Asked for at the place, as a cast that says where its track starts asks: it starts there.
        music.play(album, startMs = 30_000)
        settle()
        assertEquals(30_000L, starts().last().startMs)
        assertEquals(30_000L, output.startPositions.last())
        assertEquals(emptyList<Long>(), output.seeks)
    }

    @Test
    fun aQueueMadeReadyWaitsWhereItWasAndPlayStartsItThere() = runTest {
        val music = music()
        music.cue(album, startIndex = 2, startMs = 61_000)
        settle()
        // Nothing is asked of the server and nothing sounds: it waits, paused, where it will start.
        assertEquals(emptyList<PlaybackRequest>(), starts())
        assertEquals(0, output.loaded.size)
        val waiting = music.nowPlaying.value!!
        assertEquals(3L, waiting.itemId)
        assertFalse(waiting.wantsPlay)
        assertFalse(waiting.loading)
        assertEquals(61_000L, music.position().positionMs)
        assertTrue(music.active)
        assertFalse(held.lastOrNull() ?: false)

        // Made ready again as it waits (the Assistant asks to prepare, then to play, for the same): it stays as it is.
        music.cue(album, startIndex = 2, startMs = 61_000)
        assertEquals(61_000L, music.position().positionMs)

        music.play()
        runCurrent()
        val request = starts().single()
        assertEquals(3L, request.itemId)
        assertEquals(61_000L, request.startMs)
        assertEquals(61_000L, output.startPositions.single())
        assertTrue(output.wants)
    }

    @Test
    fun theSameQueueAskedForAtAnotherPlaceWaitsThere() = runTest {
        val music = music()
        // Kept on the device at 61 s; then the car picks the book where the profile is now, at 5 s.
        music.cue(album, startIndex = 2, startMs = 61_000)
        music.cue(album, startIndex = 2, startMs = 5_000)
        assertEquals(5_000L, music.position().positionMs)
        assertTrue(music.nowPlaying.value!!.seeks > 0)
        music.play()
        runCurrent()
        assertEquals(5_000L, starts().single().startMs)
    }

    @Test
    fun aTrackTheQueueHasTwiceWaitsAtTheOnePicked() = runTest {
        val music = music()
        // A playlist with a track twice: the second of the two picked in a car, then the first, the queue the same.
        val twice = listOf(album[1], album[0], album[1], album[2])
        music.cue(twice, startIndex = 2)
        assertEquals(2, music.queueState.value.index)
        music.cue(twice, startIndex = 0)
        assertEquals(0, music.queueState.value.index)
        // Made ready, then asked to play (as a car asks): it plays from the one picked, and goes on from there.
        music.cue(twice, startIndex = 2)
        music.cue(twice, startIndex = 2)
        music.play()
        runCurrent()
        assertEquals(2L, starts().single().itemId)
        assertEquals(2, music.nowPlaying.value?.index)
        music.next()
        runCurrent()
        assertEquals(3L, starts().last().itemId)
    }

    @Test
    fun aTrackPlayedFromWhereItWaitedReadsAsThereWhileItLoads() = runTest {
        val music = music()
        music.cue(album, startIndex = 2, startMs = 61_000)
        music.play()
        // Asked for at 61 s and not yet loaded: there, not 0 (which would be kept as its place).
        assertEquals(61_000L, music.position().positionMs)
    }

    @Test
    fun aSuggestedQueueIsSuggestedUntilATrackOfItStarts() = runTest {
        val music = music()
        // The library's suggestion for a car with nothing kept: not what played last on this device.
        music.cue(album, startIndex = 1, suggested = true)
        assertTrue(music.suggested)
        music.play()
        runCurrent()
        assertFalse(music.suggested)

        // What was kept, cued again, was played here; and a queue stopped is suggested no more.
        music.cue(album.reversed(), suggested = true)
        music.stop()
        assertFalse(music.suggested)
        music.cue(album.reversed())
        assertFalse(music.suggested)
    }

    @Test
    fun anotherQueueIsNeverShownWithTheTrackBeforesPlace() = runTest {
        val music = music()
        music.play(album)
        runCurrent()
        output.startPlaying()
        output.position = 150_000
        output.stopTells = true
        // Read as the queue changes, there and then (what keeps it for Play does so on the main thread at once).
        val seen = mutableListOf<Pair<Long, Long>>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            music.queueState.collect { queue -> seen += queue.current!!.id to music.position().positionMs }
        }
        music.play(album.reversed())
        runCurrent()
        // The new queue's first track, at its start, never where the last track was as the output stopped it.
        assertEquals(listOf(3L to 0L), seen.drop(1).distinct())
    }

    @Test
    fun whatWasPlayingShuffledWaitsShuffledAsItWas() = runTest {
        val music = music()
        // As it played: 3, 1, 2, the album being 1, 2, 3.
        val saved = SavedMusic(listOf(album[2], album[0], album[1]), index = 1, positionMs = 30_000, repeat = MusicRepeat.All, given = listOf(2, 0, 1))
        music.cue(saved)
        settle()
        val queue = music.queueState.value
        assertTrue(queue.shuffle)
        assertEquals(listOf(3L, 1L, 2L), queue.tracks.map { it.id })
        assertEquals(1L, queue.current?.id)
        assertEquals(MusicRepeat.All, queue.repeat)
        assertEquals(30_000L, music.position().positionMs)
        assertEquals(emptyList<PlaybackRequest>(), starts())

        // Brought back again as it waits (the same kept queue, as a media key's Play asks for it): it stays as it is.
        music.cue(saved)
        assertEquals(30_000L, music.position().positionMs)

        music.setShuffle(false)
        assertEquals(listOf(1L, 2L, 3L), music.queueState.value.tracks.map { it.id })
        assertEquals(1L, music.queueState.value.current?.id)
    }

    @Test
    fun aBookKeptWaitsAtOnceWhileTheServerIsAskedWhereTheProfileIsInIt() = runTest {
        val music = music()
        val saved = SavedMusic(book, index = 0, positionMs = 60_000)
        // A server that never answers: the book waits as the device kept it from the start, for a car's Now Playing.
        val asking = backgroundScope.launch { music.cueBook(saved, { CompletableDeferred<MusicSelection?>().await() }) }
        runCurrent()
        assertTrue(asking.isActive)
        assertEquals(listOf(11L, 12L, 13L), music.queueState.value.tracks.map { it.id })
        assertEquals(11L, music.queueState.value.current?.id)
        assertEquals(60_000L, music.position().positionMs)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        assertEquals(emptyList<PlaybackRequest>(), starts())
    }

    @Test
    fun aBookKeptMovesToWhereTheServerHasItWhenThatIsElsewhere() = runTest {
        val music = music()
        val saved = SavedMusic(book, index = 0, positionMs = 60_000)
        // Heard elsewhere since: the next part, where it was left there.
        music.cueBook(saved, { MusicSelection(book, 1, startMs = 30_000) })
        assertEquals(12L, music.queueState.value.current?.id)
        assertEquals(30_000L, music.position().positionMs)

        // Further on in the same part: there. About where the device kept it: left as it is.
        val other = music()
        other.cueBook(saved, { MusicSelection(book, 0, startMs = 600_000) })
        assertEquals(11L, other.queueState.value.current?.id)
        assertEquals(600_000L, other.position().positionMs)
        val same = music()
        same.cueBook(saved, { MusicSelection(book, 0, startMs = 61_000) })
        assertEquals(60_000L, same.position().positionMs)
        assertEquals(0, same.nowPlaying.value?.seeks)
        assertEquals(emptyList<PlaybackRequest>(), starts())
    }

    @Test
    fun aBookKeptThatPlaysBeforeTheServerAnswersPlaysOnWhereItWas() = runTest {
        val music = music()
        val answer = CompletableDeferred<MusicSelection?>()
        backgroundScope.launch { music.cueBook(SavedMusic(book, index = 0, positionMs = 60_000), { answer.await() }) }
        runCurrent()
        music.play()
        runCurrent()
        answer.complete(MusicSelection(book, 2, startMs = 30_000))
        runCurrent()
        assertEquals(11L, music.queueState.value.current?.id)
        assertEquals(listOf(60_000L), starts().map { it.startMs })

        // Something else picked meanwhile, or the session gone: the same.
        val other = music()
        val late = CompletableDeferred<MusicSelection?>()
        backgroundScope.launch { other.cueBook(SavedMusic(book, index = 0, positionMs = 60_000), { late.await() }) { false } }
        runCurrent()
        late.complete(MusicSelection(book, 2, startMs = 30_000))
        runCurrent()
        assertEquals(11L, other.queueState.value.current?.id)
    }

    @Test
    fun aQueueThatWaitsStartsWhereItIsSoughtToAndNextPlaysTheNextTrack() = runTest {
        val music = music()
        music.cue(album, startIndex = 0, startMs = 5_000)
        music.seekTo(90_000)
        assertEquals(90_000L, music.position().positionMs)
        assertEquals(1, music.nowPlaying.value?.seeks)
        music.play()
        runCurrent()
        assertEquals(90_000L, starts().single().startMs)

        // Another queue made ready while this one plays takes its place, and plays nothing itself.
        output.startPlaying()
        music.cue(album.reversed(), startIndex = 1)
        settle()
        assertEquals(1, starts().size)
        assertEquals(2L, music.nowPlaying.value?.itemId)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        assertEquals(0L, music.position().positionMs)
        music.next()
        runCurrent()
        assertEquals(listOf(1L, 1L), starts().map { it.itemId })
        assertEquals(null, starts().last().startMs)
        assertTrue(output.wants)
    }

    @Test
    fun previousOnAQueueThatWaitsGoesToTheTracksStartAndWaitsOn() = runTest {
        val music = music()
        music.play(album, startIndex = 0)
        runCurrent()
        output.startPlaying()
        // Made ready over music that played: the queue waits all the same, nothing asked of the server.
        music.cue(album, startIndex = 1, startMs = 90_000)
        settle()
        music.previous()
        runCurrent()
        assertEquals(1, starts().size)
        assertEquals(0L, music.position().positionMs)
        assertEquals(2L, music.nowPlaying.value?.itemId)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        music.play()
        runCurrent()
        assertEquals(listOf(1L, 2L), starts().map { it.itemId })
        assertEquals(null, starts().last().startMs)
    }

    @Test
    fun aSeekFromAnywhereIsToldSoWhateverShowsThePositionReadsItAgainPausedToo() = runTest {
        val music = music()
        music.play(album, startIndex = 1)
        runCurrent()
        output.startPlaying()
        music.pause()
        val before = music.nowPlaying.value!!.seeks

        // A car's scrubber, the notification's or the remote's: paused, no reading of the position is due.
        music.seekTo(4_000)
        assertEquals(before + 1, music.nowPlaying.value!!.seeks)
        assertEquals(4_000L, music.position().positionMs)

        // Previous back to the track's start is a seek too.
        music.previous()
        assertEquals(before + 2, music.nowPlaying.value!!.seeks)
        assertEquals(0L, music.position().positionMs)
    }

    @Test
    fun playPauseShowsWhatItWillDoWhileATrackStartsAndThroughAPausedSeek() = runTest {
        val music = music()
        api.hold()
        music.play(album)
        runCurrent()
        // Starting: it will play, so the button is Pause; pressed, the track will wait.
        assertTrue(music.nowPlaying.value!!.wantsPlay)
        music.pause()
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        music.play()
        assertTrue(music.nowPlaying.value!!.wantsPlay)
        api.release()
        settle()
        output.startPlaying()
        assertTrue(music.nowPlaying.value!!.wantsPlay)

        music.pause()
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        // Sought while paused, the output loads there: still Play, not Pause, while it does and after.
        music.seekTo(60_000)
        output.buffer(true)
        assertTrue(music.nowPlaying.value!!.loading)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        output.buffer(false)
        assertFalse(music.nowPlaying.value!!.wantsPlay)
        // After the queue's end too: Play starts the last track again.
        music.play()
        output.startPlaying()
        music.jumpTo(2)
        settle()
        output.startPlaying()
        output.end()
        settle()
        assertFalse(music.nowPlaying.value!!.wantsPlay)
    }

    /** The next track's session, asked for ahead. */
    private fun nextInfo(id: String = "next", fileId: Long = 602) =
        PlaybackInfo(sessionId = id, method = PlaybackMethod.Direct, url = "/api/files/$fileId/stream", hls = false, fileId = fileId, durationMs = 180_000)

    private fun transcodeInfo() = PlaybackInfo(sessionId = "t1", method = PlaybackMethod.Transcode, url = "/api/playback/t1/index.m3u8", hls = true, fileId = 601, durationMs = 180_000)

    /** A book's three parts, an hour each. */
    private val book = (11..13L).map { track(it).copy(kind = ItemKind.Part, parentId = 70, durationMs = 3_600_000) }

    private fun track(id: Long) = ItemSummary(
        id = id,
        libraryId = 3,
        kind = ItemKind.Track,
        title = "Track $id",
        index = id.toInt(),
        parentId = 50,
        parentTitle = "Deep Water",
        grandparentId = 40,
        grandparentTitle = "Harbour Lights",
        durationMs = 180_000,
    )

    private companion object {
        /** The session of a direct play (fixtures/playback/info_direct.json). */
        const val DIRECT_SESSION = "0b6d5e9a2c4f4a7e8d1c3b5a7f9e2d4c"
    }

    /** An output whose sound the test plays, ends and fails. */
    private class FakeOutput : MusicOutput {
        val loaded = mutableListOf<EngineSource>()
        val startPositions = mutableListOf<Long>()
        val seeks = mutableListOf<Long>()
        var info: TrackInfo? = null
        var released = false
        var position = 0L
        private var listener: MusicOutput.Listener? = null

        /** Whether it plays once ready (playWhenReady). */
        var wants = false
            private set
        private var playing = false

        override fun load(source: EngineSource, startMs: Long, play: Boolean, info: TrackInfo) {
            loaded += source
            startPositions += startMs
            this.info = info
            position = startMs
            wants = play
        }

        fun startPlaying() {
            playing = true
            listener?.onPlayingChanged(true)
        }

        /** Whether it takes the next track ahead, as the app's output does. */
        var takes = false
        var next: EngineSource? = null
        var nextInfo: TrackInfo? = null

        override val takesNext: Boolean get() = takes

        override fun setNext(source: EngineSource?, info: TrackInfo?) {
            next = source
            nextInfo = info.takeIf { source != null }
        }

        /** The track ends and the one put after it plays on, as ExoPlayer goes on to its next item. */
        fun goOn() {
            checkNotNull(next)
            info = nextInfo
            next = null
            nextInfo = null
            position = 0
            listener?.onNext()
        }

        fun buffer() {
            listener?.onBuffering(true)
        }

        fun end() {
            playing = false
            listener?.onPlayingChanged(false)
            listener?.onEnded()
        }

        fun fail(error: OutputError) {
            playing = false
            listener?.onPlayingChanged(false)
            listener?.onError(error)
        }

        /** Waits for data, or has it again, as after a seek. */
        fun buffer(waiting: Boolean) {
            listener?.onBuffering(waiting)
        }

        override fun play() {
            wants = true
            listener?.onPlayWhenReadyChanged(true)
        }

        override fun pause() {
            wants = false
            listener?.onPlayWhenReadyChanged(false)
            if (playing) {
                playing = false
                listener?.onPlayingChanged(false)
            }
        }

        override fun seekTo(positionMs: Long) {
            seeks += positionMs
            position = positionMs
        }

        var playsAt = 1f

        override fun setSpeed(speed: Float) {
            playsAt = speed
        }

        /** Whether [stop] tells the music it no longer plays, there and then, as ExoPlayer's listeners are. */
        var stopTells = false

        override fun stop() {
            val was = playing
            playing = false
            if (was && stopTells) listener?.onPlayingChanged(false)
        }

        override fun release() {
            released = true
        }

        override val positionMs: Long get() = position
        override val durationMs: Long get() = 180_000
        override val bufferedMs: Long get() = position
        override val playWhenReady: Boolean get() = wants

        override fun setListener(listener: MusicOutput.Listener?) {
            this.listener = listener
        }
    }
}
