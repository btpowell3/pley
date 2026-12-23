package app.pley.android.screens.livetv

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.CreationExtras
import app.pley.android.data.Loadable
import app.pley.android.model.LiveRecording
import app.pley.android.model.LiveSummary
import app.pley.android.network.ApiException
import app.pley.android.player.PlayRequest
import app.pley.android.screens.PlayerLauncher
import app.pley.android.testing.MainDispatcherRule
import app.pley.android.testing.data.FakeLiveTv
import kotlin.reflect.KClass
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Live TV's Recordings view and a recorded show's page: their rows, what plays and where, empty and failed. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
class LiveRecordingsViewModelTest {
    @get:Rule
    val main = MainDispatcherRule(StandardTestDispatcher())

    private val store = ViewModelStore()

    @After
    fun clear() = store.clear()

    private val live = FakeLiveTv()
    private val played = mutableListOf<PlayRequest>()
    private val deps = LiveTvDeps(
        live = live,
        launcher = object : PlayerLauncher {
            override fun play(request: PlayRequest) {
                played += request
            }
        },
        origin = flowOf("http://nas:7539"),
        compute = main.dispatcher,
    )

    private fun <T : ViewModel> held(make: () -> T): T {
        val factory = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <V : ViewModel> create(modelClass: KClass<V>, extras: CreationExtras): V = make() as V
        }
        return ViewModelProvider.create(store, factory)["vm${store.keys().size}", ViewModel::class] as T
    }

    private fun TestScope.view(): LiveRecordingsViewModel {
        val vm = held { LiveRecordingsViewModel(deps) }
        backgroundScope.launch(main.dispatcher) { vm.state.collect { } }
        runCurrent()
        return vm
    }

    private fun TestScope.show(group: String): RecordedShowViewModel {
        val vm = held { RecordedShowViewModel(group, deps) }
        backgroundScope.launch(main.dispatcher) { vm.state.collect { } }
        runCurrent()
        return vm
    }

    private fun recording(id: Long) = (live.recordings.value as Loadable.Ready).value.first { it.id == id }

    @Test
    fun `the view draws the rows of the recordings that play, with the server's address for their pictures`() = runTest(main.dispatcher) {
        val page = view().state.value
        val rows = page.rows!!
        // The scheduled and the failed ones don't play.
        assertEquals(listOf(7L, 6L, 5L), rows.recent.map { it.id })
        assertEquals(listOf("quiznight"), rows.shows.map { it.group })
        assertEquals(listOf(6L), rows.films.map { it.id })
        assertEquals("http://nas:7539", page.origin)
        assertNull(page.error)
    }

    @Test
    fun `a recording plays its item where it was stopped, or from the start once watched`() = runTest(main.dispatcher) {
        val vm = view()
        vm.play(recording(7))
        vm.play(recording(5))
        vm.play(recording(6))
        // Not recorded yet: nothing plays.
        vm.play(recording(9))
        assertEquals(listOf(9002L to 600_000L, 9000L to 0L, 9001L to 0L), played.map { it.itemId to it.startMs })
    }

    @Test
    fun `nothing recorded is empty, and a failure with nothing to show is told and asked again`() = runTest(main.dispatcher) {
        live.recordings.value = Loadable.Ready(listOf(LiveRecording(id = 1, state = "scheduled", title = "Later")), fresh = true)
        val vm = view()
        assertTrue(vm.state.value.rows!!.empty)

        val failure = ApiException(500, "internal", "no")
        live.recordings.value = Loadable.Failed(failure, stale = null)
        runCurrent()
        assertNull(vm.state.value.rows)
        assertEquals(failure, vm.state.value.error)
        vm.retry()
        assertEquals(listOf("refresh recordings"), live.sent.filter { it == "refresh recordings" })

        // Failed again with some to show: they show.
        val kept = listOf(LiveRecording(id = 2, state = LiveRecording.DONE, itemId = 20, title = "Kept", group = "kept", start = 10))
        live.recordings.value = Loadable.Failed(failure, stale = kept)
        runCurrent()
        assertEquals(listOf(2L), vm.state.value.rows!!.recent.map { it.id })
        assertNull(vm.state.value.error)
    }

    @Test
    fun `a show's page lists its episodes newest first, and plays them as the view does`() = runTest(main.dispatcher) {
        val vm = show("quiznight")
        val page = vm.state.value
        assertTrue(page.loaded)
        assertEquals("Quiz Night", page.show?.title)
        assertEquals(listOf(7L, 5L), page.show?.episodes?.map { it.id })
        vm.play(page.show!!.episodes[0])
        assertEquals(listOf(PlayRequest(itemId = 9002, startMs = 600_000)), played.map { PlayRequest(itemId = it.itemId, startMs = it.startMs) })
    }

    @Test
    fun `a show none of whose recordings play any more has no page`() = runTest(main.dispatcher) {
        val vm = show("matchoftheweek")
        assertTrue(vm.state.value.loaded)
        assertNull(vm.state.value.show)
        assertNull(vm.state.value.error)
    }

    @Test
    fun `the way in shows with channels, or with recordings alone`() = runTest(main.dispatcher) {
        val vm = held { LiveTvEntryViewModel(live) }
        backgroundScope.launch(main.dispatcher) { vm.shown.collect { } }
        backgroundScope.launch(main.dispatcher) { vm.channels.collect { } }
        runCurrent()
        assertEquals(true, vm.shown.value)

        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, channels = 0, hasRecordings = true), fresh = true)
        runCurrent()
        assertEquals(true, vm.shown.value)
        assertEquals(0, vm.channels.value)

        live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, channels = 0, hasRecordings = false), fresh = true)
        runCurrent()
        assertFalse(vm.shown.value!!)
    }
}
