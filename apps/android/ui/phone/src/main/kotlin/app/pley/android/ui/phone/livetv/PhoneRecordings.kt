package app.pley.android.ui.phone.livetv

import android.content.res.Resources
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyPhone
import app.pley.android.designsystem.PleyShape
import app.pley.android.designsystem.icon.Icon
import app.pley.android.designsystem.icon.PleyIcons
import app.pley.android.designsystem.image.ArtworkCandidates
import app.pley.android.designsystem.image.ArtworkImage
import app.pley.android.designsystem.image.ArtworkKind
import app.pley.android.designsystem.image.MarkGlyph
import app.pley.android.designsystem.text.dateTimes
import app.pley.android.designsystem.text.formatWords
import app.pley.android.designsystem.tile.ArtworkTile
import app.pley.android.designsystem.tile.ArtworkTileModel
import app.pley.android.designsystem.tile.TileKind
import app.pley.android.designsystem.tile.TileStyle
import app.pley.android.designsystem.tile.rememberSkeleton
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
import app.pley.android.ui.phone.R
import app.pley.android.ui.phone.kit.EmptyState
import app.pley.android.ui.phone.kit.ErrorState
import app.pley.android.ui.phone.kit.HubRow
import app.pley.android.ui.phone.kit.HubRowModel
import app.pley.android.ui.phone.kit.PleyTopAppBar
import app.pley.android.ui.phone.shell.LocalPhoneNavigator
import app.pley.android.ui.phone.theme.LocalPhoneMetrics

/**
 * Live TV's Recordings view on phones (the web's, playback only): rows as
 * Home draws them, Recently recorded, Shows and Films, of wide tiles. A
 * recording plays where it was stopped; a show opens its page
 * ([PhoneRecordedShowScreen]). Recording, keeping and deleting are the
 * web app's.
 */
@Composable
internal fun PhoneRecordings(modifier: Modifier = Modifier, vm: LiveRecordingsViewModel = viewModel(factory = LiveRecordingsViewModel.Factory)) {
    val state by vm.state.collectAsStateWithLifecycle()
    val navigator = LocalPhoneNavigator.current
    val skeleton = rememberSkeleton(animated = true)
    val writer = rememberRecordingWriter()
    val rows = state.rows
    Box(modifier.fillMaxSize().testTag(LIVE_TV_RECORDINGS)) {
        when {
            rows == null && state.error != null -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                ErrorState(stringResource(R.string.livetv_recordings_failed), state.error!!, onRetry = vm::retry)
            }
            rows == null -> Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(RowGap)) {
                HubRow(HubRowModel(RECENT, stringResource(R.string.livetv_recordings_recent), TileKind.Landscape, null), onOpen = { }, skeleton = skeleton)
            }
            rows.empty -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(top = 32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                EmptyState(
                    title = stringResource(R.string.livetv_recordings_empty_title),
                    body = stringResource(R.string.livetv_recordings_empty_hint),
                    icon = PleyIcons.TvMinimal,
                )
            }
            else -> {
                val models = remember(rows, state.origin, writer) { RecordingModels.of(rows, state.origin, writer) }
                LazyColumn(
                    Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(top = 16.dp, bottom = PleyPhone.SectionGap),
                    verticalArrangement = Arrangement.spacedBy(RowGap),
                ) {
                    items(models.rows, key = { it.key }, contentType = { "row" }) { row ->
                        HubRow(
                            row,
                            onOpen = { tile ->
                                when (row.key) {
                                    SHOWS -> models.shows[tile.id]?.let { navigator.open(PleyKey.RecordedShow(it.group, it.title)) }
                                    else -> models.recordings[tile.id]?.let(vm::play)
                                }
                            },
                            skeleton = skeleton,
                        )
                    }
                }
            }
        }
    }
}

/** The view's rows as tiles, and what each tile stands for: the recordings by id, the shows by [RecordedShow.tileId]. */
private class RecordingModels(val rows: List<HubRowModel>, val recordings: Map<Long, LiveRecording>, val shows: Map<Long, RecordedShow>) {
    companion object {
        fun of(rows: RecordingRows, origin: String, writer: RecordingWriter): RecordingModels {
            val out = buildList {
                if (rows.recent.isNotEmpty()) add(HubRowModel(RECENT, writer.recent, TileKind.Landscape, rows.recent.map { writer.tile(it, origin) }))
                if (rows.shows.isNotEmpty()) add(HubRowModel(SHOWS, writer.shows, TileKind.Landscape, rows.shows.map { writer.show(it, origin) }))
                if (rows.films.isNotEmpty()) add(HubRowModel(FILMS, writer.films, TileKind.Landscape, rows.films.map { writer.tile(it, origin) }))
            }
            val recordings = (rows.recent + rows.films).associateBy { it.id }
            return RecordingModels(out, recordings, rows.shows.associateBy { it.tileId })
        }
    }
}

