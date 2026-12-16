package app.pley.android.ui.tv.player

import android.graphics.Bitmap
import android.view.KeyEvent as AndroidKeyEvent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import app.pley.android.data.Settings
import app.pley.android.data.SubtitleFont
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyElevation
import app.pley.android.designsystem.PleyMotion
import app.pley.android.designsystem.PleyShape
import app.pley.android.designsystem.PleyType
import app.pley.android.designsystem.TvSafeArea
import app.pley.android.designsystem.icon.PleyIcons
import app.pley.android.designsystem.reducedMotion
import app.pley.android.designsystem.text.shownLocale
import app.pley.android.player.PlaybackController
import app.pley.android.player.PlaybackSpeeds
import app.pley.android.player.PlayerUiState
import app.pley.android.player.SubtitleSearchUi
import app.pley.android.player.engine.EngineState
import app.pley.android.player.subtitles.CaptionLook
import app.pley.android.player.subtitles.CaptionPreview
import app.pley.android.player.subtitles.chosen
import app.pley.android.player.subtitles.rememberStyleDraft
import app.pley.android.ui.tv.R
import app.pley.android.ui.tv.item.FactLine
import app.pley.android.ui.tv.item.MediaFacts
import app.pley.android.ui.tv.item.PanelHeading
import app.pley.android.ui.tv.item.PanelRow
import app.pley.android.ui.tv.kit.focusRow
import app.pley.android.ui.tv.settings.fontLabel
import app.pley.android.ui.tv.settings.raiseLabel
import kotlinx.coroutines.launch
import java.text.NumberFormat
import java.util.Locale
import kotlin.math.abs

/**
 * The player's side panels (design spec §2.7): Subtitles (with Sync while
 * the subtitles chosen can move, then Style while they are text, when
 * [onSubtitleStyle] saves it, and Find subtitles… while the file streams
 * from a server that can search), Style, Find subtitles' results, Audio (with the audio
 * delay), Quality, Speed and Info. 360 dp (Info and Style 440 dp) from the right edge, full height, surface2
 * with 16 dp left corners. It slides in on its own layer over 200 ms (in
 * place with reduced motion) and the scrim behind it fades by its color
 * while drawing, so no layer covers the video. Focus starts on the current
 * choice and stays inside; choosing closes the panel, and Back does too.
 */
@Composable
internal fun BoxScope.TvPlayerPanels(
    ui: TvPlayerUi,
    state: State<PlayerUiState>,
    engine: State<EngineState?>,
    controller: PlaybackController,
    captionLook: CaptionLook = CaptionLook(),
    onSubtitleStyle: ((CaptionLook) -> Unit)? = null,
) {
    val palette = PleyColors.palette
    val open = ui.panel != null
    val reduced = reducedMotion()
    val shown by animateFloatAsState(if (open) 1f else 0f, PleyMotion.overlay(reduced), label = "panel")
    val present by remember { derivedStateOf { open || shown > 0f } }
    if (!present) return
    Box(Modifier.fillMaxSize().drawBehind { drawRect(palette.scrim.copy(alpha = palette.scrim.alpha * shown)) })
    val panel = ui.panel ?: ui.lastPanel ?: return
    Box(
        Modifier
            .align(Alignment.CenterEnd)
            .width(if (panel == PlayerPanel.Info || panel == PlayerPanel.Style) INFO_WIDTH else PANEL_WIDTH)
            .fillMaxHeight()
            .graphicsLayer { translationX = (1f - shown) * size.width }
            .clip(RoundedCornerShape(topStart = PleyShape.DialogRadius, bottomStart = PleyShape.DialogRadius))
            .drawBehind {
                drawRect(palette.surface2)
                drawRect(palette.border, size = androidx.compose.ui.geometry.Size(size.width, PleyElevation.Level2Hairline.toPx()))
            }
            .testTag(TAG_PANEL)
            // Focus stays in the panel until it closes.
            .focusProperties { onExit = { if (ui.panel != null) cancelFocusChange() } }
            .focusGroup()
            .padding(start = 24.dp, end = TvSafeArea.Horizontal, top = TvSafeArea.Vertical, bottom = TvSafeArea.Vertical),
    ) {
        when (panel) {
            PlayerPanel.Info -> InfoPanel(state, engine, ui)
            PlayerPanel.Style -> if (onSubtitleStyle != null) StylePanel(state, ui, controller, captionLook, onSubtitleStyle)
            else -> ChoicePanel(panel, state, ui, controller, onSubtitleStyle != null, captionLook)
        }
    }
}

