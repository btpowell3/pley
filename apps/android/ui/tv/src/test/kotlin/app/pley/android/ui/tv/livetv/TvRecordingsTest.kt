package app.pley.android.ui.tv.livetv

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.requestFocus
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.CreationExtras
import androidx.navigation3.runtime.NavKey
import app.pley.android.data.Loadable
import app.pley.android.model.LiveCategory
import app.pley.android.model.LiveRecording
import app.pley.android.model.LiveSummary
import app.pley.android.network.ApiException
import app.pley.android.player.PlayRequest
import app.pley.android.screens.PleyKey
import app.pley.android.screens.PlayerLauncher
import app.pley.android.screens.livetv.LiveRecordingsViewModel
import app.pley.android.screens.livetv.LiveTvDeps
import app.pley.android.screens.livetv.LiveTvViewModel
import app.pley.android.screens.livetv.LiveView
import app.pley.android.screens.livetv.RecordedShowViewModel
import app.pley.android.testing.data.FakeLiveTv
import app.pley.android.ui.tv.R
import app.pley.android.ui.tv.kit.KeyRepeatGate
import app.pley.android.ui.tv.kit.LocalKeyRepeatGate
import app.pley.android.ui.tv.kit.keyRepeatGate
import app.pley.android.ui.tv.shell.LocalTvNavigator
import app.pley.android.ui.tv.shell.RailState
import app.pley.android.ui.tv.shell.TvNavigator
import app.pley.android.ui.tv.theme.TvTheme
import java.time.LocalDateTime
import java.time.ZoneId
import kotlin.reflect.KClass
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOf
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Live TV's Recordings on TV with the remote: its tab beside Guide and
 * Channels, the page on it alone without channels, OK playing a recording
 * where it stopped, a show's page, empty and failed.
 */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w960dp-h540dp-xhdpi")
