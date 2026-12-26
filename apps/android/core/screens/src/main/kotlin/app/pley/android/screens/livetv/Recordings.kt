package app.pley.android.screens.livetv

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.pley.android.data.Loadable
import app.pley.android.data.valueOrNull
import app.pley.android.model.LiveRecording
import app.pley.android.player.PlayRequest
import app.pley.android.screens.screensGraph
import java.util.UUID
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn

/**
 * A show among the recordings: those of one [group] that aren't films.
 * [title] is its newest recording's, [latest] that recording (its picture
 * is the show's), [count] how many there are and [unwatched] how many
 * aren't watched; [episodes] newest first.
 */
data class RecordedShow(
    val group: String,
    val title: String,
    val count: Int,
    val unwatched: Int,
    val latest: LiveRecording,
    val episodes: List<LiveRecording>,
) {
    /**
     * The show's id as a tile: its [group] as a number, not its newest
     * recording's id, so the tile, and focus on it, stay the show's as
     * episodes are recorded and deleted.
     */
    val tileId: Long = UUID.nameUUIDFromBytes(group.toByteArray()).mostSignificantBits
}

/**
 * Live TV's Recordings view, row by row: [recent] (Recently recorded),
 * [shows] and [films]. Only what plays is in them ([LiveRecordings.plays]).
 */
data class RecordingRows(
    val recent: List<LiveRecording> = emptyList(),
    val shows: List<RecordedShow> = emptyList(),
    val films: List<LiveRecording> = emptyList(),
) {
    /** Nothing plays: every row is empty. */
    val empty: Boolean get() = recent.isEmpty()
}

/**
 * The Recordings view's rules, the same in every app
 * (packages/tv/test/fixtures/recordings.json): what plays, which rows it
 * is in and in which order, and where each recording starts.
 */
object LiveRecordings {
    /** Recently recorded holds this many. */
    const val RECENT = 20

    /** Newest first by start, the later id first when two start together. */
    private val newest: Comparator<LiveRecording> = compareByDescending<LiveRecording> { it.start }.thenByDescending { it.id }

    /** Recorded to its end, with an item to play it as. */
    fun plays(recording: LiveRecording): Boolean = recording.state == LiveRecording.DONE && recording.itemId != null

    /**
     * The rows of [recordings] (every state, as the server lists them):
     * the newest [RECENT]; the shows, grouped by [LiveRecording.group],
     * ordered by their newest recording; the films, newest first.
     */
    fun rows(recordings: List<LiveRecording>): RecordingRows {
        val playing = recordings.filter(::plays).sortedWith(newest)
        val shows = playing.filterNot { it.film }
            .groupBy { it.group }
            .map { (group, episodes) ->
                // Sorted already: each group keeps the order, newest first, and so do the shows by their first.
                RecordedShow(
                    group = group,
                    title = episodes.first().title,
                    count = episodes.size,
                    unwatched = episodes.count { !it.watched },
                    latest = episodes.first(),
                    episodes = episodes,
                )
            }
        return RecordingRows(recent = playing.take(RECENT), shows = shows, films = playing.filter { it.film })
    }

    /** Where [recording] plays from: where it was stopped, or its start once watched. */
    fun startMs(recording: LiveRecording): Long = if (recording.watched) 0 else recording.positionMs

    /** The request that plays [recording] where it starts; `null` for one that doesn't play. */
    fun playRequest(recording: LiveRecording): PlayRequest? =
        recording.itemId?.takeIf { plays(recording) }?.let { PlayRequest(it, startMs = startMs(recording)) }
}

/**
 * The Recordings view as its screens draw it: [rows] once loaded (`null`
 * before), [error] when they failed with nothing to show, and the
 * server's [origin], where their pictures are.
 */
data class RecordingsPage(
    val rows: RecordingRows? = null,
    val error: Throwable? = null,
    val origin: String = "",
)

/**
 * Live TV's Recordings view (the web's, playback only): the recordings
 * that play, in rows. A recording plays where it starts
 * ([LiveRecordings.startMs]), through the player, never its item page,
 * whose actions a recording doesn't have. The server's
 * `live_recordings_changed` asks for them again while they show.
 */
class LiveRecordingsViewModel(private val deps: LiveTvDeps) : ViewModel() {
    val state: StateFlow<RecordingsPage> = combine(deps.live.recordings(), deps.origin.map { it.orEmpty() }.distinctUntilChanged()) { load, origin ->
        RecordingsPage(
            rows = load.valueOrNull?.let(LiveRecordings::rows),
            error = (load as? Loadable.Failed)?.takeIf { it.stale == null }?.error,
            origin = origin,
        )
    }
        .flowOn(deps.compute)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(LiveTvViewModel.STOP_AFTER_MS), RecordingsPage())

    /** Plays [recording] where it starts. */
    fun play(recording: LiveRecording) {
        LiveRecordings.playRequest(recording)?.let(deps.launcher::play)
    }

    /** Asks again for the recordings, after a failure. */
    fun retry() = deps.live.refreshRecordings()

    companion object {
        val Factory: ViewModelProvider.Factory = viewModelFactory {
            initializer { LiveRecordingsViewModel(LiveTvDeps.of(screensGraph())) }
        }
    }
}

/**
 * A show's page in Recordings ([app.pley.android.screens.PleyKey.RecordedShow]):
 * its title and its episodes newest first, as the Recordings view groups
 * them; `null` [show] once loaded means it has none left that play.
 */
data class RecordedShowPage(
    val loaded: Boolean = false,
    val show: RecordedShow? = null,
    val error: Throwable? = null,
    val origin: String = "",
)

/** A recorded show's page: its episodes, each played as the Recordings view plays it. */
class RecordedShowViewModel(private val group: String, private val deps: LiveTvDeps) : ViewModel() {
    val state: StateFlow<RecordedShowPage> = combine(deps.live.recordings(), deps.origin.map { it.orEmpty() }.distinctUntilChanged()) { load, origin ->
        val rows = load.valueOrNull?.let(LiveRecordings::rows)
        RecordedShowPage(
            loaded = rows != null,
            show = rows?.shows?.firstOrNull { it.group == group },
            error = (load as? Loadable.Failed)?.takeIf { it.stale == null }?.error,
            origin = origin,
        )
    }
        .flowOn(deps.compute)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(LiveTvViewModel.STOP_AFTER_MS), RecordedShowPage())

    /** Plays [recording] where it starts. */
    fun play(recording: LiveRecording) {
        LiveRecordings.playRequest(recording)?.let(deps.launcher::play)
    }

    fun retry() = deps.live.refreshRecordings()

    companion object {
        fun factory(group: String): ViewModelProvider.Factory = viewModelFactory {
            initializer { RecordedShowViewModel(group, LiveTvDeps.of(screensGraph())) }
        }
    }
}