/** A list of choices, the current one ticked and focused first. */
@Composable
private fun ChoicePanel(
    panel: PlayerPanel,
    state: State<PlayerUiState>,
    ui: TvPlayerUi,
    controller: PlaybackController,
    styleSaved: Boolean,
    captionLook: CaptionLook = CaptionLook(),
) {
    val s by remember(state) { derivedStateOf { PanelData.of(state.value) } }
    val focus = ui.requester(PlayerFocus.Panel)
    val title = stringResource(
        when (panel) {
            PlayerPanel.Subtitles -> R.string.tv_player_subtitles
            PlayerPanel.Audio -> R.string.tv_player_audio
            PlayerPanel.Quality -> R.string.tv_player_quality
            PlayerPanel.Info -> R.string.tv_player_info_title
            PlayerPanel.Speed -> R.string.tv_player_speed
            PlayerPanel.FindSubtitles -> R.string.tv_player_find_subtitles
            PlayerPanel.Style -> R.string.tv_player_style
        },
    )
    val original = stringResource(R.string.tv_player_play_original)
    val originalHint = stringResource(R.string.tv_player_play_original_hint)
    val styleLabel = stringResource(R.string.tv_player_style)
    val sizeNow = stringResource(SubtitleSizeLabels[sizeIndex(captionLook.textFraction)])
    val findSubtitles = stringResource(R.string.tv_player_find_subtitles)
    val searching = stringResource(R.string.tv_player_searching)
    val adding = stringResource(R.string.tv_player_adding)
    val locale = shownLocale()
    // Each panel's own list: its current choice may be further down than shows.
    val list = remember(panel) { LazyListState() }
    LaunchedEffect(panel, ui.panel != null) {
        if (ui.panel != null) {
            withFrameNanos { }
            list.focusRow(focus)
        }
    }
    if (panel == PlayerPanel.FindSubtitles) {
        // The search moves on (results, a refusal): focus goes to what shows; added, the panel closes.
        val stage = s.subtitleSearch?.let { it::class }
        val began = remember { BooleanArray(1) }
        LaunchedEffect(stage) {
            if (ui.panel != PlayerPanel.FindSubtitles) return@LaunchedEffect
            if (stage == null) {
                if (began[0]) ui.closePanel()
                return@LaunchedEffect
            }
            began[0] = true
            withFrameNanos { }
            list.focusRow(focus)
        }
    }
    LazyColumn(Modifier.fillMaxSize(), state = list) {
        item(key = "title") { PanelTitle(title) }
        when (panel) {
            PlayerPanel.Subtitles -> {
                if (s.subtitleSync) {
                    item(key = "sync") { SyncRow(s.subtitleOffsetMs, onChange = { controller.setSubtitleOffset(it) }) }
                }
                // Pictures keep their own look, and subtitles off have none.
                val styleRow = styleSaved && s.subtitleStyled
                // Back from Style: focus returns to its row.
                val backFromStyle = styleRow && ui.cameFrom == PlayerPanel.Style
                if (styleRow) {
                    item(key = "style") {
                        PanelRow(
                            styleLabel,
                            onClick = { ui.openPanel(PlayerPanel.Style) },
                            opens = sizeNow,
                            focusRequester = if (backFromStyle) focus else null,
                            modifier = Modifier.testTag(TAG_STYLE_ROW),
                        )
                    }
                }
                choices(
                    s.subtitles.map { Row(it.label, it.selected, null) },
                    focus.takeUnless { backFromStyle },
                ) { i ->
                    controller.selectSubtitle(s.subtitles[i].index)
                    ui.closePanel()
                }
                if (s.canFindSubtitles) {
                    item(key = "find") {
                        PanelRow(
                            findSubtitles,
                            onClick = {
                                controller.searchSubtitles()
                                ui.openPanel(PlayerPanel.FindSubtitles)
                            },
                            icon = PleyIcons.Search,
                            focusRequester = if (s.subtitles.isEmpty()) focus else null,
                        )
                    }
                }
            }
            PlayerPanel.FindSubtitles -> when (val search = s.subtitleSearch) {
                null, SubtitleSearchUi.Searching -> item(key = "searching") { PanelNote(searching, Modifier.focusRequester(focus).focusable()) }
                is SubtitleSearchUi.Unavailable -> item(key = "unavailable") { PanelNote(search.message, Modifier.focusRequester(focus).focusable()) }
                is SubtitleSearchUi.Found -> {
                    search.message?.let { message -> item(key = "nothing") { PanelNote(message, Modifier.focusRequester(focus).focusable()) } }
                    choices(search.results.map { Row(it.label, false, it.hint) }, focus) { i -> controller.addFoundSubtitle(search.results[i].id) }
                }
                is SubtitleSearchUi.Adding -> choices(
                    search.results.map { Row(it.label, false, if (it.id == search.id) adding else it.hint) },
                    focus,
                ) { }
            }
            PlayerPanel.Speed -> {
                s.speedNote?.let { note -> item(key = "note") { PanelNote(note) } }
                choices(PlaybackSpeeds.ALL.map { Row(PlaybackSpeeds.label(it, locale), it == s.speed, null) }, focus) { i ->
                    controller.setSpeed(PlaybackSpeeds.ALL[i])
                    ui.closePanel()
                }
            }
            PlayerPanel.Audio -> {
                item(key = "delay") { AudioDelayRow(s.audioDelayMs, onChange = { controller.setAudioDelay(it) }) }
                choices(s.audio.map { Row(it.label, it.selected, null) }, focus) { i ->
                    s.audio[i].index?.let(controller::selectAudio)
                    ui.closePanel()
                }
            }
            PlayerPanel.Quality -> {
                s.note?.let { note -> item(key = "note") { PanelNote(note) } }
                if (s.canPlayOriginal) {
                    item(key = "original") {
                        PanelRow(original, onClick = {
                            controller.playOriginal()
                            ui.closePanel()
                        }, supporting = originalHint, icon = PleyIcons.RotateCcw)
                    }
                }
                choices(s.qualities.map { Row(it.label, it.selected, it.hint) }, focus) { i ->
                    controller.selectQuality(s.qualities[i].id)
                    ui.closePanel()
                }
            }
            PlayerPanel.Info, PlayerPanel.Style -> Unit
        }
    }
}

