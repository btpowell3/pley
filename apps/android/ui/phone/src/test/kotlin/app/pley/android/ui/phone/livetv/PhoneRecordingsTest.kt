package app.pley.android.ui.phone.livetv

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.CreationExtras
import app.pley.android.data.Loadable
import app.pley.android.model.LiveRecording
import app.pley.android.model.LiveSummary
import app.pley.android.network.ApiException
import app.pley.android.player.PlayRequest
import app.pley.android.screens.Navigator
import app.pley.android.screens.PleyKey
import app.pley.android.screens.PlayerLauncher
import app.pley.android.screens.livetv.LiveRecordingsViewModel
import app.pley.android.screens.livetv.LiveTvDeps
import app.pley.android.screens.livetv.LiveTvViewModel
import app.pley.android.screens.livetv.LiveView
import app.pley.android.screens.livetv.RecordedShowViewModel
import app.pley.android.testing.data.FakeLiveTv
import app.pley.android.ui.phone.shell.LocalPhoneNavigator
import app.pley.android.ui.phone.shell.LocalPhoneShell
import app.pley.android.ui.phone.shell.PhoneShellState
import app.pley.android.ui.phone.shell.rememberPhoneNavigation
import app.pley.android.ui.phone.theme.PhoneTheme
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

/** Live TV's Recordings on phones: its tab, its rows, playing a recording, a show's page, empty and failed. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w412dp-h915dp-xxhdpi")
class PhoneRecordingsTest {
    @get:Rule
    val compose = createComposeRule()

    private val store = ViewModelStore()
    private val live = FakeLiveTv()
    private val played = mutableListOf<PlayRequest>()
    private val opened = mutableListOf<PleyKey>()
    private val closed = mutableListOf<PleyKey>()
    private val navigator = object : Navigator {
        override fun open(key: PleyKey) {
            opened += key
        }

        override fun back() = Unit

        override fun close(key: PleyKey) {
            closed += key
        }

        override fun restart(key: PleyKey) = Unit
    }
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

    private fun show(content: @androidx.compose.runtime.Composable () -> Unit) {
        compose.setContent {
            PhoneTheme {
                val navigation = rememberPhoneNavigation(PleyKey.LiveTv) { }
                val resources = LocalResources.current
                val shell = remember { PhoneShellState(navigation, resources, null) }
                CompositionLocalProvider(LocalPhoneNavigator provides navigator, LocalPhoneShell provides shell) { content() }
            }
        }
        compose.waitForIdle()
    }

    private fun page(): LiveTvViewModel {
        val page = held("page") { LiveTvViewModel(deps, SavedStateHandle()) }
        val recordings = held("recordings") { LiveRecordingsViewModel(deps) }
        show { PhoneLiveTvScreen(page, recordings) }
        return page
    }

    @Test
    fun recordingsIsATabBesideTheGuideAndTheChannels() {
        val vm = page()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Channels").assertExists()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").performClick()
        compose.waitForIdle()
        assertEquals(LiveView.Recordings, vm.state.value.view)
        compose.onNodeWithTag(LIVE_TV_RECORDINGS).assertExists()
        compose.onNodeWithText("Recently recorded").assertExists()
        compose.onNodeWithText("Shows").assertExists()
        compose.onNodeWithText("Films").assertExists()
    }

    private fun recordings(some: Boolean) {
        live.summary.value = Loadable.Ready(LiveSummary(available = true, allowed = true, channels = 3, hasRecordings = some), fresh = true)
        compose.waitForIdle()
    }

    @Test
    fun recordingsIsATabOnlyWhileThereAreSome() {
        recordings(false)
        page()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Channels").assertExists()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").assertDoesNotExist()

        // Something recorded while the page is open.
        recordings(true)
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag(LIVE_TV_RECORDINGS).assertExists()

        // The last one gone while they show: back to the guide.
        recordings(false)
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").assertDoesNotExist()
        compose.onNodeWithTag(LIVE_TV_RECORDINGS).assertDoesNotExist()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_GUIDE).assertExists()
    }

    @Test
    fun recordingsWithNothingToPlayYetSaysSoInItsTab() {
        live.recordings.value = Loadable.Ready(listOf(LiveRecording(id = 1, state = "scheduled", title = "Later")), fresh = true)
        page()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Nothing recorded yet").assertExists()
    }

    @Test
    fun withoutChannelsRecordingsIsTheOnlyTab() {
        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, hasRecordings = true), fresh = true)
        page()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertDoesNotExist()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Channels").assertDoesNotExist()
        compose.onNodeWithTag(LIVE_TV_RECORDINGS).assertExists()
        assertEquals(emptyList<String>(), live.sent.filter { it.startsWith("guide") || it == "groups" })
    }

    @Test
    fun withNeitherChannelsNorRecordingsThePageSaysThereAreNoChannels() {
        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true), fresh = true)
        live.lineup.value = emptyList()
        page()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Guide").assertIsSelected()
        compose.onNodeWithTag(LIVE_TV_VIEW + "Recordings").assertDoesNotExist()
        compose.onNodeWithText("No channels yet").assertExists()
    }

    @Test
    fun aRecordingPlaysWhereItStoppedAndAShowOpensItsPage() {
        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, hasRecordings = true), fresh = true)
        page()
        // Recently recorded's first: S1 E2, stopped at 10 minutes.
        compose.onAllNodesWithContentDescription("Quiz Night, S1 E2 · The Final Round", substring = true)[0].performClick()
        assertEquals(listOf(9002L to 600_000L), played.map { it.itemId to it.startMs })
        // The show: its tile says how many episodes.
        compose.onNodeWithContentDescription("Quiz Night, 2 episodes").performClick()
        assertEquals(listOf<PleyKey>(PleyKey.RecordedShow("quiznight", "Quiz Night")), opened)
    }

    @Test
    fun aShowsPageListsItsEpisodesNewestFirstAndPlaysThem() {
        val vm = held("show") { RecordedShowViewModel("quiznight", deps) }
        show { PhoneRecordedShowScreen("quiznight", "Quiz Night", vm) }
        compose.onNodeWithText("Quiz Night").assertExists()
        compose.onNodeWithText("2 episodes").assertExists()
        // Each is said once: the still adds only that it was watched.
        compose.onNodeWithTag(LIVE_TV_RECORDING + 7).assertContentDescriptionEquals("")
        compose.onNodeWithTag(LIVE_TV_RECORDING + 5).assertContentDescriptionEquals("watched").performClick()
        // Watched: from the start.
        assertEquals(listOf(9000L to 0L), played.map { it.itemId to it.startMs })
        assertEquals(emptyList<PleyKey>(), opened)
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
    fun aDaysAiringsWithNeitherANumberNorASubtitleSayWhenTheyAired() {
        live.recordings.value = Loadable.Ready(news(), fresh = true)
        val vm = held("recordings") { LiveRecordingsViewModel(deps) }
        show { PhoneRecordings(vm = vm) }
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:07 PM").assertExists()
        compose.onNodeWithContentDescription("The World Tonight, Pley News · Fri, Jan 2 · 1:19 PM").assertExists()
    }

    @Test
    fun aShowsPageSaysWhenADaysAiringsAired() {
        live.recordings.value = Loadable.Ready(news(), fresh = true)
        val vm = held("show") { RecordedShowViewModel("theworldtonight", deps) }
        show { PhoneRecordedShowScreen("theworldtonight", "The World Tonight", vm) }
        compose.onNodeWithText("Pley News · Fri, Jan 2 · 1:07 PM · 6 min").assertExists()
        compose.onNodeWithText("Pley News · Fri, Jan 2 · 1:19 PM · 6 min").assertExists()
        // One with a subtitle is told by it.
        compose.onNodeWithText("Pley News · Fri, Jan 2 · 6 min").assertExists()
    }

    @Test
    fun aShowsPageHasItsTitleBeforeItsEpisodesLoadAndClosesOnceWhenTheyAreGone() {
        live.recordings.value = Loadable.Loading
        val vm = held("show") { RecordedShowViewModel("quiznight", deps) }
        show { PhoneRecordedShowScreen("quiznight", "Quiz Night", vm) }
        compose.onNodeWithText("Quiz Night").assertExists()
        assertEquals(emptyList<PleyKey>(), closed)
        val one = LiveRecording(id = 1, state = LiveRecording.DONE, itemId = 9101, title = "Quiz Night", group = "quiznight", start = 1, durationMs = 1_800_000)
        live.recordings.value = Loadable.Ready(listOf(one), fresh = true)
        compose.waitForIdle()
        assertEquals(emptyList<PleyKey>(), closed)
        live.recordings.value = Loadable.Ready(listOf(one.copy(title = "Morning Show", group = "morningshow")), fresh = true)
        compose.waitForIdle()
        live.recordings.value = Loadable.Ready(emptyList(), fresh = true)
        compose.waitForIdle()
        assertEquals(listOf<PleyKey>(PleyKey.RecordedShow("quiznight", "Quiz Night")), closed)
        compose.onNodeWithText("Quiz Night").assertExists()
        compose.onNodeWithText("Nothing recorded yet").assertDoesNotExist()
    }

    @Test
    fun aShowsPageBroughtBackAfterItsShowWentCloses() {
        live.recordings.value = Loadable.Ready(emptyList(), fresh = true)
        val vm = held("show") { RecordedShowViewModel("quiznight", deps) }
        show { PhoneRecordedShowScreen("quiznight", "Quiz Night", vm) }
        assertEquals(listOf<PleyKey>(PleyKey.RecordedShow("quiznight", "Quiz Night")), closed)
    }

    @Test
    fun nothingRecordedSaysSo() {
        live.recordings.value = Loadable.Ready(listOf(LiveRecording(id = 1, state = "scheduled", title = "Later")), fresh = true)
        val vm = held("recordings") { LiveRecordingsViewModel(deps) }
        show { PhoneRecordings(vm = vm) }
        compose.onNodeWithText("Nothing recorded yet").assertExists()
    }

    @Test
    fun aFailureIsToldAndTriedAgain() {
        live.recordings.value = Loadable.Failed(ApiException(500, "internal", "no"), stale = null)
        val vm = held("recordings") { LiveRecordingsViewModel(deps) }
        show { PhoneRecordings(vm = vm) }
        compose.onNodeWithText("The recordings didn't load").assertExists()
        compose.onNodeWithText("Retry").performClick()
        assertEquals(listOf("refresh recordings"), live.sent.filter { it == "refresh recordings" })
    }
}