/**
 * A show's page in Recordings: its title, how many episodes, and its
 * episodes newest first as the item page lists a season's, each playing
 * where it was stopped. Once the show has nothing left, its last recording
 * deleted, the page closes, back to the Recordings view.
 */
@Composable
internal fun PhoneRecordedShowScreen(
    group: String,
    /** The show's title as its tile had it, shown while it has no episodes to say. */
    title: String,
    vm: RecordedShowViewModel = viewModel(key = "recorded:$group", factory = RecordedShowViewModel.factory(group)),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val navigator = LocalPhoneNavigator.current
    val metrics = LocalPhoneMetrics.current
    val writer = rememberRecordingWriter()
    val show = state.show
    // Deleted while the page was open, or by the time it was brought back after the system ended the app.
    val gone = state.loaded && show == null
    LaunchedEffect(gone) { if (gone) navigator.close(PleyKey.RecordedShow(group, title)) }
    Column(Modifier.fillMaxSize().testTag(LIVE_TV_RECORDED_SHOW)) {
        PleyTopAppBar(title = show?.title ?: title, onBack = navigator::back)
        when {
            show == null && state.error != null -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                ErrorState(stringResource(R.string.livetv_recordings_failed), state.error!!, onRetry = vm::retry)
            }
            show == null -> Unit
            else -> LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = metrics.marginStart, end = metrics.marginEnd, bottom = PleyPhone.SectionGap),
            ) {
                item(key = "count", contentType = "count") {
                    Text(writer.episodes(show.count), style = MaterialTheme.typography.bodyMedium, color = PleyColors.Muted, modifier = Modifier.padding(bottom = 8.dp))
                }
                items(show.episodes, key = { it.id }, contentType = { "episode" }) { recording ->
                    RecordedEpisodeRow(recording, state.origin, writer, onPlay = { vm.play(recording) })
                }
            }
        }
    }
}

/**
 * An episode on a show's page, as the item page's episode rows: its 128 by
 * 72 still with its progress or tick and a play circle, then its episode
 * and subtitle, and its channel, its day and how long it is. Tapping it
 * plays it.
 */