private data class Row(val label: String, val checked: Boolean, val supporting: String?)

/** Small, Normal, Large and Huge: [Settings.SUBTITLE_SIZES]'s names. */
private val SubtitleSizeLabels = listOf(
    R.string.tv_settings_size_small,
    R.string.tv_settings_size_medium,
    R.string.tv_settings_size_large,
    R.string.tv_settings_size_largest,
)

/** Which of [Settings.SUBTITLE_SIZES] [fraction] is (the nearest). */
private fun sizeIndex(fraction: Float): Int = Settings.SUBTITLE_SIZES.indices.minBy { abs(Settings.SUBTITLE_SIZES[it] - fraction) }

/**
 * Style, opened from Subtitles' Style row: the subtitles' look over the
 * picture at the playhead (a gradient until the seek previews are made),
 * at the size and height they take on this screen, held above its rows:
 * size, background, font (each named in its own), position and
 * brightness. Left and Right step a row, OK moves it on (round again
 * after the last). They are Settings' own, saved for every video ([onStyle]),
 * and the subtitles behind the panel change too. Should the subtitles
 * stop being text (the next episode's are pictures), Subtitles comes back.
 */
@Composable
private fun StylePanel(state: State<PlayerUiState>, ui: TvPlayerUi, controller: PlaybackController, look: CaptionLook, onStyle: (CaptionLook) -> Unit) {
    val styled by remember(state) { derivedStateOf { state.value.subtitleStyled } }
    LaunchedEffect(styled) {
        if (!styled && ui.panel == PlayerPanel.Style) ui.openPanel(PlayerPanel.Subtitles)
    }
    val thumbnails by remember(state) { derivedStateOf { state.value.hasThumbnails } }
    var frame by remember { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(thumbnails) {
        if (thumbnails) frame = controller.thumbnail(state.value.positionMs) ?: frame
    }
    val focus = ui.requester(PlayerFocus.Panel)
    LaunchedEffect(ui.panel) {
        if (ui.panel == PlayerPanel.Style) {
            withFrameNanos { }
            runCatching { focus.requestFocus() }
        }
    }
    // Steps build on the last one, not on the settings' answer or what is drawn yet: a held key's steps all count.
    val draft = rememberStyleDraft(look, same = { a, b -> a.copy(custom = false) == b.copy(custom = false) }, save = onStyle)
    fun pick(change: (CaptionLook) -> CaptionLook) = draft.pick(change(draft.value).chosen())
    val screen = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() }
    val locale = shownLocale()
    val fonts = remember { CaptionLook.fonts() }
    Column(Modifier.fillMaxSize().testTag(TAG_STYLE_PANEL)) {
        PanelTitle(stringResource(R.string.tv_player_style))
        CaptionPreview(
            text = stringResource(R.string.tv_player_style_sample),
            look = draft.value,
            screenHeight = screen,
            bottomPadding = SUBTITLES_BOTTOM - TvSafeArea.Vertical,
            frame = frame,
            animate = !reducedMotion(),
            modifier = Modifier
                .padding(top = 4.dp, bottom = 12.dp)
                .fillMaxWidth()
                .border(PleyElevation.Level2Hairline, PleyColors.Border, PleyShape.Control)
                // The picture ends under the edge, not at its outside, where it would show through the corners.
                .padding(PleyElevation.Level2Hairline / 2)
                .clip(PleyShape.Control)
                .clearAndSetSemantics {},
        )
        Column(Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState())) {
            StyleRow(
                stringResource(R.string.tv_player_style_size),
                SubtitleSizeLabels.map { stringResource(it) },
                { sizeIndex(draft.value.textFraction) },
                TAG_STYLE_SIZE,
                Modifier.focusRequester(focus),
            ) { i -> pick { it.copy(textFraction = Settings.SUBTITLE_SIZES[i]) } }
            StyleRow(
                stringResource(R.string.tv_player_style_background),
                listOf(stringResource(R.string.tv_settings_background_none), stringResource(R.string.tv_settings_background_box)),
                { if (draft.value.box) 1 else 0 },
                TAG_STYLE_BACKGROUND,
            ) { i -> pick { it.copy(box = i == 1) } }
            StyleRow(
                stringResource(R.string.tv_player_style_font),
                fonts.map { stringResource(fontLabel(it)) },
                { fonts.indexOf(draft.value.font).coerceAtLeast(0) },
                TAG_STYLE_FONT,
                fonts = remember(fonts) { fonts.map(CaptionLook::labelFamily) },
            ) { i -> pick { it.copy(font = fonts[i]) } }
            StyleRow(
                stringResource(R.string.tv_player_style_position),
                Settings.SUBTITLE_RAISES.map { stringResource(raiseLabel(it)) },
                { Settings.SUBTITLE_RAISES.indices.minBy { abs(Settings.SUBTITLE_RAISES[it] - draft.value.raise) } },
                TAG_STYLE_POSITION,
            ) { i -> pick { it.copy(raise = Settings.SUBTITLE_RAISES[i]) } }
            StyleRow(
                stringResource(R.string.tv_player_style_brightness),
                Settings.SUBTITLE_BRIGHTNESSES.map { brightnessLabel(it, locale) },
                { Settings.SUBTITLE_BRIGHTNESSES.indices.minBy { abs(Settings.SUBTITLE_BRIGHTNESSES[it] - draft.value.brightness) } },
                TAG_STYLE_BRIGHTNESS,
            ) { i -> pick { it.copy(brightness = Settings.SUBTITLE_BRIGHTNESSES[i]) } }
        }
    }
}

