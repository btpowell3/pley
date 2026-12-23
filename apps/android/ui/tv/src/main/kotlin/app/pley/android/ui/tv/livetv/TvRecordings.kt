package app.pley.android.ui.tv.livetv

import android.content.res.Resources
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyShape
import app.pley.android.designsystem.PleyTv
import app.pley.android.designsystem.PleyType
import app.pley.android.designsystem.TvSafeArea
import app.pley.android.designsystem.image.ArtworkCandidates
import app.pley.android.designsystem.image.ArtworkImage
import app.pley.android.designsystem.image.ArtworkKind
import app.pley.android.designsystem.image.MarkGlyph
import app.pley.android.designsystem.text.dateTimes
import app.pley.android.designsystem.text.formatWords
import app.pley.android.designsystem.tile.ArtworkTileModel
import app.pley.android.designsystem.tile.CaptionFit
import app.pley.android.designsystem.tile.TileKind
import app.pley.android.designsystem.tile.rememberCaptionFit
import app.pley.android.designsystem.tile.rememberSkeleton
import app.pley.android.designsystem.tile.skeleton
import app.pley.android.model.ItemKind
import app.pley.android.model.LiveRecording
import app.pley.android.model.format.Counted
import app.pley.android.model.format.DateForm
import app.pley.android.model.format.DateTimeWriter
import app.pley.android.model.format.FormatWords
import app.pley.android.model.format.formatCount
import app.pley.android.model.format.formatRuntime
import app.pley.android.model.format.formatTimeLeft
import app.pley.android.model.format.progressFraction
import app.pley.android.model.format.spokenTimeLeft
import app.pley.android.screens.PleyKey
import app.pley.android.screens.livetv.LiveRecordingsViewModel
import app.pley.android.screens.livetv.LiveTv
import app.pley.android.screens.livetv.RecordedShow
import app.pley.android.screens.livetv.RecordedShowViewModel
import app.pley.android.screens.livetv.RecordingRows
import app.pley.android.ui.tv.R
import app.pley.android.ui.tv.kit.LastRowRoom
import app.pley.android.ui.tv.kit.TvRow
import app.pley.android.ui.tv.kit.TvRowColumn
import app.pley.android.ui.tv.kit.rememberFocusMemory
import app.pley.android.ui.tv.library.TvMessage
import app.pley.android.ui.tv.library.upTo
import app.pley.android.ui.tv.shell.LocalTvNavigator
import app.pley.android.ui.tv.shell.failedBody
import app.pley.android.ui.tv.shell.failedTitle

/**
 * Live TV's Recordings view on TV (the web's, playback only), under the
 * page's title and tabs: rows as Home draws them, Recently recorded, Shows
 * and Films, of wide tiles. OK on a recording plays it where it was
 * stopped; on a show, opens its page ([TvRecordedShowScreen]). Recording,
 * keeping and deleting are the web app's.
 *
 * [takeFocus]: the page opened on it, or the channels went (without them,
 * the only view), so its first tile takes focus; chosen from its tab, focus
 * stays there, which [tabFocus] is, for an empty view to leave it on.
 */