@Composable
private fun RecordedEpisodeRow(recording: LiveRecording, origin: String, writer: RecordingWriter, onPlay: () -> Unit) {
    val still = remember(recording, origin, writer) { writer.still(recording, origin) }
    val title = writer.episodeTitle(recording)
    val line = writer.episodeLine(recording)
    val play = stringResource(R.string.item_play_named, title)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(PleyShape.Control)
            .clickable(role = Role.Button, onClickLabel = play, onClick = onPlay)
            .padding(vertical = 8.dp)
            .testTag(LIVE_TV_RECORDING + recording.id),
        verticalAlignment = Alignment.Top,
    ) {
        Box(Modifier.width(EpisodeStill).aspectRatio(16f / 9f).clip(PleyShape.TilePhone), contentAlignment = Alignment.Center) {
            ArtworkTile(still, TileKind.Episode, TileStyle.Phone, Modifier.matchParentSize())
            Box(Modifier.size(32.dp).background(PleyColors.OnArt, PleyShape.Circle), contentAlignment = Alignment.Center) {
                Icon(PleyIcons.Play, contentDescription = null, size = 16.dp, tint = PleyColors.Fg)
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f).padding(top = 2.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = PleyColors.Fg, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (line.isNotEmpty()) Text(line, style = MaterialTheme.typography.bodySmall, color = PleyColors.Muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/**
 * What the recordings' tiles and rows say, in the language shown: the
 * episode as Live TV writes it ("S1 E2"), the day as its guide does
 * (Today, Yesterday, "Sat 5 Dec"), the counts and lengths as the
 * libraries do. Made again when the language or the date format changes.
 */
@Composable
private fun rememberRecordingWriter(): RecordingWriter {
    val resources = LocalResources.current
    val words = formatWords()
    val dates = dateTimes()
    // The day a recording was made is told against today, as the guide tells its programs'.
    return remember(resources, words, dates) { RecordingWriter(resources, words, dates, System.currentTimeMillis() / 1000) }
}

private class RecordingWriter(private val resources: Resources, private val words: FormatWords, private val dates: DateTimeWriter, private val now: Long) {
    val recent: String = resources.getString(R.string.livetv_recordings_recent)
    val shows: String = resources.getString(R.string.livetv_recordings_shows)
    val films: String = resources.getString(R.string.livetv_recordings_films)

    /** "S1 E2", "E2", or `null` when the guide numbers no episode. */
    private fun episode(r: LiveRecording): String? {
        val episode = r.episode ?: return null
        val season = r.season ?: return resources.getString(R.string.livetv_episode_only, episode)
        return resources.getString(R.string.livetv_episode, season, episode)
    }

    private fun day(seconds: Long): String = when (LiveTv.daysApart(seconds, now)) {
        0L -> resources.getString(R.string.livetv_today)
        -1L -> resources.getString(R.string.livetv_yesterday)
        else -> dates.date(seconds, DateForm.Weekday)
    }

    private fun subtitle(r: LiveRecording): String? = r.subtitle?.takeIf { it.isNotBlank() }

    /**
     * The channel and the day; for a recording with neither an episode's
     * number nor a subtitle, the time it aired too, which alone tells it
     * from the day's others.
     */
    private fun aired(r: LiveRecording): String {
        val time = if (episode(r) == null && subtitle(r) == null) dates.time(r.start) else ""
        return listOf(r.channelName, day(r.start), time).filter { it.isNotEmpty() }.joinToString(" · ")
    }

    /** Under a tile's title: the episode and its subtitle, else the subtitle, else when it [aired]. */
    fun line(r: LiveRecording): String {
        val episode = episode(r)
        return when {
            episode != null -> listOfNotNull(episode, subtitle(r)).joinToString(" · ")
            subtitle(r) != null -> subtitle(r)!!
            else -> aired(r)
        }
    }

    /** "2 episodes", in the language's digits. */
    fun episodes(count: Int): String = formatCount(Counted.Episodes, count, words)

    /** An episode's own name on its show's page: its episode and subtitle, else the recording's title. */
    fun episodeTitle(r: LiveRecording): String = listOfNotNull(episode(r), subtitle(r)).joinToString(" · ").ifEmpty { r.title }

    /** Under it: when it [aired], which tells episodes apart, then how long it is (or is left). */
    fun episodeLine(r: LiveRecording): String = listOf(aired(r), length(r)).filter { it.isNotEmpty() }.joinToString(" · ")

    private fun resumes(r: LiveRecording): Boolean = !r.watched && r.positionMs > 0

    private fun length(r: LiveRecording): String = if (resumes(r)) formatTimeLeft(r.positionMs, r.durationMs, words) else formatRuntime(r.durationMs, words)

    private fun image(r: LiveRecording, origin: String): ArtworkImage? =
        r.itemId?.let { ArtworkImage(listOf(ArtworkCandidates.itemImage(it, ArtworkKind.Thumb, origin))) }

    /** A recording's tile: its picture, title and line, how far it was watched or its tick. */
    fun tile(r: LiveRecording, origin: String): ArtworkTileModel {
        val line = line(r)
        val state = when {
            resumes(r) -> spokenTimeLeft(r.positionMs, r.durationMs, words)
            r.watched -> words.watched
            else -> null
        }
        return ArtworkTileModel(
            id = r.id,
            title = r.title,
            subtitle = line,
            image = image(r, origin),
            progress = if (resumes(r)) progressFraction(r.positionMs, r.durationMs) else 0f,
            watched = r.watched,
            description = listOfNotNull(r.title, line.takeIf { it.isNotEmpty() }, state).joinToString(", "),
            mark = MarkGlyph.of(if (r.film) ItemKind.Movie else ItemKind.Episode),
        )
    }

    /** An episode's still on its show's page: the tile, saying only what the words beside it don't, that it was watched. */
    fun still(r: LiveRecording, origin: String): ArtworkTileModel = tile(r, origin).copy(description = if (r.watched) words.watched else "")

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

private val RowGap = PleyPhone.SectionGap - 6.dp

/** The item page's episode stills are as wide. */
private val EpisodeStill = 128.dp

private const val RECENT = "recordings.recent"
private const val SHOWS = "recordings.shows"
private const val FILMS = "recordings.films"

internal const val LIVE_TV_RECORDINGS = "pley.live.recordings"
internal const val LIVE_TV_RECORDED_SHOW = "pley.live.recordings.show"
internal const val LIVE_TV_RECORDING = "pley.live.recording."