/**
 * One of Style's settings: Left and Right step through [labels] (no further
 * than the ends), OK moves on and round, from [index], read as a key comes.
 */
@Composable
private fun StyleRow(
    title: String,
    labels: List<String>,
    index: () -> Int,
    tag: String,
    modifier: Modifier = Modifier,
    fonts: List<FontFamily?>? = null,
    onPick: (Int) -> Unit,
) = StepRow(
    title = title,
    hint = null,
    value = labels[index()],
    onStep = { step -> (index() + step).takeIf { it in labels.indices }?.let(onPick) },
    onReset = { onPick((index() + 1) % labels.size) },
    tag = tag,
    modifier = modifier,
    valueFont = fonts?.getOrNull(index()),
    canStep = { (index() + it) in labels.indices },
)

/** "85 %": a brightness as the language writes a percentage. */
internal fun brightnessLabel(brightness: Float, locale: Locale): String = NumberFormat.getPercentInstance(locale).format(brightness.toDouble())

/** Rows of [rows]; the checked one (or the first) takes [focus], where given. */
private fun LazyListScope.choices(rows: List<Row>, focus: FocusRequester?, onChoose: (Int) -> Unit) {
    val first = rows.indexOfFirst { it.checked }.takeIf { it >= 0 } ?: 0
    itemsIndexed(rows, key = { i, _ -> "row-$i" }) { i, row ->
        PanelRow(
            row.label,
            onClick = { onChoose(i) },
            checked = row.checked,
            supporting = row.supporting,
            focusRequester = if (i == first) focus else null,
        )
    }
}

