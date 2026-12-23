package app.pley.android.ui.tv.livetv

import android.os.Bundle
import android.view.KeyEvent as AndroidKeyEvent
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyPress
import androidx.test.core.app.ApplicationProvider
import app.pley.android.testing.data.FakeLiveTv
import app.pley.android.ui.tv.shell.TvTestApplication
import app.pley.android.ui.tv.shell.TvTestGraph
import app.pley.android.ui.tv.shell.leave
import app.pley.android.ui.tv.shell.signIn
import app.pley.android.ui.tv.shell.startAgain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config

/** The TV's live player's window over its life: left and come back to, made anew, and brought back by the system after it ended the app. */
@RunWith(RobolectricTestRunner::class)
@Config(application = TvTestApplication::class, qualifiers = "w960dp-h540dp-land-television-xhdpi")
class TvLivePlayerActivityTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val app = ApplicationProvider.getApplicationContext<TvTestApplication>()
    private val graph = app.screensGraph as TvTestGraph
    private lateinit var live: FakeLiveTv
    private lateinit var window: ActivityController<TvLivePlayerActivity>

    @After
    fun close() {
        window.close()
    }

    private fun startAgain() {
        live = FakeLiveTv()
        graph.live = live
        graph.startAgain()
    }

    /** Channel 1 opened from the guide. */
    private fun watch() {
        startAgain()
        window = Robolectric.buildActivity(TvLivePlayerActivity::class.java, TvLivePlayerActivity.intent(app, channelId = 1, category = "all")).setup()
        compose.waitForIdle()
        assertEquals(listOf(1L), watched)
    }

    /** The window made again from [saved], in the run of the app going on. */
    private fun makeAnew(saved: Bundle) {
        val intent = window.get().intent
        window.destroy()
        window = Robolectric.buildActivity(TvLivePlayerActivity::class.java, intent).setup(saved)
        compose.waitForIdle()
    }

    /** The system ended the app while the window was away, and makes it again as it was. */
    private fun comeBackAfterTheAppEnded() {
        val saved = window.leave()
        startAgain()
        makeAnew(saved)
    }

    /** The channels this run of the app asked the server for, in order. */
    private val watched get() = live.sent.filter { it.startsWith("watch ") }.map { it.split(" ")[1].toLong() }

    private val left get() = window.get().isFinishing

    /** Waits for [condition], letting the main thread run what other threads hand it (the sign-in once it is read). */
    private fun waitUntil(condition: () -> Boolean) = compose.waitUntil(10_000L) {
        compose.waitForIdle()
        condition()
    }

    @Test
    fun aChannelPlaysOnAfterTheAppEndedOnceTheSignInIsRead() {
        watch()
        comeBackAfterTheAppEnded()
        assertEquals(emptyList<Long>(), watched)
        assertFalse(left)
        graph.signIn(app, hasPin = false)
        waitUntil { watched.isNotEmpty() }
        assertEquals(listOf(1L), watched)
        assertFalse(left)
    }

    @Test
    fun aChannelNeverPlaysOnPastAPin() {
        watch()
        comeBackAfterTheAppEnded()
        graph.signIn(app, hasPin = true)
        waitUntil { left }
        window.pause().stop()
        assertEquals(emptyList<String>(), live.sent)
    }

    @Test
    fun leftAgainWhileItWaitsItKeepsItsChannel() {
        watch()
        compose.onRoot().performKeyPress(KeyEvent(AndroidKeyEvent(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_CHANNEL_UP)))
        waitUntil { watched.size == 2 }
        val channel = watched.last()
        comeBackAfterTheAppEnded()
        makeAnew(window.leave())
        assertEquals(emptyList<Long>(), watched)
        graph.signIn(app, hasPin = false)
        waitUntil { watched.isNotEmpty() }
        assertEquals(listOf(channel), watched)
    }

    @Test
    fun backFromHomeItTunesAgainAtOnceEvenWithAPin() {
        watch()
        graph.signIn(app, hasPin = true)
        window.leave()
        assertEquals("leave live-1", live.sent.last())
        window.restart().start().resume()
        compose.waitForIdle()
        assertEquals(listOf(1L, 1L), watched)
        assertFalse(left)
    }

    @Test
    fun madeAnewInTheSameRunItGoesOnPlayingEvenWithAPin() {
        watch()
        graph.signIn(app, hasPin = true)
        window.recreate()
        compose.waitForIdle()
        assertEquals(listOf(1L), watched)
        assertFalse(live.sent.any { it.startsWith("leave") } || left)
    }
}
