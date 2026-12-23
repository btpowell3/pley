package app.pley.android.ui.tv.player

import android.os.Bundle
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.core.app.ApplicationProvider
import app.pley.android.player.PlayRequest
import app.pley.android.player.PlayerPhase
import app.pley.android.player.PlayerUiState
import app.pley.android.testing.player.session.FakePlaybackController
import app.pley.android.testing.player.session.FakePlaybackServices
import app.pley.android.ui.tv.shell.TvTestApplication
import app.pley.android.ui.tv.shell.TvTestGraph
import app.pley.android.ui.tv.shell.leave
import app.pley.android.ui.tv.shell.signIn
import app.pley.android.ui.tv.shell.startAgain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config

/** The TV player's window over its life: left and come back to, made anew, and brought back by the system after it ended the app. */
@RunWith(RobolectricTestRunner::class)
@Config(application = TvTestApplication::class, qualifiers = "w960dp-h540dp-land-television-xhdpi")
class TvPlayerActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val app = ApplicationProvider.getApplicationContext<TvTestApplication>()
    private val graph = app.screensGraph as TvTestGraph

    /** The playbacks of this run of the app, in order. */
    private val playbacks = mutableListOf<FakePlaybackController>()
    private lateinit var services: FakePlaybackServices
    private lateinit var window: ActivityController<TvPlayerActivity>

    @After
    fun close() {
        window.close()
    }

    private fun startAgain() {
        playbacks.clear()
        services = FakePlaybackServices { request ->
            val state = PlayerUiState(phase = PlayerPhase.Playing, itemId = request.itemId, positionMs = request.startMs ?: 0, durationMs = 90_000)
            FakePlaybackController(state).also { playbacks += it }
        }
        graph.startAgain(services)
    }

    /** A video opened in the app, as its Play does, and now 42 s in. */
    private fun play(phase: PlayerPhase = PlayerPhase.Playing) {
        startAgain()
        window = Robolectric.buildActivity(TvPlayerActivity::class.java, TvPlayerActivity.intent(app, services.prepare(PlayRequest(itemId = 7)))).setup()
        playbacks.single().update { it.copy(phase = phase, positionMs = 42_000) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PLAYER).assertExists()
    }

    /** The window made again from [saved], in the run of the app going on. */
    private fun makeAnew(saved: Bundle) {
        val intent = window.get().intent
        window.destroy()
        window = Robolectric.buildActivity(TvPlayerActivity::class.java, intent).setup(saved)
        compose.waitForIdle()
    }

    /** The system ended the app while the window was away, and makes it again as it was. */
    private fun comeBackAfterTheAppEnded() {
        val saved = window.leave()
        startAgain()
        makeAnew(saved)
    }

    /** Waits for [condition], letting the main thread run what other threads hand it (the sign-in once it is read). */
    private fun waitUntil(condition: () -> Boolean) = compose.waitUntil(10_000L) {
        compose.waitForIdle()
        condition()
    }

    private val left get() = window.get().isFinishing

    private fun assertPlaysOn() {
        waitUntil { playbacks.isNotEmpty() }
        val request = services.requests.single()
        assertEquals(7L to 42_000L, request.itemId to request.startMs)
        compose.onNodeWithTag(TAG_PLAYER).assertExists()
        assertFalse(left)
    }

    @Test
    fun aVideoPlaysOnAfterTheAppEndedOnceTheSignInIsRead() {
        play()
        comeBackAfterTheAppEnded()
        // Asked before the sign-in is read, the playback would say to sign in.
        assertTrue(services.requests.isEmpty() && !left)
        graph.signIn(app, hasPin = false)
        assertPlaysOn()
        assertTrue(playbacks.single().calls("pause").isEmpty())
    }

    @Test
    fun aVideoLeftPausedStaysPaused() {
        play(PlayerPhase.Paused)
        comeBackAfterTheAppEnded()
        graph.signIn(app, hasPin = false)
        assertPlaysOn()
        assertEquals(1, playbacks.single().calls("pause").size)
    }

    @Test
    fun aVideoLeftPausedStaysPausedWhenLeftAgainAsItComesBack() {
        play(PlayerPhase.Paused)
        comeBackAfterTheAppEnded()
        // Home at once: the window pauses with nothing in it yet, and the video is back before it stops.
        window.pause()
        graph.signIn(app, hasPin = false)
        waitUntil { playbacks.isNotEmpty() }
        window.stop()
        window.restart().start().resume()
        waitUntil { playbacks.size == 2 }
        assertEquals(1, playbacks.last().calls("pause").size)
    }

    @Test
    fun anAppThatTakesTheSoundAsItOpensDoesNotLeaveItPaused() {
        play()
        window.pause()
        // The app opened from here plays now: the sound goes to it before this window is gone.
        playbacks.single().update { it.copy(phase = PlayerPhase.Paused) }
        window.stop()
        window.restart().start().resume()
        assertEquals(2, playbacks.size)
        assertTrue(playbacks.last().calls("pause").isEmpty())
    }

    @Test
    fun aVideoNeverPlaysOnPastAPin() {
        play()
        comeBackAfterTheAppEnded()
        graph.signIn(app, hasPin = true)
        waitUntil { left }
        assertTrue(services.requests.isEmpty())
        compose.onNodeWithTag(TAG_PLAYER).assertDoesNotExist()
    }

    @Test
    fun leftAgainWhileItWaitsItKeepsItsPlace() {
        play()
        comeBackAfterTheAppEnded()
        makeAnew(window.leave())
        assertTrue(services.requests.isEmpty() && !left)
        graph.signIn(app, hasPin = false)
        assertPlaysOn()
    }

    @Test
    fun leftAgainWhileItWaitsItStillNeverGoesPastAPin() {
        play()
        comeBackAfterTheAppEnded()
        makeAnew(window.leave())
        graph.signIn(app, hasPin = true)
        waitUntil { left }
        assertTrue(services.requests.isEmpty())
    }

    @Test
    fun backFromHomeItPlaysOnAtOnceEvenWithAPin() {
        play()
        graph.signIn(app, hasPin = true)
        window.leave()
        assertEquals(1, playbacks.single().calls("close").size)
        window.restart().start().resume()
        // In the same step: nothing is waited for.
        assertEquals(listOf(7L to null, 7L to 42_000L), services.requests.map { it.itemId to it.startMs })
        assertFalse(left)
    }

    @Test
    fun madeAnewInTheSameRunItGoesOnPlayingEvenWithAPin() {
        play()
        graph.signIn(app, hasPin = true)
        window.recreate()
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PLAYER).assertExists()
        assertEquals(1, services.requests.size)
        assertTrue(playbacks.single().calls("close").isEmpty())
        assertFalse(left)
    }
}