/** What the choice panels read, so they recompose with their choices, not with the playhead. */
private data class PanelData(
    val subtitles: List<app.pley.android.player.TrackChoice>,
    val audio: List<app.pley.android.player.TrackChoice>,
    val qualities: List<app.pley.android.player.QualityChoice>,
    val note: String?,
    val canPlayOriginal: Boolean,
    val subtitleSync: Boolean,
    val subtitleStyled: Boolean,
    val subtitleOffsetMs: Long,
    val speed: Float,
    val speedNote: String?,
    val audioDelayMs: Long,
    val canFindSubtitles: Boolean,
    val subtitleSearch: SubtitleSearchUi?,
) {
    companion object {
        fun of(s: PlayerUiState) = PanelData(
            subtitles = s.subtitles,
            audio = s.audio,
            qualities = s.qualities,
            note = s.note,
            canPlayOriginal = s.canPlayOriginal,
            subtitleSync = s.subtitleSync,
            subtitleStyled = s.subtitleStyled,
            subtitleOffsetMs = s.subtitleOffsetMs,
            speed = s.speed,
            speedNote = s.speedNote,
            audioDelayMs = s.audioDelayMs,
            canFindSubtitles = s.canFindSubtitles,
            subtitleSearch = s.subtitleSearch,
        )
    }
}

/**
 * Info, the stats for nerds ([TvReadout]): how the server sends it and
 * why, the file, every stream in play in full, and what this TV does with
 * them (decoders, the display's mode and HDR, frames, buffer, network).
 * Read once a second; Up and Down scroll it.
 */
@Composable
private fun InfoPanel(state: State<PlayerUiState>, engine: State<EngineState?>, ui: TvPlayerUi) {
    val input by rememberReadout(state, engine)
    val resources = LocalResources.current
    val sections = remember(input, resources) { TvReadout.sections(resources, input) }
    ReadoutColumn(sections, waiting = input.details == null, Modifier.focusRequester(ui.requester(PlayerFocus.Panel)))
}

