package app.pley.android.ui.tv.player

import android.graphics.Bitmap
import android.os.SystemClock
import android.view.KeyEvent as AndroidKeyEvent
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performKeyPress
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.pressKey
import app.pley.android.model.Marker
import app.pley.android.model.MarkerKind
import app.pley.android.model.MarkerSource
import app.pley.android.player.ChapterMark
import app.pley.android.player.PlayerPhase
import app.pley.android.player.PlayerUiState
import app.pley.android.player.QualityChoice
import app.pley.android.player.TrackChoice
import app.pley.android.player.UpNextUi
import app.pley.android.player.engine.TAG_VIDEO_SHUTTER
import app.pley.android.player.subtitles.CaptionLook
import app.pley.android.testing.player.engine.FakePlayerEngine
import app.pley.android.testing.player.session.FakePlaybackController
import app.pley.android.ui.tv.kit.KeyRepeatGate
import app.pley.android.ui.tv.theme.TvTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.math.roundToInt

/**
 * The TV player with the remote's keys: Center, Left and Right with the
 * controls hidden, held keys scrubbing and seeking once, Up and Down
 * showing the controls, Back walking out, Skip and Up Next taking focus,
 * the media keys, the panels, the refresh-rate switch and errors.
 */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w960dp-h540dp-xhdpi")