@Composable
internal fun TvRecordings(
    takeFocus: Boolean,
    tabFocus: FocusRequester?,
    modifier: Modifier = Modifier,
    vm: LiveRecordingsViewModel = viewModel(factory = LiveRecordingsViewModel.Factory),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val navigator = LocalTvNavigator.current
    val memory = rememberFocusMemory()
    val writer = rememberRecordingWriter()
    val rows = state.rows
    val error = state.error
    Box(modifier.fillMaxSize().testTag(TV_LIVE_RECORDINGS)) {
        when {
            rows == null && error != null -> TvMessage(
                title = failedTitle(error, stringResource(R.string.tv_livetv_recordings_failed)),
                body = failedBody(error),
                action = stringResource(R.string.tv_livetv_retry),
                onAction = vm::retry,
                top = RowsTop,
            )
            rows == null -> SkeletonRow()
            rows.empty -> TvMessage(
                title = stringResource(R.string.tv_livetv_recordings_empty_title),
                body = stringResource(R.string.tv_livetv_recordings_empty_hint),
                top = RowsTop,
                takeFocus = takeFocus,
                focusInstead = tabFocus,
            )
            else -> {
                val models = remember(rows, state.origin, writer) { TvRecordingModels.of(rows, state.origin, writer) }
                // Once the rows have had focus, a new recording, first in its row, leaves it where it is.
                var entered by remember { mutableStateOf(false) }
                TvRowColumn(
                    modifier = Modifier
                        .fillMaxSize()
                        .onFocusChanged { if (it.hasFocus) entered = true }
                        // Up from the rows goes to the Recordings tab, not the nearest of the tabs.
                        .let { if (tabFocus != null) it.upTo(tabFocus) else it },
                    headerY = RowsTop,
                    contentPadding = PaddingValues(top = RowsTop, bottom = RowsBottom),
                ) {
                    models.rows.forEachIndexed { at, row ->
                        item(key = row.key, contentType = "row") {
                            TvRow(
                                rowKey = row.key,
                                title = row.title,
                                tiles = row.tiles,
                                kind = TileKind.Landscape,
                                onOpen = { tile ->
                                    when (row.key) {
                                        SHOWS -> models.shows[tile.id]?.let { navigator.open(PleyKey.RecordedShow(it.group, it.title)) }
                                        else -> models.recordings[tile.id]?.let(vm::play)
                                    }
                                },
                                memory = memory,
                                initialFocus = takeFocus && !entered && at == 0,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** A row of the view: its key, heading and tiles. */
private class TvRecordingRow(val key: String, val title: String, val tiles: List<ArtworkTileModel>)

/** The view's rows as tiles, and what each tile stands for: the recordings by id, the shows by [RecordedShow.tileId]. */
private class TvRecordingModels(val rows: List<TvRecordingRow>, val recordings: Map<Long, LiveRecording>, val shows: Map<Long, RecordedShow>) {
    companion object {
        fun of(rows: RecordingRows, origin: String, writer: TvRecordingWriter): TvRecordingModels {
            val out = buildList {
                if (rows.recent.isNotEmpty()) add(TvRecordingRow(RECENT, writer.recent, rows.recent.map { writer.tile(it, origin) }))
                if (rows.shows.isNotEmpty()) add(TvRecordingRow(SHOWS, writer.shows, rows.shows.map { writer.show(it, origin) }))
                if (rows.films.isNotEmpty()) add(TvRecordingRow(FILMS, writer.films, rows.films.map { writer.tile(it, origin) }))
            }
            return TvRecordingModels(out, (rows.recent + rows.films).associateBy { it.id }, rows.shows.associateBy { it.tileId })
        }
    }
}

/** One row's still skeletons, while the recordings load (design spec §8). */
@Composable
private fun SkeletonRow() {
    val skeleton = rememberSkeleton(animated = false)
    Column(Modifier.padding(start = PleyTv.Gutter, top = RowsTop)) {
        Box(Modifier.size(180.dp, 18.dp).skeleton(skeleton, PleyShape.Badge))
        Spacer(Modifier.height(PleyTv.HeaderToTiles + 8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(TileKind.Landscape.tvGap)) {
            repeat(4) { Box(Modifier.size(TileKind.Landscape.tvWidth, TileKind.Landscape.tvHeight).skeleton(skeleton, PleyShape.TileTv)) }
        }
    }
}

/**
 * A show's page in Recordings on TV: its title at (96, 27) and how many
 * episodes it has, then its episodes newest first as the item page's
 * episode row, each playing where it was stopped. Back goes back to the
 * Recordings view, on the show's tile. Once the show has nothing left, its
 * last recording deleted, the page closes, back to the Recordings view.
 */
@Composable
internal fun TvRecordedShowScreen(
    group: String,
    /** The show's title as its tile had it, shown while it has no episodes to say. */
    title: String,
    vm: RecordedShowViewModel = viewModel(key = "recorded:$group", factory = RecordedShowViewModel.factory(group)),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val navigator = LocalTvNavigator.current
    val memory = rememberFocusMemory()
    val writer = rememberRecordingWriter()
    val show = state.show
    val error = state.error
    // Deleted while the page was open, or by the time it was brought back after the system ended the app.
    val gone = state.loaded && show == null
    LaunchedEffect(gone) { if (gone) navigator.close(PleyKey.RecordedShow(group, title)) }
    Column(Modifier.fillMaxSize().testTag(TV_LIVE_RECORDED_SHOW)) {
        Column(Modifier.fillMaxWidth().padding(start = PleyTv.Gutter, end = TvSafeArea.Horizontal, top = TvSafeArea.Vertical)) {
            BasicText(
                show?.title ?: title,
                style = PleyType.Tv.PageTitle.copy(color = PleyColors.Fg),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.semantics { heading() },
            )
            if (show != null) {
                BasicText(writer.episodes(show.count), style = PleyType.Tv.Body.copy(color = PleyColors.Muted), modifier = Modifier.padding(top = 4.dp))
            }
        }
        when {
            show == null && error != null -> TvMessage(
                title = failedTitle(error, stringResource(R.string.tv_livetv_recordings_failed)),
                body = failedBody(error),
                action = stringResource(R.string.tv_livetv_retry),
                onAction = vm::retry,
                top = 24.dp,
            )
            show == null -> Unit
            else -> {
                val tiles = remember(show, state.origin, writer) { show.episodes.map { writer.episodeTile(it, state.origin) } }
                val byId = remember(show) { show.episodes.associateBy { it.id } }
                Spacer(Modifier.height(40.dp))
                TvRow(
                    rowKey = EPISODES,
                    title = null,
                    tiles = tiles,
                    kind = TileKind.Episode,
                    onOpen = { tile -> byId[tile.id]?.let(vm::play) },
                    memory = memory,
                    initialFocus = true,
                )
            }
        }
    }
}

/**
 * What the recordings' tiles say, in the language shown: the episode as
 * Live TV writes it ("S1 E2"), the day as its guide does (Today,
 * Yesterday, "Sat 5 Dec"), the counts and lengths as the libraries do.
 * Made again when the language or the date format changes.
 */
@Composable
private fun rememberRecordingWriter(): TvRecordingWriter {
    val resources = LocalResources.current
    val words = formatWords()
    val dates = dateTimes()
    val captions = rememberCaptionFit()
    // The day a recording was made is told against today, as the guide tells its programs'.
    return remember(resources, words, dates, captions) { TvRecordingWriter(resources, words, dates, captions, System.currentTimeMillis() / 1000) }
}

/** The same lines as the phone's: Live TV's rules for a recording's tile (packages/tv's recordings). */
private class TvRecordingWriter(
    private val resources: Resources,
    private val words: FormatWords,
    private val dates: DateTimeWriter,
    private val captions: CaptionFit,
    private val now: Long,
) {
    val recent: String = resources.getString(R.string.tv_livetv_recordings_recent)
    val shows: String = resources.getString(R.string.tv_livetv_recordings_shows)
    val films: String = resources.getString(R.string.tv_livetv_recordings_films)

    /** "S1 E2", "E2", or `null` when the guide numbers no episode. */
    private fun episode(r: LiveRecording): String? {
        val episode = r.episode ?: return null
        val season = r.season ?: return resources.getString(R.string.tv_livetv_episode_only, episode)
        return resources.getString(R.string.tv_livetv_episode, season, episode)
    }

    private fun day(seconds: Long): String = when (LiveTv.daysApart(seconds, now)) {
        0L -> resources.getString(R.string.tv_livetv_today)
        -1L -> resources.getString(R.string.tv_livetv_yesterday)
        else -> dates.date(seconds, DateForm.Weekday)
    }

    private fun subtitle(r: LiveRecording): String? = r.subtitle?.takeIf { it.isNotBlank() }

    /**
     * The day; for a recording with neither an episode's number nor a
     * subtitle, the time it aired too, which alone tells it from the day's
     * others.
     */
    private fun aired(r: LiveRecording): String =
        if (episode(r) == null && subtitle(r) == null) line(day(r.start), dates.time(r.start)) else day(r.start)

    /** [parts], those that say something, on one line. */
    private fun line(vararg parts: String): String = parts.filter { it.isNotEmpty() }.joinToString(" · ")

    /** Under a tile's title: the episode and its subtitle, else the subtitle, else its channel and when it [aired]. */
    private fun line(r: LiveRecording): String {
        val episode = episode(r)
        val subtitle = subtitle(r)
        return when {
            episode != null -> listOfNotNull(episode, subtitle).joinToString(" · ")
            subtitle != null -> subtitle
            else -> line(r.channelName, aired(r))
        }
    }

    /** "2 episodes", in the language's digits. */
    fun episodes(count: Int): String = formatCount(Counted.Episodes, count, words)

    private fun resumes(r: LiveRecording): Boolean = !r.watched && r.positionMs > 0

    private fun image(r: LiveRecording, origin: String): ArtworkImage? =
        r.itemId?.let { ArtworkImage(listOf(ArtworkCandidates.itemImage(it, ArtworkKind.Thumb, origin))) }

    /** A tile of [kind]; in one too narrow for [line], the channel's name is shortened before when it [aired] is cut. */
    private fun model(r: LiveRecording, origin: String, title: String, line: String, kind: TileKind): ArtworkTileModel {
        val state = when {
            resumes(r) -> spokenTimeLeft(r.positionMs, r.durationMs, words)
            r.watched -> words.watched
            else -> null
        }
        return ArtworkTileModel(
            id = r.id,
            title = title,
            subtitle = captions.fit(line, kept = " · " + aired(r), width = kind.tvWidth),
            image = image(r, origin),
            progress = if (resumes(r)) progressFraction(r.positionMs, r.durationMs) else 0f,
            watched = r.watched,
            description = listOfNotNull(title, line.takeIf { it.isNotEmpty() }, state).joinToString(", "),
            mark = MarkGlyph.of(if (r.film) ItemKind.Movie else ItemKind.Episode),
        )
    }

    /** A recording's tile in the view: its title, and its line. */
    fun tile(r: LiveRecording, origin: String): ArtworkTileModel = model(r, origin, r.title, line(r), TileKind.Landscape)

    /**
     * A recording's tile on its show's page, as an episode's: its episode
     * and subtitle (else its title), then its channel, when it [aired] and
     * how long it is (or is left): the day tells episodes apart, so it
     * comes before the length, should the line be cut.
     */
    fun episodeTile(r: LiveRecording, origin: String): ArtworkTileModel {
        val title = listOfNotNull(episode(r), subtitle(r)).joinToString(" · ").ifEmpty { r.title }
        val length = if (resumes(r)) formatTimeLeft(r.positionMs, r.durationMs, words) else formatRuntime(r.durationMs, words)
        return model(r, origin, title, line(r.channelName, aired(r), length), TileKind.Episode)
    }

    /** A show's tile: its newest recording's picture, its title, "N episodes", and how many aren't watched as the count badge. */
    fun show(s: RecordedShow, origin: String): ArtworkTileModel {
        val count = episodes(s.count)
        return ArtworkTileModel(
            id = s.tileId,
            title = s.title,
            subtitle = count,
            image = image(s.latest, origin),
            watched = s.unwatched == 0,
            unwatched = s.unwatched,
            description = listOf(s.title, count).joinToString(", "),
            mark = MarkGlyph.Shows,
        )
    }
}

/** Where the view's rows begin under the page's title and tabs, and their focused row's header line. */
private val RowsTop = 80.dp

/** Room under the last row, so it too comes up to [RowsTop]. */
private val RowsBottom = LastRowRoom + PleyTv.FocusedRowHeaderY - RowsTop

private const val RECENT = "recordings.recent"
private const val SHOWS = "recordings.shows"
private const val FILMS = "recordings.films"
private const val EPISODES = "episode"

internal const val TV_LIVE_RECORDINGS = "pley.tv.live.recordings"
internal const val TV_LIVE_RECORDED_SHOW = "pley.tv.live.recordings.show"