@OptIn(ExperimentalTestApi::class)
class TvRecordingsTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = ViewModelStore()
    private val live = FakeLiveTv()
    private val played = mutableListOf<PlayRequest>()
    private val backStack = mutableListOf<NavKey>(PleyKey.LiveTv)
    private val navigator = TvNavigator(backStack, RailState()) {}
    private val gate = KeyRepeatGate(firstRepeatMs = 60_000) { compose.mainClock.currentTime }
    private val deps = LiveTvDeps(
        live = live,
        launcher = object : PlayerLauncher {
            override fun play(request: PlayRequest) {
                played += request
            }
        },
        origin = flowOf("http://nas:7539"),
        compute = Dispatchers.Main,
    )

    @After
    fun clear() = store.clear()

    private fun <T : ViewModel> held(key: String, make: () -> T): T {
        val factory = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <V : ViewModel> create(modelClass: KClass<V>, extras: CreationExtras): V = make() as V
        }
        @Suppress("UNCHECKED_CAST")
        return ViewModelProvider.create(store, factory)[key, ViewModel::class] as T
    }

    private fun show(content: @Composable () -> Unit) {
        compose.setContent {
            TvTheme {
                CompositionLocalProvider(LocalKeyRepeatGate provides gate, LocalTvNavigator provides navigator) {
                    Box(Modifier.keyRepeatGate(gate)) { content() }
                }
            }
        }
        compose.waitForIdle()
    }

    private fun page(): LiveTvViewModel {
        val page = held("page") { LiveTvViewModel(deps, SavedStateHandle()) }
        val recordings = held("recordings") { LiveRecordingsViewModel(deps) }
        show { TvLiveTvScreen(page, recordings) }
        return page
    }

    private fun press(key: Key) {
        compose.onRoot().performKeyInput { pressKey(key) }
        compose.waitForIdle()
    }

    private fun string(id: Int) = compose.activity.getString(id)

    private fun recordingsOnly() {
        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, hasRecordings = true), fresh = true)
    }

    @Test
    fun `Recordings is a tab beside Guide and Channels, and focus stays on it when chosen`() {
        val vm = page()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Channels").assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        assertEquals(LiveView.Recordings, vm.state.value.view)
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertExists()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_recent)).assertExists()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_shows)).assertExists()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_films)).assertExists()
        // The categories and the guide aren't drawn under Recordings.
        compose.onNodeWithTag(TV_LIVE_GUIDE).assertDoesNotExist()
        compose.onNodeWithText(string(R.string.tv_livetv_category_all)).assertDoesNotExist()
        compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0].assertIsNotFocused()

        // Back to the guide: as before.
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        compose.onNodeWithTag(TV_LIVE_GUIDE).assertExists()
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertDoesNotExist()
    }

    @Test
    fun `Down from the tabs goes to the first recording, and Up back to the Recordings tab`() {
        page()
        chooseRecordings()
        press(Key.DirectionDown)
        val first = compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0]
        first.assertIsFocused()
        press(Key.DirectionUp)
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").requestFocus()
        press(Key.DirectionDown)
        first.assertIsFocused()
    }

    private fun recordings(some: Boolean) {
        live.summary.value = Loadable.Ready(LiveSummary(available = true, allowed = true, channels = 3, hasRecordings = some), fresh = true)
        compose.waitForIdle()
    }

    private fun chooseRecordings() {
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").requestFocus()
        press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()
    }

    /** Recordings is gone, tab and all, and the guide has focus. */
    private fun onTheGuide() {
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertIsSelected()
        compose.onNode(isFocused() and (hasTestTag(TV_LIVE_GUIDE) or hasAnyAncestor(hasTestTag(TV_LIVE_GUIDE)))).assertExists()
    }

    @Test
    fun `without recordings there is no tab for them, until something is recorded`() {
        recordings(false)
        page()
        onTheGuide()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Channels").assertExists()
        recordings(true)
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertExists()
        compose.onNodeWithTag(TV_LIVE_GUIDE).assertExists()
    }

    @Test
    fun `the last recording gone with focus on its tab, the guide shows and takes focus`() {
        page()
        chooseRecordings()
        recordings(false)
        onTheGuide()
    }

    @Test
    fun `the last recording gone with focus on a tile, the guide shows and takes focus`() {
        page()
        chooseRecordings()
        val tile = compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0]
        tile.requestFocus()
        compose.waitForIdle()
        tile.assertIsFocused()
        recordings(false)
        onTheGuide()
    }

    @Test
    fun `the last recording gone with nothing to focus in the guide, focus goes to its tab`() {
        live.recent.value = emptyList()
        val vm = page()
        vm.setCategory(LiveCategory.Recent)
        compose.waitForIdle()
        chooseRecordings()
        recordings(false)
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertIsFocused()
    }

    @Test
    fun `the last recording gone with focus passing over its tab, focus goes to the tab shown`() {
        page()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").requestFocus()
        compose.waitForIdle()
        recordings(false)
        compose.onNodeWithTag(TV_LIVE_GUIDE).assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertIsFocused()
    }

    @Test
    fun `the channels gone while recordings stay, their rows take focus, a tab chosen before or not`() {
        val vm = page()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Channels").requestFocus()
        press(Key.DirectionCenter)
        assertEquals(LiveView.Channels, vm.state.value.view)
        recordingsOnly()
        compose.waitForIdle()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsSelected()
        compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0].assertIsFocused()
    }

    @Test
    fun `the channels gone while Recordings shows, focus stays on its tab, and on the page from theirs`() {
        page()
        chooseRecordings()
        recordingsOnly()
        compose.waitForIdle()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()

        // Channels come: Recordings stays, and so does focus.
        recordings(true)
        compose.onNodeWithTag(TV_LIVE_RECORDINGS).assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()

        compose.onNodeWithTag(TV_LIVE_VIEW + "Channels").requestFocus()
        compose.waitForIdle()
        recordingsOnly()
        compose.waitForIdle()
        compose.onNode(isFocused() and hasAnyAncestor(hasTestTag(TV_LIVE_TV))).assertExists()
    }

    @Test
    fun `the last recording gone without channels, the guide's tab says there are none, and takes focus`() {
        recordingsOnly()
        live.lineup.value = emptyList()
        page()
        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true), fresh = true)
        compose.waitForIdle()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertDoesNotExist()
        compose.onNodeWithText(string(R.string.tv_livetv_none_title)).assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertIsFocused()
    }

    private fun recorded(id: Long, title: String) =
        LiveRecording(id = id, state = LiveRecording.DONE, itemId = 9100 + id, title = title, group = title.lowercase(), start = id, durationMs = 1_800_000)

    /** A new recording of the show in focus, newest among them all: focus stays on the show, now first in its row. */
    private fun aNewEpisodeKeepsFocusOnItsShow() {
        compose.onNodeWithContentDescription("Evening News, 1 episode").requestFocus()
        compose.waitForIdle()
        live.recordings.value = Loadable.Ready(listOf(recorded(1, "Evening News"), recorded(2, "Morning Show"), recorded(3, "Evening News")), fresh = true)
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Evening News, 2 episodes").assertIsFocused()
        press(Key.DirectionRight)
        compose.onNodeWithContentDescription("Morning Show, 1 episode").assertIsFocused()
    }

    @Test
    fun `focus on a show stays on it as a new episode of it is recorded`() {
        live.recordings.value = Loadable.Ready(listOf(recorded(1, "Evening News"), recorded(2, "Morning Show")), fresh = true)
        page()
        chooseRecordings()
        aNewEpisodeKeepsFocusOnItsShow()
    }

    @Test
    fun `focus on a show stays on it as a new episode of it is recorded, with recordings alone`() {
        live.recordings.value = Loadable.Ready(listOf(recorded(1, "Evening News"), recorded(2, "Morning Show")), fresh = true)
        recordingsOnly()
        page()
        aNewEpisodeKeepsFocusOnItsShow()
    }

    @Test
    fun `without channels the page opens on Recordings alone, its first recording in focus, and OK plays it where it stopped`() {
        recordingsOnly()
        page()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsSelected()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Guide").assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Channels").assertDoesNotExist()
        assertEquals(emptyList<String>(), live.sent.filter { it.startsWith("guide") || it.startsWith("around") || it == "groups" })
        assertEquals(emptyList<Int>(), live.pagesAsked)

        // Recently recorded's first: S1 E2, stopped at 10 minutes.
        val first = compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0]
        first.assertIsFocused()
        press(Key.DirectionCenter)
        assertEquals(listOf(9002L to 600_000L), played.map { it.itemId to it.startMs })
        // Played, not opened: the item page isn't.
        assertEquals(listOf<NavKey>(PleyKey.LiveTv), backStack)

        // Up goes to the Recordings tab.
        press(Key.DirectionUp)
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()
    }

    @Test
    fun `the last row comes up to where the first began`() {
        recordingsOnly()
        page()
        fun top(row: Int) = compose.onNodeWithText(string(row)).getUnclippedBoundsInRoot().top.value
        val header = top(R.string.tv_livetv_recordings_recent)
        repeat(2) { press(Key.DirectionDown) }
        assertEquals(header, top(R.string.tv_livetv_recordings_films), 1f)
    }

    @Test
    fun `a show's tile opens its page`() {
        recordingsOnly()
        page()
        compose.onNodeWithContentDescription("Quiz Night, 2 episodes").performClick()
        compose.waitForIdle()
        assertEquals(listOf<NavKey>(PleyKey.LiveTv, PleyKey.RecordedShow("quiznight", "Quiz Night")), backStack)
        assertEquals(emptyList<PlayRequest>(), played)
    }

    @Test
    fun `a show's page has its episodes newest first, the newest in focus, and OK plays one`() {
        val vm = held("show") { RecordedShowViewModel("quiznight", deps) }
        show { TvRecordedShowScreen("quiznight", "Quiz Night", vm) }
        compose.onNodeWithTag(TV_LIVE_RECORDED_SHOW).assertExists()
        compose.onNodeWithText("Quiz Night").assertExists()
        compose.onNodeWithText("2 episodes").assertExists()
        // The newest in focus; the one before it, watched, plays from the start.
        compose.onNodeWithContentDescription("S1 E2 · The Final Round", substring = true).assertIsFocused()
        press(Key.DirectionRight)
        compose.onNodeWithContentDescription("S1 E1", substring = true).assertIsFocused()
        press(Key.DirectionCenter)
        assertEquals(listOf(9000L to 0L), played.map { it.itemId to it.startMs })
    }

    /** A news program's two airings of one day, with neither a number nor a subtitle, and one with a subtitle. */
    private fun news(): List<LiveRecording> {
        fun aired(id: Long, minute: Int, subtitle: String? = null) = LiveRecording(
            id = id,
            state = LiveRecording.DONE,
            itemId = 9100 + id,
            channelName = "Pley News",
            title = "The World Tonight",
            subtitle = subtitle,
            group = "theworldtonight",
            start = LocalDateTime.of(2026, 1, 2, 13, minute).atZone(ZoneId.systemDefault()).toEpochSecond(),
            durationMs = 360_000,
        )
        return listOf(aired(1, 1, subtitle = "Election Special"), aired(2, 7), aired(3, 19))
    }

    @Test
    fun `a day's airings with neither a number nor a subtitle say when they aired`() {
        live.recordings.value = Loadable.Ready(news(), fresh = true)
        recordingsOnly()
        page()
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:07 PM").assertExists()
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:19 PM").assertExists()
        compose.onNodeWithContentDescription("The World Tonight, Election Special").assertExists()
    }

    @Test
    fun `a show's page says when a day's airings aired`() {
        live.recordings.value = Loadable.Ready(news(), fresh = true)
        val vm = held("show") { RecordedShowViewModel("theworldtonight", deps) }
        show { TvRecordedShowScreen("theworldtonight", "The World Tonight", vm) }
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:07 PM · 6 min").assertExists()
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:19 PM · 6 min").assertExists()
        // One with a subtitle is told by it.
        compose.onNodeWithContentDescription("Election Special, Pley News · Fri, Jan 2 · 6 min").assertExists()
    }

    @Test
    fun `a show's page has its title before its episodes load, and closes once, when they are gone`() {
        backStack += listOf(PleyKey.RecordedShow("quiznight", "Quiz Night"), PleyKey.RecordedShow("quiznight", "Quiz Night"))
        live.recordings.value = Loadable.Loading
        val vm = held("show") { RecordedShowViewModel("quiznight", deps) }
        show { TvRecordedShowScreen("quiznight", "Quiz Night", vm) }
        compose.onNodeWithText("Quiz Night").assertExists()
        assertEquals(3, backStack.size)
        live.recordings.value = Loadable.Ready(listOf(recorded(1, "Quiz Night").copy(group = "quiznight")), fresh = true)
        compose.waitForIdle()
        assertEquals(3, backStack.size)
        live.recordings.value = Loadable.Ready(listOf(recorded(2, "Morning Show")), fresh = true)
        compose.waitForIdle()
        assertEquals(2, backStack.size)
        // Not again as the list changes, the page still drawn (the one under it, the same here, would go too).
        live.recordings.value = Loadable.Ready(emptyList(), fresh = true)
        compose.waitForIdle()
        assertEquals(2, backStack.size)
        compose.onNodeWithText("Quiz Night").assertExists()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_empty_title)).assertDoesNotExist()
    }

    @Test
    fun `nothing recorded says so, and leaves focus on the tab`() {
        recordingsOnly()
        live.recordings.value = Loadable.Ready(listOf(LiveRecording(id = 1, state = "scheduled", title = "Later")), fresh = true)
        page()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_empty_title)).assertExists()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsFocused()
    }

    @Test
    fun `a failure is told, and Retry asks again`() {
        recordingsOnly()
        live.recordings.value = Loadable.Failed(ApiException(500, "internal", "no"), stale = null)
        page()
        compose.onNodeWithText(string(R.string.tv_livetv_recordings_failed)).assertExists()
        compose.onNodeWithText(string(R.string.tv_livetv_retry)).assertIsFocused()
        press(Key.DirectionCenter)
        assertEquals(listOf("refresh recordings"), live.sent.filter { it == "refresh recordings" })
    }
}