@OptIn(ExperimentalTestApi::class)
class TvPlayerScreenTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private var exits = 0

    /** An episode 10 minutes in, an hour long, with subtitles, two audio tracks and chapters. */
    private fun playing(change: (PlayerUiState) -> PlayerUiState = { it }) = FakePlaybackController(
        change(
            PlayerUiState(
                phase = PlayerPhase.Playing,
                itemId = 20_001,
                title = "Fixture Show",
                subtitle = "S1 E1 — Pilot",
                positionMs = 600_000,
                durationMs = 3_600_000,
                bufferedMs = 660_000,
                audio = listOf(TrackChoice(1, "English (AAC Stereo)", true), TrackChoice(2, "French (EAC3 5.1)", false)),
                subtitles = listOf(TrackChoice(null, "Off", true), TrackChoice(3, "English (SRT)", false)),
                chapters = listOf(
                    ChapterMark("Opening", 0, 300_000, null),
                    ChapterMark("The Records", 300_000, 1_800_000, null),
                    ChapterMark("Credits", 1_800_000, 3_600_000, null),
                ),
            ),
        ),
    )

    private fun show(controller: FakePlaybackController) {
        compose.setContent {
            TvTheme {
                TvPlayerScreen(controller, onExit = { exits++ }, now = { 0L })
            }
        }
        compose.waitForIdle()
    }

    private fun press(key: Key, times: Int = 1) {
        repeat(times) {
            compose.onRoot().performKeyInput { pressKey(key) }
            compose.waitForIdle()
        }
    }

    /** Sends one native key event, as a remote's held key does (repeats included). */
    private fun send(action: Int, code: Int, repeat: Int, at: Long) {
        compose.onRoot().performKeyPress(KeyEvent(AndroidKeyEvent(at, at, action, code, repeat)))
        compose.waitForIdle()
    }

    private fun back() {
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
    }

    private fun focusedOn(tag: String) = compose.onNodeWithTag(tag, useUnmergedTree = true).assertIsFocused()

    /** Down shows the controls on Play/Pause; Right goes on past Next to Subtitles (then Audio, Info). */
    private fun toSubtitles() {
        press(Key.DirectionDown)
        focusedOn(TAG_PLAY_PAUSE)
        press(Key.DirectionRight, times = 2)
        focusedOn(TAG_SUBTITLES)
    }

    @Test
    fun `Previous, Play or Pause and Next have no name under them, and the other buttons do`() {
        show(playing())
        press(Key.DirectionDown)
        // Still named for a screen reader.
        compose.onNodeWithTag(TAG_PLAY_PAUSE, useUnmergedTree = true).assertIsFocused().assert(hasContentDescription("Pause"))
        for (name in listOf("Previous", "Pause", "Next")) compose.onNodeWithText(name).assertDoesNotExist()
        compose.onNodeWithText("Subtitles").assertExists()
        compose.onNodeWithText("Info").assertExists()
    }

    @Test
    fun `Centre with the controls hidden shows them on the scrubber, where it pauses and plays`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionCenter)
        assertTrue("no pause out of sight of the controls", controller.calls.isEmpty())
        focusedOn(TAG_SCRUBBER)
        press(Key.DirectionCenter)
        assertEquals(listOf("pause"), controller.calls.map { it.name })
        controller.update { it.copy(phase = PlayerPhase.Paused) }
        compose.waitForIdle()
        press(Key.DirectionCenter)
        assertEquals("play", controller.calls.last().name)
    }

    @Test
    fun `Centre with the controls hidden goes to a fast forward on its way, and they stay hidden`() {
        val controller = playing()
        show(controller)
        press(Key.MediaFastForward)
        press(Key.DirectionCenter)
        assertEquals(listOf(630_000L), controller.calls("seekTo").map { it.args.single() })
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        assertEquals(1, controller.calls("seekTo").size)
    }

    @Test
    fun `Left shows the controls on the scrubber with the preview, and seeks 5 s after the last press, the controls going with it`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionLeft, times = 3)
        focusedOn(TAG_SCRUBBER)
        compose.onNodeWithTag(TAG_PREVIEW).assertExists()
        // The preview says where it goes: the badge is for the controls hidden.
        compose.onNodeWithTag(TAG_BADGE).assertDoesNotExist()
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        assertTrue("it waits for OK", controller.calls("seekTo").isEmpty())
        compose.onNodeWithTag(TAG_SCRUBBER).assertExists()
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS)
        compose.waitForIdle()
        assertEquals(listOf(570_000L), controller.calls("seekTo").map { it.args.single() })
        compose.onNodeWithTag(TAG_PREVIEW).assertDoesNotExist()
        // 5 s after the last key, as the seek lands, rather than 5 s after it.
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
    }

    @Test
    fun `Centre during or just after a seek goes there and plays on, instead of pausing`() {
        val controller = playing()
        show(controller)
        // A seek still to come is made now.
        press(Key.DirectionRight)
        press(Key.DirectionCenter)
        assertEquals(listOf("seekTo"), controller.calls.map { it.name })
        assertEquals(610_000L, controller.calls("seekTo").single().args.single())
        // A seek made a moment ago is confirmed, not paused.
        focusedOn(TAG_SCRUBBER)
        press(Key.MediaFastForward)
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        press(Key.DirectionCenter)
        assertEquals(listOf("seekTo", "seekTo"), controller.calls.map { it.name })
        // Long after the seek, Center pauses again.
        press(Key.MediaFastForward)
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + TvSeeker.CONFIRM_MS + 100)
        compose.waitForIdle()
        focusedOn(TAG_SCRUBBER)
        press(Key.DirectionCenter)
        assertEquals("pause", controller.calls.last().name)
    }

    @Test
    fun `with the controls hidden after a seek, Centre shows them rather than pausing`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionRight)
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        press(Key.DirectionCenter)
        focusedOn(TAG_SCRUBBER)
        assertEquals(listOf("seekTo"), controller.calls.map { it.name })
    }

    @Test
    fun `the Play-Pause button and the media key play and pause with a seek waiting, which still goes there`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionRight, times = 3)
        press(Key.DirectionDown)
        focusedOn(TAG_PLAY_PAUSE)
        press(Key.DirectionCenter)
        assertEquals(listOf("pause"), controller.calls.map { it.name })
        controller.update { it.copy(phase = PlayerPhase.Paused) }
        compose.waitForIdle()
        press(Key.MediaPlayPause)
        assertEquals(listOf("pause", "play"), controller.calls.map { it.name })
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertEquals(listOf(630_000L), controller.calls("seekTo").map { it.args.single() })
    }

    @Test
    fun `Play-Pause does nothing while the playback starts`() {
        val controller = playing { it.copy(phase = PlayerPhase.Preparing) }
        show(controller)
        press(Key.MediaPlayPause)
        press(Key.DirectionUp)
        focusedOn(TAG_SCRUBBER)
        press(Key.DirectionCenter)
        assertTrue(controller.calls.none { it.name == "play" || it.name == "pause" })
    }

    @Test
    fun `holding Right scrubs through the previews and, let go, waits for OK there`() {
        val controller = playing()
        show(controller)
        val start = SystemClock.uptimeMillis()
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start)
        for (i in 1..40) send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, i, start + 400 + i * 50L)
        // The scrubber shows with the preview, and nothing seeks while the key is held, not even after the presses' wait.
        compose.onNodeWithTag(TAG_PREVIEW).assertExists()
        focusedOn(TAG_SCRUBBER)
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertTrue(controller.calls("seekTo").isEmpty())
        // Let go: it waits for OK where it got to, the wait starting again.
        send(AndroidKeyEvent.ACTION_UP, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start + 2_500)
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS - 500)
        compose.waitForIdle()
        assertTrue(controller.calls("seekTo").isEmpty())
        compose.onNodeWithTag(TAG_PREVIEW).assertExists()
        press(Key.DirectionCenter)
        val seeks = controller.calls("seekTo").map { it.args.single() as Long }
        assertEquals(1, seeks.size)
        assertTrue("held 2 s goes past one step: ${seeks.single()}", seeks.single() > 610_000L + 30_000L)
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS)
        compose.waitForIdle()
        assertEquals(1, controller.calls("seekTo").size)
    }

    @Test
    fun `a hold let go while the player is busy still ends, and its seek goes by itself`() {
        val controller = playing()
        show(controller)
        val start = SystemClock.uptimeMillis()
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start)
        for (i in 1..10) send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, i, start + 400 + i * 50L)
        // The player turns busy under the hold (a display-mode switch, say), and the key is let go then.
        controller.update { it.copy(phase = PlayerPhase.Preparing) }
        compose.waitForIdle()
        send(AndroidKeyEvent.ACTION_UP, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start + 1_000)
        controller.update { it.copy(phase = PlayerPhase.Playing) }
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertEquals(1, controller.calls("seekTo").size)
    }

    @Test
    fun `Back lets a seek waiting go, and the controls stay`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionRight, times = 2)
        compose.onNodeWithTag(TAG_PREVIEW).assertExists()
        back()
        compose.onNodeWithTag(TAG_PREVIEW).assertDoesNotExist()
        focusedOn(TAG_SCRUBBER)
        compose.onNodeWithText("10:00").assertExists()
        assertEquals(0, exits)
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertTrue(controller.calls("seekTo").isEmpty())
    }

    @Test
    fun `Next and Previous take the place of a seek waiting`() {
        // A film with chapters: Next and Previous go by them.
        val controller = playing { it.copy(subtitle = null) }
        show(controller)
        press(Key.DirectionRight)
        press(Key.MediaNext)
        assertEquals(listOf(1_800_000L), controller.calls("seekTo").map { it.args.single() })
        press(Key.DirectionLeft, times = 3)
        press(Key.MediaPrevious)
        assertEquals(listOf(1_800_000L, 300_000L), controller.calls("seekTo").map { it.args.single() })
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertEquals("the seeks waiting went", 2, controller.calls("seekTo").size)
    }

    @Test
    fun `a screen reader's seek on the scrubber takes the place of a seek waiting`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionRight)
        compose.onNodeWithTag(TAG_SCRUBBER).performSemanticsAction(SemanticsActions.SetProgress) { it(0.5f) }
        compose.waitForIdle()
        assertEquals(listOf(1_800_000L), controller.calls("seekTo").map { it.args.single() })
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertEquals(1, controller.calls("seekTo").size)
    }

    @Test
    fun `the title shows for 4 s as each item begins, the next episode too`() {
        val controller = playing()
        show(controller)
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertExists()
        compose.onNodeWithText("S1 · E1 · Pilot").assertExists()
        compose.mainClock.advanceTimeBy(TvPlayerUi.BANNER_MS + 500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
        // The next episode: its title shows once it plays.
        controller.update { it.copy(phase = PlayerPhase.Preparing, itemId = 20_002, subtitle = "S1 E2 — Second") }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
        controller.update { it.copy(phase = PlayerPhase.Playing) }
        compose.waitForIdle()
        compose.onNodeWithText("S1 · E2 · Second").assertExists()
        compose.mainClock.advanceTimeBy(TvPlayerUi.BANNER_MS + 500)
        compose.waitForIdle()
        // Paused and playing again, the same item doesn't bring it back.
        controller.update { it.copy(phase = PlayerPhase.Paused) }
        compose.waitForIdle()
        controller.update { it.copy(phase = PlayerPhase.Playing) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
    }

    @Test
    fun `the controls take the title's place, and it doesn't show under them`() {
        val controller = playing()
        show(controller)
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertExists()
        press(Key.DirectionUp)
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
        // An item beginning with the controls up: they have its title already.
        controller.update { it.copy(itemId = 20_002, subtitle = "S1 E2 — Second") }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
    }

    @Test
    fun `the scrubber's times stand where a seek coming goes`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionUp)
        compose.onNodeWithText("10:00").assertExists()
        compose.onNodeWithText("−50:00").assertExists()
        press(Key.DirectionRight, times = 3)
        compose.onNodeWithText("−49:30").assertExists()
        compose.onNodeWithText("10:00").assertDoesNotExist()
        assertTrue(controller.calls("seekTo").isEmpty())
    }

    @Test
    fun `Up while a seek waits opens the chapters as cards, on the one it was going to, and OK goes there`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionRight)
        press(Key.DirectionUp)
        focusedOn(TAG_CHAPTER_STRIP)
        compose.onNodeWithTag(TAG_PREVIEW).assertDoesNotExist()
        compose.onNodeWithText("Opening").assertExists()
        compose.onNodeWithText("The Records").assertExists()
        // The seek went to 10:10, in The Records: the scrubber stands at its start.
        compose.onNodeWithText("−55:00").assertExists()
        // Right goes a card on, and no further than the last.
        press(Key.DirectionRight, times = 2)
        compose.onNodeWithText("−30:00").assertExists()
        press(Key.DirectionLeft)
        press(Key.DirectionRight)
        press(Key.DirectionCenter)
        assertEquals(listOf(1_800_000L), controller.calls("seekTo").map { it.args.single() })
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(TAG_SCRUBBER)
        // The seek that waited gave way to the cards.
        compose.mainClock.advanceTimeBy(TvSeeker.WAIT_MS + 100)
        compose.waitForIdle()
        assertEquals(1, controller.calls("seekTo").size)
    }

    @Test
    fun `the Chapters button opens the cards on the chapter playing, and Down or Back closes them onto it`() {
        val controller = playing()
        show(controller)
        // Play/Pause, Previous, then Speed and Chapters at the left.
        press(Key.DirectionDown)
        press(Key.DirectionLeft, times = 3)
        val button = tagOf(PlayerFocus.Chapters)
        focusedOn(button)
        press(Key.DirectionCenter)
        focusedOn(TAG_CHAPTER_STRIP)
        compose.onNodeWithText("−55:00").assertExists()
        // The controls stay while the cards show; the video plays on.
        compose.mainClock.advanceTimeBy(TvPlayerUi.HIDE_AFTER_MS + 1_000)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertExists()
        press(Key.DirectionDown)
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(button)
        press(Key.DirectionCenter)
        focusedOn(TAG_CHAPTER_STRIP)
        back()
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(button)
        compose.onNodeWithTag(TAG_PANEL).assertDoesNotExist()
        assertTrue(controller.calls("seekTo").isEmpty())
        assertEquals(0, exits)
    }

    @Test
    fun `OK on a card opened from the Chapters button goes there, and the cards stay closed`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionDown)
        press(Key.DirectionLeft, times = 3)
        val button = tagOf(PlayerFocus.Chapters)
        press(Key.DirectionCenter)
        focusedOn(TAG_CHAPTER_STRIP)
        press(Key.DirectionRight)
        // A remote's OK: let go a moment after it went down, once the cards could have closed onto the button.
        val at = SystemClock.uptimeMillis()
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_CENTER, 0, at)
        assertTrue("nothing until OK is let go", controller.calls("seekTo").isEmpty())
        send(AndroidKeyEvent.ACTION_UP, AndroidKeyEvent.KEYCODE_DPAD_CENTER, 0, at + 120)
        assertEquals(listOf(1_800_000L), controller.calls("seekTo").map { it.args.single() })
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(button)
    }

    @Test
    fun `a media key's seek closes the cards, onto where they were opened from`() {
        val controller = playing { it.copy(subtitle = null) }
        show(controller)
        press(Key.DirectionDown)
        press(Key.DirectionLeft, times = 3)
        val button = tagOf(PlayerFocus.Chapters)
        press(Key.DirectionCenter)
        focusedOn(TAG_CHAPTER_STRIP)
        // Next goes to the next chapter: the cards go, rather than stand over the scrubber on the old one.
        press(Key.MediaNext)
        assertEquals(listOf(1_800_000L), controller.calls("seekTo").map { it.args.single() })
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(button)
        // Fast forward too: its seek shows on the scrubber, and goes as it settles.
        press(Key.DirectionCenter)
        focusedOn(TAG_CHAPTER_STRIP)
        press(Key.MediaFastForward)
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assertDoesNotExist()
        focusedOn(button)
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        assertEquals(listOf(1_800_000L, 630_000L), controller.calls("seekTo").map { it.args.single() })
    }

    @Test
    fun `the cards slide to keep the focused one at the gutter, and the last at the right safe edge`() {
        val parts = (0 until 10).map { ChapterMark("Part ${it + 1}", it * 360_000L, (it + 1) * 360_000L, null) }
        val controller = playing { it.copy(chapters = parts, positionMs = 0) }
        show(controller)
        press(Key.DirectionRight)
        press(Key.DirectionUp)
        fun left(name: String) = compose.onNodeWithText(name).getBoundsInRoot().left.value
        val gutter = app.pley.android.designsystem.PleyTv.Gutter.value
        assertEquals(gutter, left("Part 1"), 0.5f)
        assertEquals("14 dp apart", gutter + 240 + 14, left("Part 2"), 0.5f)
        press(Key.DirectionRight, times = 3)
        assertEquals(gutter, left("Part 4"), 0.5f)
        // The last card ends at the safe edge, 912, rather than the row running on past it.
        press(Key.DirectionRight, times = 6)
        assertEquals(960f - 48f - 240f, left("Part 10"), 0.5f)
    }

    @Test
    fun `a held Right moves the cards at the held-key pace, and their pictures wait until it comes up`() {
        val parts = (0 until 10).map { ChapterMark("Part ${it + 1}", it * 360_000L, (it + 1) * 360_000L, null) }
        val asked = mutableListOf<Long>()
        val controller = playing { it.copy(chapters = parts, positionMs = 0, hasThumbnails = true) }
        controller.thumbnails = { at ->
            asked += at
            null
        }
        show(controller)
        press(Key.DirectionRight)
        press(Key.DirectionUp)
        focusedOn(TAG_CHAPTER_STRIP)
        val start = SystemClock.uptimeMillis()
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start)
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assert(hasContentDescription("Part 2", substring = true))
        asked.clear()
        // Eight repeats, two to each held move: four moves.
        val gap = (KeyRepeatGate.MOVE_INTERVAL_MS + 1) / 2
        for (i in 1..8) send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, i, start + 400 + (i - 1) * gap)
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assert(hasContentDescription("Part 6", substring = true))
        assertTrue("no previews while held: $asked", asked.isEmpty())
        send(AndroidKeyEvent.ACTION_UP, AndroidKeyEvent.KEYCODE_DPAD_RIGHT, 0, start + 400 + 8 * gap)
        assertTrue("the previews are asked for where it came up", asked.isNotEmpty())
        compose.onNodeWithTag(TAG_CHAPTER_STRIP).assert(hasContentDescription("Part 6", substring = true))
    }

    @Test
    fun `a card shows the server's preview a moment into its chapter, asked for once the previews come`() {
        val asked = mutableListOf<Long>()
        val controller = playing()
        controller.thumbnails = { at ->
            asked += at
            Bitmap.createBitmap(32, 18, Bitmap.Config.ARGB_8888)
        }
        show(controller)
        press(Key.DirectionRight)
        press(Key.DirectionUp)
        focusedOn(TAG_CHAPTER_STRIP)
        assertTrue("no previews yet", asked.isEmpty())
        controller.update { it.copy(hasThumbnails = true) }
        compose.waitForIdle()
        assertEquals(setOf(2_000L, 302_000L, 1_802_000L), asked.toSet())
    }

    @Test
    fun `a seek's preview names its chapter, numbered when its title is only where it starts`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionUp)
        press(Key.DirectionRight)
        compose.onNodeWithText("Chapter 2 · The Records").assertExists()
        controller.update { s -> s.copy(chapters = s.chapters.map { if (it.startMs == 300_000L) it.copy(title = "00:05:00.000") else it }) }
        compose.waitForIdle()
        compose.onNodeWithText("Chapter 2").assertExists()
        compose.onNodeWithText("00:05:00.000", substring = true).assertDoesNotExist()
    }

    @Test
    @Config(qualifiers = "fr-w960dp-h540dp-xhdpi")
    fun `in French, a chapter that names itself, in French or in English, isn't named twice`() {
        val controller = playing { s ->
            s.copy(chapters = s.chapters.map { if (it.startMs == 300_000L) it.copy(title = "Chapitre 2") else it })
        }
        show(controller)
        press(Key.DirectionUp)
        press(Key.DirectionRight)
        compose.onNodeWithText("Chapitre 2").assertExists()
        compose.onNodeWithText("Chapitre 2 · Chapitre 2").assertDoesNotExist()
        controller.update { s -> s.copy(chapters = s.chapters.map { if (it.startMs == 300_000L) it.copy(title = "Chapter Two") else it }) }
        compose.waitForIdle()
        compose.onNodeWithText("Chapter Two").assertExists()
        controller.update { s -> s.copy(chapters = s.chapters.map { if (it.startMs == 300_000L) it.copy(title = "Les Archives") else it }) }
        compose.waitForIdle()
        compose.onNodeWithText("Chapitre 2 · Les Archives").assertExists()
    }

    @Test
    fun `Up shows the controls on the scrubber, Down on Play-Pause`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionUp)
        focusedOn(TAG_SCRUBBER)
        press(Key.DirectionDown)
        focusedOn(TAG_PLAY_PAUSE)
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        press(Key.DirectionDown)
        focusedOn(TAG_PLAY_PAUSE)
        assertTrue(controller.calls.isEmpty())
    }

    /** Media3's SubtitleViews on screen: text first, then pictures. */
    private fun subtitleViews(): List<View> {
        val found = mutableListOf<View>()
        fun walk(view: View) {
            if (view.javaClass.name == "androidx.media3.ui.SubtitleView") found += view
            if (view is ViewGroup) (0 until view.childCount).forEach { walk(view.getChildAt(it)) }
        }
        walk(compose.activity.window.decorView)
        return found
    }

    @Test
    fun `text subtitles stay inside the safe area, and glide above the controls while they show, at the same size`() {
        show(playing())
        val density = compose.activity.resources.displayMetrics.density
        fun px(dp: androidx.compose.ui.unit.Dp) = (dp.value * density).roundToInt()
        val (text, pictures) = subtitleViews()
        assertEquals(px(SUBTITLES_BOTTOM), text.paddingBottom)
        assertEquals(px(app.pley.android.designsystem.TvSafeArea.Vertical), text.paddingTop)
        assertEquals(px(app.pley.android.designsystem.TvSafeArea.Horizontal), text.paddingLeft)
        assertEquals(px(app.pley.android.designsystem.TvSafeArea.Horizontal), text.paddingRight)
        // Pictures (PGS) keep their frame's places over the whole screen.
        assertEquals(0, pictures.paddingBottom)
        val resting = compose.onNodeWithTag(TAG_SUBTITLES_TEXT).getBoundsInRoot().top
        press(Key.DirectionUp)
        compose.mainClock.advanceTimeBy(1_000)
        // Their lines stay as they were (the same padding), only drawn higher, by the controls' height.
        assertEquals(px(SUBTITLES_BOTTOM), subtitleViews().first().paddingBottom)
        val lifted = compose.onNodeWithTag(TAG_SUBTITLES_TEXT).getBoundsInRoot().top
        assertEquals((SUBTITLES_LIFTED - SUBTITLES_BOTTOM).value, (resting - lifted).value, 0.5f)
        assertTrue(SUBTITLES_LIFTED > app.pley.android.designsystem.PleyTv.CanvasHeight - TIMES_TOP)
    }

    @Test
    fun `Playback details show over the video while nothing else does, asking for the details`() {
        val controller = playing { it.copy(details = FakePlaybackController.everything().details) }
        compose.setContent {
            TvTheme {
                TvPlayerScreen(controller, onExit = { exits++ }, showDetails = true, now = { 0L })
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_DETAILS).assertExists()
        compose.onNodeWithText("Transcoding · CPU").assertExists()
        assertEquals(true, controller.calls("setDetailsOpen").last().args.single())
        press(Key.DirectionUp)
        compose.onNodeWithTag(TAG_DETAILS).assertDoesNotExist()
        assertEquals(false, controller.calls("setDetailsOpen").last().args.single())
    }

    @Test
    fun `the title gives Playback details its place as an item begins`() {
        val controller = playing { it.copy(details = FakePlaybackController.everything().details) }
        compose.setContent {
            TvTheme {
                TvPlayerScreen(controller, onExit = { exits++ }, showDetails = true, now = { 0L })
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_DETAILS).assertExists()
        compose.onNodeWithTag(TAG_TITLE_BANNER).assertDoesNotExist()
    }

    @Test
    fun `Style sits above the tracks, its rows step and save, and Back returns to it`() {
        val controller = playing { it.copy(subtitles = listOf(TrackChoice(null, "Off", false), TrackChoice(3, "English (SRT)", true)), subtitleStyled = true) }
        val chosen = mutableListOf<CaptionLook>()
        compose.setContent {
            TvTheme {
                TvPlayerScreen(controller, onExit = { exits++ }, onSubtitleStyle = { chosen += it }, now = { 0L })
            }
        }
        compose.waitForIdle()
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        // From English (SRT), the subtitles chosen: up past Off to Style, which says the size.
        press(Key.DirectionUp, times = 2)
        compose.onNodeWithTag(TAG_STYLE_ROW).assertIsFocused()
        compose.onNode(hasTestTag(TAG_STYLE_ROW) and hasText("Normal", substring = true)).assertExists()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_STYLE_PANEL).assertExists()
        focusedOn(TAG_STYLE_SIZE)
        // Right makes them larger, and the panel stays.
        press(Key.DirectionRight)
        assertEquals(listOf(CaptionLook(textFraction = 0.06f, custom = true)), chosen)
        compose.onNodeWithTag(TAG_STYLE_PANEL).assertExists()
        // Down to Brightness (Background, Font, Position between); Left at the first brightness goes no further.
        press(Key.DirectionDown, times = 4)
        focusedOn(TAG_STYLE_BRIGHTNESS)
        press(Key.DirectionLeft)
        assertEquals(1, chosen.size)
        // Right dims them, and OK moves on: each step builds on the last, before the settings answer.
        press(Key.DirectionRight)
        assertEquals(CaptionLook(textFraction = 0.06f, brightness = 0.85f, custom = true), chosen.last())
        press(Key.DirectionCenter)
        assertEquals(CaptionLook(textFraction = 0.06f, brightness = 0.7f, custom = true), chosen.last())
        // Two presses before the row is drawn again are two steps.
        compose.runOnUiThread {
            repeat(2) {
                for (action in listOf(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.ACTION_UP)) {
                    compose.activity.dispatchKeyEvent(AndroidKeyEvent(action, AndroidKeyEvent.KEYCODE_DPAD_LEFT))
                }
            }
        }
        compose.waitForIdle()
        assertEquals(CaptionLook(textFraction = 0.06f, custom = true), chosen.last())
        assertTrue(controller.calls("selectSubtitle").isEmpty())
        // Back: Subtitles again, on the Style row.
        back()
        compose.onNodeWithTag(TAG_STYLE_PANEL).assertDoesNotExist()
        compose.onNodeWithTag(TAG_STYLE_ROW).assertIsFocused()
    }

    @Test
    fun `Find subtitles ends the Subtitles panel only where the server can search`() {
        val controller = playing { it.copy(canFindSubtitles = true) }
        show(controller)
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithText("Find subtitles…").assertExists()
        controller.update { it.copy(canFindSubtitles = false) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        compose.onNodeWithText("Find subtitles…").assertDoesNotExist()
    }

    @Test
    fun `without subtitles or a search for them, there is no Subtitles button, and an open panel closes`() {
        val controller = playing { it.copy(method = "Direct play", subtitles = emptyList(), canFindSubtitles = true) }
        show(controller)
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        // The next title: still on its way it may have some, then it has none.
        controller.update { it.copy(itemId = 20_002, method = null, canFindSubtitles = false) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        controller.update { it.copy(method = "Direct play") }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertDoesNotExist()
        compose.onNodeWithTag(TAG_SUBTITLES).assertDoesNotExist()
        focusedOn(TAG_SCRUBBER)
    }

    @Test
    fun `the Subtitles panel has no Style while the subtitles are off or pictures`() {
        val controller = playing { it.copy(subtitles = it.subtitles + TrackChoice(4, "French (PGS)", false)) }
        compose.setContent {
            TvTheme {
                TvPlayerScreen(controller, onExit = { exits++ }, onSubtitleStyle = {}, now = { 0L })
            }
        }
        compose.waitForIdle()
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        compose.onNodeWithTag(TAG_STYLE_ROW).assertDoesNotExist()
        controller.update { it.copy(subtitles = it.subtitles.map { t -> t.copy(selected = t.index == 4L) }) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_STYLE_ROW).assertDoesNotExist()
        // Text: the style is there.
        controller.update { it.copy(subtitles = it.subtitles.map { t -> t.copy(selected = t.index == 3L) }, subtitleStyled = true) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_STYLE_ROW).assertExists()
        // Open, it goes back to Subtitles once the subtitles chosen are pictures.
        compose.onNodeWithTag(TAG_STYLE_ROW).performClick()
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_STYLE_PANEL).assertExists()
        controller.update { it.copy(subtitles = it.subtitles.map { t -> t.copy(selected = t.index == 4L) }, subtitleStyled = false) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_STYLE_PANEL).assertDoesNotExist()
        compose.onNodeWithText("French (PGS)").assertExists()
    }

    @Test
    fun `the Audio panel moves the sound in 50 ms steps above its tracks`() {
        val controller = playing()
        show(controller)
        toSubtitles()
        press(Key.DirectionRight)
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        // The track playing has focus; the delay is above it.
        press(Key.DirectionUp)
        compose.onNodeWithTag(TAG_AUDIO_DELAY).assertIsFocused()
        press(Key.DirectionRight)
        assertEquals(listOf<Any?>(50L), controller.calls("setAudioDelay").single().args)
        press(Key.DirectionLeft)
        assertEquals(listOf<Any?>(-50L), controller.calls("setAudioDelay").last().args)
    }

    @Test
    fun `Back closes the panel, then hides the controls, then leaves`() {
        val controller = playing()
        show(controller)
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertDoesNotExist()
        focusedOn(TAG_SUBTITLES)
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        assertEquals(0, exits)
        back()
        assertEquals(1, exits)
    }

    @Test
    fun `the subtitles panel ticks the current track and chooses another`() {
        val controller = playing()
        show(controller)
        toSubtitles()
        press(Key.DirectionCenter)
        compose.onNodeWithText("English (SRT)").assertExists()
        press(Key.DirectionDown)
        press(Key.DirectionCenter)
        assertEquals(listOf(3L), controller.calls("selectSubtitle").map { it.args.single() })
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertDoesNotExist()
        focusedOn(TAG_SUBTITLES)
    }

    @Test
    fun `Info asks for the playback's details while it is open`() {
        val controller = playing()
        show(controller)
        toSubtitles()
        press(Key.DirectionRight, times = 2)
        focusedOn(TAG_INFO)
        press(Key.DirectionCenter)
        assertEquals(true, controller.calls("setDetailsOpen").last().args.single())
        back()
        assertEquals(false, controller.calls("setDetailsOpen").last().args.single())
    }

    @Test
    fun `Info shows the playback's details as soon as they come, not a second later`() {
        val controller = playing()
        show(controller)
        toSubtitles()
        press(Key.DirectionRight, times = 2)
        press(Key.DirectionCenter)
        compose.onNodeWithText("Asking the server…").assertExists()
        controller.update { it.copy(details = FakePlaybackController.everything().details) }
        compose.mainClock.advanceTimeBy(100)
        compose.waitForIdle()
        compose.onNodeWithText("Asking the server…").assertDoesNotExist()
    }

    /** In an intro, Skip offered and showing by itself ([PlayerUiState.skipAlone]) as in its first 8 s. */
    private fun inIntro() = playing {
        it.copy(
            positionMs = 3_000,
            skipLabel = "Skip Intro",
            skipAlone = true,
            markers = listOf(Marker(1, MarkerKind.Intro, 2_000, 60_000, MarkerSource.Fingerprint)),
        )
    }

    /** Skip's first 8 s are over: [PlayerUiState.skipAlone] goes, and its fade with it. */
    private fun skipAloneEnds(controller: FakePlaybackController) {
        controller.update { it.copy(skipAlone = false) }
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
    }

    @Test
    fun `Skip takes focus while it shows by itself and Centre skips`() {
        val controller = inIntro()
        show(controller)
        focusedOn(TAG_SKIP)
        // Left and Right still seek; Center is Skip's.
        press(Key.DirectionCenter)
        assertEquals(listOf("skip"), controller.calls.map { it.name })
        controller.update { it.copy(skipLabel = null, positionMs = 61_000) }
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SKIP).assertDoesNotExist()
        // Skip gone, Center is the video's again: it shows the controls.
        press(Key.DirectionCenter)
        assertEquals(listOf("skip"), controller.calls.map { it.name })
        focusedOn(TAG_SCRUBBER)
    }

    @Test
    fun `after its first 8 s Skip hides, focus goes back to the video, and it comes back with the controls`() {
        val controller = inIntro()
        show(controller)
        focusedOn(TAG_SKIP)
        skipAloneEnds(controller)
        compose.onNodeWithTag(TAG_SKIP).assertDoesNotExist()
        // Center is the video's: it shows the controls, on the scrubber rather than on Skip, which is back with them.
        press(Key.DirectionCenter)
        assertTrue("nothing skipped by itself", controller.calls.isEmpty())
        focusedOn(TAG_SCRUBBER)
        compose.onNodeWithTag(TAG_SKIP).assertExists()
        // The controls hidden, Skip goes with them, and focus to the video: Center shows them again.
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SKIP).assertDoesNotExist()
        press(Key.DirectionCenter)
        assertTrue(controller.calls.isEmpty())
        focusedOn(TAG_SCRUBBER)
        // Up from the scrubber reaches Skip, and Center there skips.
        press(Key.DirectionUp)
        focusedOn(TAG_SKIP)
        press(Key.DirectionCenter)
        assertEquals(listOf("skip"), controller.calls.map { it.name })
    }

    @Test
    fun `the controls open on Skip during its first 8 s and give it focus back as they hide, on the scrubber after them`() {
        val controller = inIntro()
        show(controller)
        focusedOn(TAG_SKIP)
        press(Key.Menu)
        compose.onNodeWithTag(TAG_SCRUBBER).assertExists()
        focusedOn(TAG_SKIP)
        back()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        focusedOn(TAG_SKIP)

        // The 8 s over while the controls show: Skip stays with them, focused, and goes as they hide.
        press(Key.Menu)
        focusedOn(TAG_SKIP)
        skipAloneEnds(controller)
        focusedOn(TAG_SKIP)
        back()
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SKIP).assertDoesNotExist()
        press(Key.Menu)
        focusedOn(TAG_SCRUBBER)
        assertTrue(controller.calls.isEmpty())
    }

    @Test
    fun `Skip shown by itself again, on entering a marker again, takes focus again`() {
        val controller = inIntro()
        show(controller)
        skipAloneEnds(controller)
        compose.onNodeWithTag(TAG_SKIP).assertDoesNotExist()
        // Out of the intro, and back in: a fresh 8 s.
        controller.update { it.copy(skipLabel = null, positionMs = 61_000) }
        compose.waitForIdle()
        controller.update { it.copy(skipLabel = "Skip Intro", skipAlone = true, positionMs = 10_000) }
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        focusedOn(TAG_SKIP)
    }

    @Test
    fun `Up Next focuses Play now, which plays next, and Back cancels it`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionUp)
        controller.update { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 7)) }
        compose.waitForIdle()
        focusedOn(TAG_PLAY_NOW)
        compose.onNodeWithText("Up next · S1 · E2").assertExists()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        press(Key.DirectionCenter)
        assertEquals("playNext", controller.calls.last().name)
        back()
        assertEquals("cancelUpNext", controller.calls.last().name)
        assertEquals(0, exits)
    }

    @Test
    fun `Play now holds Up Next's countdown, as on phones, and keeps its width as the count shortens`() {
        val controller = playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 10)) }
        show(controller)
        compose.onNodeWithText("Play now (10)").assertExists()
        val wide = compose.onNodeWithTag(TAG_PLAY_NOW).getBoundsInRoot()
        controller.update { it.copy(upNextCard = it.upNextCard?.copy(secondsLeft = 9)) }
        compose.waitForIdle()
        compose.onNodeWithText("Play now (9)").assertExists()
        assertEquals(wide, compose.onNodeWithTag(TAG_PLAY_NOW).getBoundsInRoot())
        // No countdown (autoplay off): the words alone.
        controller.update { it.copy(upNextCard = it.upNextCard?.copy(secondsLeft = null)) }
        compose.waitForIdle()
        compose.onNodeWithText("Play now").assertExists()
    }

    @Test
    fun `with reduced motion Play now counts down as Next in 7`() {
        val controller = playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 7)) }
        compose.setContent {
            TvTheme(reducedMotion = true) {
                TvPlayerScreen(controller, onExit = { exits++ }, now = { 0L })
            }
        }
        compose.waitForIdle()
        compose.onNodeWithText("Next in 7").assertExists()
        compose.onNodeWithText("Play now (7)").assertDoesNotExist()
    }

    @Test
    fun `media keys work whatever shows`() {
        val controller = playing()
        show(controller)
        press(Key.MediaFastForward)
        compose.onNodeWithText("+30 s").assertExists()
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        assertEquals(listOf(630_000L), controller.calls("seekTo").map { it.args.single() })
        // Play/Pause plays or pauses, even straight after a seek: only OK confirms one.
        press(Key.MediaPlayPause)
        assertEquals("pause", controller.calls.last().name)
        // Next on an episode plays the next one; Previous goes to the chapter's start.
        press(Key.MediaNext)
        assertEquals("playNext", controller.calls.last().name)
        press(Key.MediaPrevious)
        assertEquals(listOf(630_000L, 300_000L), controller.calls("seekTo").map { it.args.single() })
    }

    @Test
    fun `CAPTIONS turns subtitles on and off, saying so`() {
        val controller = playing()
        show(controller)
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_CAPTIONS, 0, SystemClock.uptimeMillis())
        assertEquals(listOf(3L), controller.calls("selectSubtitle").map { it.args.single() })
        compose.onNodeWithText("Subtitles: English (SRT)").assertExists()
        controller.update { it.copy(subtitles = listOf(TrackChoice(null, "Off", false), TrackChoice(3, "English (SRT)", true))) }
        compose.waitForIdle()
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_CAPTIONS, 0, SystemClock.uptimeMillis())
        assertEquals(listOf(3L, null), controller.calls("selectSubtitle").map { it.args.single() })
        compose.onNodeWithText("Subtitles off").assertExists()
    }

    @Test
    fun `the audio key opens the Audio panel to choose in, changing nothing by itself`() {
        val controller = playing()
        show(controller)
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_MEDIA_AUDIO_TRACK, 0, SystemClock.uptimeMillis())
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        compose.onNodeWithText("French (EAC3 5.1)").assertExists()
        assertTrue(controller.calls("selectAudio").isEmpty())
        // Choosing there picks the track; the panel closes onto the Audio button.
        press(Key.DirectionDown)
        press(Key.DirectionCenter)
        assertEquals(listOf(2L), controller.calls("selectAudio").map { it.args.single() })
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_PANEL).assertDoesNotExist()
        compose.onNodeWithTag(TAG_SCRUBBER).assertExists()
    }

    @Test
    fun `the screen goes black with the ring while the TV matches its refresh rate, saying nothing`() {
        val controller = playing { it.copy(phase = PlayerPhase.Paused) }
        val engine = FakePlayerEngine()
        engine.update { it.copy(switchingDisplayMode = true, switchingToHz = 23.976f) }
        controller.engine = engine
        show(controller)
        compose.mainClock.advanceTimeBy(5_000)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SWITCHING).assertExists()
        compose.onNodeWithTag(TAG_BUFFERING).assertExists()
        compose.onNodeWithText("Matching refresh rate…", substring = true).assertDoesNotExist()
        compose.onNodeWithText("23.976", substring = true).assertDoesNotExist()
        engine.update { it.copy(switchingDisplayMode = false, switchingToHz = null) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SWITCHING).assertDoesNotExist()
    }

    @Test
    fun `the first picture fades in from black over 200 ms`() {
        val controller = playing()
        val engine = FakePlayerEngine()
        controller.engine = engine
        show(controller)
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertExists()
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { engine.player.renderFirstFrame() }
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(100)
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertExists()
        compose.mainClock.advanceTimeBy(200)
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertDoesNotExist()
    }

    @Test
    fun `with reduced motion the first picture shows at once`() {
        val controller = playing()
        val engine = FakePlayerEngine()
        controller.engine = engine
        compose.setContent {
            TvTheme(reducedMotion = true) {
                TvPlayerScreen(controller, onExit = { exits++ }, now = { 0L })
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertExists()
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { engine.player.renderFirstFrame() }
        compose.waitForIdle()
        // Well under the 200 ms fade, with room for the frames the picture's state takes to arrive.
        compose.mainClock.advanceTimeBy(100)
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertDoesNotExist()
    }

    @Test
    fun `a stream taking over keeps the last picture rather than black`() {
        val controller = playing { it.copy(handoff = true) }
        val engine = FakePlayerEngine()
        controller.engine = engine
        show(controller)
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertDoesNotExist()
        // Taken over, a picture still to come is awaited on black.
        controller.update { it.copy(handoff = false) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_VIDEO_SHUTTER).assertExists()
    }

    @Test
    fun `the ring says Reconnecting while the server is out of reach`() {
        val controller = playing { it.copy(phase = PlayerPhase.Buffering, reconnecting = true) }
        show(controller)
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_BUFFERING).assertExists()
        compose.onNodeWithText("Reconnecting…").assertExists()
        controller.update { it.copy(phase = PlayerPhase.Playing, reconnecting = false) }
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_RECONNECTING).assertDoesNotExist()
    }

    @Test
    fun `the top bar badges how it plays, and a transcode the player chose says why`() {
        val controller = playing { it.copy(method = "Transcoding") }
        show(controller)
        press(Key.DirectionUp)
        compose.onNodeWithText("Transcoding").assertExists()

        controller.update { it.copy(note = "The original didn't play smoothly on this device.", canPlayOriginal = true) }
        compose.waitForIdle()
        compose.onNodeWithText("The original didn't play smoothly on this device. Play original is in Quality.").assertExists()

        controller.update { it.copy(note = null, suggestLowerQuality = true) }
        compose.waitForIdle()
        compose.onNodeWithText("Choose one in Quality.", substring = true).assertExists()
    }

    @Test
    fun `an error offers Try again, focused, and Back`() {
        val controller = playing { it.copy(phase = PlayerPhase.Error("The server stopped answering.", canRetry = true)) }
        show(controller)
        compose.onNodeWithText("Can't play this item").assertExists()
        compose.onNodeWithText("The server stopped answering.").assertExists()
        press(Key.DirectionCenter)
        assertEquals("retry", controller.calls.last().name)
        back()
        assertEquals(1, exits)
    }

    @Test
    fun `while an error shows, the media keys and CAPTIONS do nothing, and Stop leaves`() {
        val controller = playing { it.copy(phase = PlayerPhase.Error("The server stopped answering.", canRetry = true)) }
        show(controller)
        press(Key.MediaFastForward)
        press(Key.MediaRewind)
        press(Key.MediaPlayPause)
        press(Key.MediaNext)
        press(Key.MediaPrevious)
        send(AndroidKeyEvent.ACTION_DOWN, AndroidKeyEvent.KEYCODE_CAPTIONS, 0, SystemClock.uptimeMillis())
        compose.mainClock.advanceTimeBy(TvSeeker.SETTLE_MS + 100)
        compose.waitForIdle()
        assertTrue("nothing under the error: ${controller.calls}", controller.calls.isEmpty())
        compose.onNodeWithText("Can't play this item").assertExists()
        assertEquals(0, exits)
        press(Key.MediaStop)
        assertEquals(1, exits)
    }

    @Test
    fun `the quality panel puts Automatic under Original, says why it is lower, and chooses with the D-pad`() {
        val controller = playing {
            it.copy(
                quality = "Automatic · 8 Mbps 1080p",
                note = "Lowered for your connection",
                qualities = listOf(
                    QualityChoice("original", "Original", "4K · 62 Mbps", false),
                    QualityChoice("auto", "Automatic", "Now 8 Mbps 1080p", true),
                    QualityChoice("30m", "30 Mbps 4K", null, false),
                    QualityChoice("15m", "15 Mbps 4K", null, false),
                    QualityChoice("20m", "20 Mbps 1080p", null, false),
                    QualityChoice("8m", "8 Mbps 1080p", null, false),
                ),
            )
        }
        show(controller)
        toSubtitles()
        press(Key.DirectionRight, times = 2)
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TAG_PANEL).assertExists()
        compose.onNodeWithText("Lowered for your connection").assertExists()
        // Focus starts on the choice, Automatic, saying what it plays.
        compose.onNode(isFocused()).assert(hasText("Automatic")).assert(hasText("Now 8 Mbps 1080p"))
        press(Key.DirectionUp)
        compose.onNode(isFocused()).assert(hasText("Original"))
        press(Key.DirectionDown, times = 3)
        compose.onNode(isFocused()).assert(hasText("15 Mbps 4K"))
        press(Key.DirectionCenter)
        assertEquals(listOf<Any?>("15m"), controller.calls("selectQuality").single().args)
    }

    @Test
    fun `the playback's notices show as a toast and are dismissed`() {
        val controller = playing { it.copy(notice = "This is the last episode") }
        show(controller)
        compose.onNodeWithText("This is the last episode").assertExists()
        assertTrue(controller.calls("dismissNotice").isNotEmpty())
        compose.mainClock.advanceTimeBy(TvPlayerUi.TOAST_MS + 100)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TOAST).assertDoesNotExist()
    }

    @Test
    fun `the remote's pause shows a short toast, never the controls`() {
        val controller = playing()
        show(controller)
        controller.update { it.copy(phase = PlayerPhase.Paused, pausedByRemote = true, remoteNotice = "Paused") }
        compose.waitForIdle()
        compose.onNodeWithText("Paused").assertExists()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
        assertTrue(controller.calls("dismissRemoteNotice").isNotEmpty())
        compose.mainClock.advanceTimeBy(TvPlayerUi.CAPTIONS_TOAST_MS + 100)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_TOAST).assertDoesNotExist()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()
    }

    @Test
    fun `the remote's pause keeps no controls that show, until a key here makes the pause the person's`() {
        val controller = playing()
        show(controller)
        press(Key.DirectionUp)
        focusedOn(TAG_SCRUBBER)
        controller.update { it.copy(phase = PlayerPhase.Paused, pausedByRemote = true) }
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(TvPlayerUi.HIDE_AFTER_MS + 1_000)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SCRUBBER).assertDoesNotExist()

        // A key brings them back, and paused, they stay, as for a pause of the person's own.
        press(Key.DirectionUp)
        focusedOn(TAG_SCRUBBER)
        compose.mainClock.advanceTimeBy(TvPlayerUi.HIDE_AFTER_MS + 1_000)
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_SCRUBBER).assertExists()
    }
}