/**
 * Playback details' [sections] under their title, the video player's and
 * the live player's, in a column that takes focus ([modifier] says how)
 * and that Up and Down scroll; "Asking the server…" while [waiting] for
 * how it plays.
 */
@Composable
internal fun ReadoutColumn(sections: List<MediaFacts>, waiting: Boolean, modifier: Modifier = Modifier) {
    val scroll = rememberScrollState()
    val scope = rememberCoroutineScope()
    val step = with(LocalDensity.current) { 96.dp.toPx() }
    Column(
        modifier
            .fillMaxSize()
            .onKeyEvent { event ->
                val native = event.nativeKeyEvent
                if (native.action != AndroidKeyEvent.ACTION_DOWN) return@onKeyEvent false
                when (native.keyCode) {
                    AndroidKeyEvent.KEYCODE_DPAD_DOWN -> {
                        scope.launch { scroll.animateScrollBy(step) }
                        true
                    }
                    AndroidKeyEvent.KEYCODE_DPAD_UP -> {
                        scope.launch { scroll.animateScrollBy(-step) }
                        true
                    }
                    else -> false
                }
            }
            .focusable()
            .verticalScroll(scroll),
    ) {
        PanelTitle(stringResource(R.string.tv_player_info_title))
        if (waiting) PanelNote(stringResource(R.string.tv_player_info_waiting))
        sections.forEach { section ->
            PanelHeading(section.title)
            Column(Modifier.padding(horizontal = 16.dp)) {
                section.facts.forEach { FactLine(it, labelWidth = INFO_LABEL_WIDTH) }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}

/** A MIME type as people know the codec: "video/hevc" is HEVC, "audio/eac3-joc" is E-AC-3 JOC (Atmos). */
internal fun codecName(mime: String): String = when (mime.lowercase(Locale.ROOT)) {
    "video/hevc" -> "HEVC"
    "video/avc" -> "H.264"
    "video/dolby-vision" -> "Dolby Vision"
    "video/av01" -> "AV1"
    "video/x-vnd.on2.vp9" -> "VP9"
    "video/mpeg2" -> "MPEG-2"
    "audio/ac3" -> "AC-3"
    "audio/eac3" -> "E-AC-3"
    "audio/eac3-joc" -> "E-AC-3 JOC (Atmos)"
    "audio/true-hd" -> "TrueHD"
    "audio/vnd.dts" -> "DTS"
    "audio/vnd.dts.hd" -> "DTS-HD"
    "audio/mp4a-latm" -> "AAC"
    "audio/opus" -> "Opus"
    "audio/flac" -> "FLAC"
    "audio/raw" -> "PCM"
    else -> mime.substringAfter('/')
}

@Composable
private fun PanelTitle(text: String) {
    BasicText(text, style = PleyType.Tv.Title.copy(color = PleyColors.Fg), maxLines = 1, modifier = Modifier.padding(start = 16.dp, top = 8.dp, bottom = 8.dp))
}

@Composable
private fun PanelNote(text: String, modifier: Modifier = Modifier) {
    BasicText(text, style = PleyType.Tv.Body.copy(color = PleyColors.Muted), modifier = modifier.padding(horizontal = 16.dp, vertical = 8.dp))
}

private val PANEL_WIDTH = 360.dp

/** Info is wider: its readout has a label column. */
internal val INFO_WIDTH = 440.dp
private val INFO_LABEL_WIDTH = 112.dp

internal const val TAG_PANEL = "pley.tv.player.panel"
internal const val TAG_STYLE_ROW = "pley.tv.player.styleRow"
internal const val TAG_STYLE_PANEL = "pley.tv.player.style"
internal const val TAG_STYLE_SIZE = "pley.tv.player.style.size"
internal const val TAG_STYLE_BACKGROUND = "pley.tv.player.style.background"
internal const val TAG_STYLE_FONT = "pley.tv.player.style.font"
internal const val TAG_STYLE_POSITION = "pley.tv.player.style.position"
internal const val TAG_STYLE_BRIGHTNESS = "pley.tv.player.style.brightness"
