package app.pley.android.player.subtitles

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.text.StaticLayout
import android.text.TextPaint
import android.util.TypedValue
import android.view.accessibility.CaptioningManager
import androidx.annotation.OptIn
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color as ComposeColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.Player
import androidx.media3.common.text.Cue
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.SubtitleView
import app.pley.android.data.Settings
import app.pley.android.data.SubtitleBackground
import app.pley.android.data.SubtitleFont
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * How Pley draws text subtitles (apps/web/src/player/subtitles.ts): white
 * dimmed to [brightness], bold, a dark outline, no box, [textFraction] of
 * the height they are drawn in, in [font], [raise] of the height above the
 * bottom. When the system's captions are on (Settings → Accessibility →
 * Captions), their style and size win, unless [custom]: the person chose
 * Pley's own size, background, font or brightness (design spec §7). The
 * position applies either way.
 */
@Immutable
data class CaptionLook(
    /** The text's height as a share of the area's height: 0.038, 0.048, 0.06 or 0.076. */
    val textFraction: Float = DEFAULT_FRACTION,
    /** A box of 66 % black behind the text. */
    val box: Boolean = false,
    /** Pley's own size, background, font or brightness were chosen: they apply even with the system's captions on. */
    val custom: Boolean = false,
    val font: SubtitleFont = SubtitleFont.Sans,
    /** How far above the bottom, as a share of the height: one of [Settings.SUBTITLE_RAISES]. */
    val raise: Float = 0f,
    /** The text's white dimmed to this share: one of [Settings.SUBTITLE_BRIGHTNESSES]. */
    val brightness: Float = 1f,
) {
    /** The text's colour: white at [brightness]. */
    val textColor: Int get() = (brightness.coerceIn(0f, 1f) * 255).roundToInt().let { Color.rgb(it, it, it) }

    @OptIn(UnstableApi::class)
    internal fun captionStyle(): CaptionStyleCompat = CaptionStyleCompat(
        textColor,
        if (box) BOX_COLOR else Color.TRANSPARENT,
        Color.TRANSPARENT,
        CaptionStyleCompat.EDGE_TYPE_OUTLINE,
        Color.BLACK,
        typeface(font),
    )

    companion object {
        /** "Normal": 4.8 % of the height, as on the web. */
        const val DEFAULT_FRACTION = 0.048f

        /** 66 % black. */
        const val BOX_COLOR = 0xA8000000.toInt()

        /** How subtitles look with [settings] (Settings → Subtitles): the size nearest theirs, and Pley's own style once any was chosen. */
        fun of(settings: Settings): CaptionLook {
            val defaults = Settings()
            return CaptionLook(
                textFraction = Settings.SUBTITLE_SIZES.minBy { abs(it - settings.subtitleSize) },
                box = settings.subtitleBackground == SubtitleBackground.DarkBox,
                custom = settings.subtitleSize != defaults.subtitleSize ||
                    settings.subtitleBackground != defaults.subtitleBackground ||
                    settings.subtitleFont != defaults.subtitleFont ||
                    settings.subtitleBrightness != defaults.subtitleBrightness,
                font = settings.subtitleFont,
                raise = Settings.SUBTITLE_RAISES.minBy { abs(it - settings.subtitleRaise) },
                brightness = Settings.SUBTITLE_BRIGHTNESSES.minBy { abs(it - settings.subtitleBrightness) },
            )
        }

        /** The fonts this device has: the casual hand only where the system has one (Android's "casual"; not every Fire OS). */
        fun fonts(): List<SubtitleFont> = SubtitleFont.entries.filter { it != SubtitleFont.Casual || casualFont != null }

        /** [font] in bold, as subtitles are drawn; the default's where the device lacks it. */
        fun typeface(font: SubtitleFont): Typeface = when (font) {
            SubtitleFont.Sans -> Typeface.DEFAULT_BOLD
            SubtitleFont.Serif -> Typeface.create(Typeface.SERIF, Typeface.BOLD)
            SubtitleFont.Monospace -> Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
            SubtitleFont.Casual -> casualFont ?: Typeface.DEFAULT_BOLD
        }

        /** [font] for its own name in a list of them, in the weight of the words around it; `null` for the app's own. */
        fun labelFamily(font: SubtitleFont): FontFamily? = when (font) {
            SubtitleFont.Sans -> null
            SubtitleFont.Serif -> FontFamily.Serif
            SubtitleFont.Monospace -> FontFamily.Monospace
            SubtitleFont.Casual -> FontFamily(Typeface.create("casual", Typeface.NORMAL))
        }

        /** The system's casual family in bold; `null` when asking for it gives the default back. */
        private val casualFont: Typeface? by lazy {
            Typeface.create("casual", Typeface.BOLD).takeIf { it != Typeface.DEFAULT_BOLD && it != Typeface.DEFAULT }
        }
    }
}

/**
 * Subtitles on a screen of their own, over the video rather than inside it:
 * they stay in view however far the picture is zoomed. Cues come from the
 * engine's own tracks (subtitles inside a file played as it is) and from
 * [serverCues] (the server's WebVTT, merged as it arrives); one draws only
 * text cues, another only [pictures] (PGS, VobSub), so a screen can put
 * pictures inside the visible part of the video and text over all of it.
 *
 * [bottomPadding] keeps them clear of the bottom edge, and lifts them above
 * the player's controls while those show; text is raised further by the
 * look's [CaptionLook.raise]; [sidePadding] and [topPadding]
 * keep long lines and cues placed at the top inside a TV's safe area. The
 * text keeps its size: a share of the whole height, padding or not. Cue
 * changes redraw the view without recomposing anything.
 */
@OptIn(UnstableApi::class)
@Composable
fun ScreenCaptions(
    player: Player?,
    serverCues: State<List<Cue>>,
    look: CaptionLook,
    pictures: Boolean,
    bottomPadding: Dp,
    modifier: Modifier = Modifier,
    sidePadding: Dp = 0.dp,
    topPadding: Dp = 0.dp,
) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val padding = with(density) { bottomPadding.roundToPx() }
    val side = with(density) { sidePadding.roundToPx() }
    val top = with(density) { topPadding.roundToPx() }
    val system = remember(context) { mutableStateOf(systemCaptionsOn(context)) }
    // The system's style or size changed: the view reads them again.
    val changes = remember { mutableIntStateOf(0) }
    DisposableEffect(context) {
        val manager = context.getSystemService(CaptioningManager::class.java)
        val listener = object : CaptioningManager.CaptioningChangeListener() {
            override fun onEnabledChanged(enabled: Boolean) {
                system.value = enabled
            }

            override fun onUserStyleChanged(userStyle: CaptioningManager.CaptionStyle) {
                changes.intValue++
            }

            override fun onFontScaleChanged(fontScale: Float) {
                changes.intValue++
            }
        }
        manager?.addCaptioningChangeListener(listener)
        onDispose { manager?.removeCaptioningChangeListener(listener) }
    }
    val engineCues = remember { mutableStateOf<List<Cue>>(emptyList()) }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onCues(cueGroup: CueGroup) {
                engineCues.value = cueGroup.cues
            }
        }
        if (player != null) {
            engineCues.value = player.currentCues.cues
            player.addListener(listener)
        }
        onDispose {
            player?.removeListener(listener)
            engineCues.value = emptyList()
        }
    }
    val height = remember { mutableIntStateOf(0) }
    AndroidView(
        factory = { SubtitleView(it) },
        modifier = modifier.onSizeChanged { height.intValue = it.height },
        update = { view ->
            changes.intValue
            // The view lays its cues out inside its padding: sizes are scaled back up to the whole height's.
            val h = height.intValue
            // Text only: pictures keep the place their cues give them.
            val bottom = padding + if (pictures) 0 else (look.raise * h).roundToInt()
            val inside = h - bottom - top
            val scale = if (inside in 1 until h) h.toFloat() / inside else 1f
            view.applyLook(look, system.value) { fraction -> view.setFractionalTextSize(fraction * scale) }
            // Media3 leaves cues on the last line at the very bottom: the view's own padding lifts all of them.
            if (view.paddingBottom != bottom || view.paddingTop != top || view.paddingLeft != side) view.setPadding(side, top, side, bottom)
            val showing = serverCues.value + engineCues.value
            view.setCues(showing.filter { (it.bitmap != null) == pictures })
        },
    )
}

/**
 * Styles the view as [look] says, or as the system's captions do while
 * they're on ([system]) and nothing of Pley's own was chosen; [size] sets
 * the text's size from its share of the height.
 */
@OptIn(UnstableApi::class)
private fun SubtitleView.applyLook(look: CaptionLook, system: Boolean, size: (Float) -> Unit) {
    val manager = context.getSystemService(CaptioningManager::class.java)
    if (system && !look.custom && manager != null) {
        setUserDefaultStyle()
        size(SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * manager.fontScale)
    } else {
        setStyle(look.captionStyle())
        size(look.textFraction)
    }
    setApplyEmbeddedFontSizes(false)
}

/**
 * [text] as a subtitle looks with [look] on a screen [screenHeight] tall:
 * drawn by the same view as [ScreenCaptions], at the size and height above
 * the bottom it takes there, so a style is judged as it will show. The box
 * is the bottom of that screen, tall enough for a Normal line at the
 * highest position, so the line moves in it and the choices under it stay
 * where they are; only larger lines raised, or wrapped, need more (it grows
 * and shrinks smoothly). [frame] (the picture at the playhead) fills it,
 * cropped from the bottom as the screen would show it, else a dusk-like
 * gradient, dark above and light below, where the outline, the box and the
 * brightness all tell. The line stands [bottomPadding] up (the room the
 * player keeps under its subtitles), raised by the look's position, and
 * wraps as it would. Without [animate] (reduced motion) the box takes its
 * new height at once.
 */
@OptIn(UnstableApi::class)
@Composable
fun CaptionPreview(
    text: String,
    look: CaptionLook,
    screenHeight: Dp,
    bottomPadding: Dp,
    frame: Bitmap?,
    modifier: Modifier = Modifier,
    sidePadding: Dp = 12.dp,
    animate: Boolean = true,
) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val screen = with(density) { screenHeight.toPx() }
    val margin = with(density) { bottomPadding.toPx() }
    val bottom = margin + look.raise * screen
    val side = with(density) { sidePadding.roundToPx() }
    val system = remember(context) { systemCaptionsOn(context) }
    val manager = remember(context) { context.getSystemService(CaptioningManager::class.java) }
    // The share of the height the text takes, and its font: the system's while its captions win, as on screen.
    val systems = system && !look.custom
    val fraction = if (systems) SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * (manager?.fontScale ?: 1f) else look.textFraction
    val typeface = remember(systems, look.font) {
        if (systems) manager?.userStyle?.typeface ?: Typeface.DEFAULT else CaptionLook.typeface(look.font)
    }
    // On the last line, as the server's are: without one, SubtitleView would keep 8 % more under it.
    val cue = remember(text) { listOf(Cue.Builder().setText(text).setLine(-1f, Cue.LINE_TYPE_NUMBER).build()) }
    val picture = remember(frame) { frame?.asImageBitmap() }
    BoxWithConstraints(modifier) {
        val textPx = fraction * screen
        val width = (constraints.maxWidth - 2 * side - textPx * CUE_PADDING).roundToInt().coerceAtLeast(1)
        val lines = remember(text, textPx, typeface, width) { cueHeight(text, textPx, typeface, width) }
        val normal = remember(screen, width) { cueHeight("x", CaptionLook.DEFAULT_FRACTION * screen, Typeface.DEFAULT_BOLD, width) }
        val highest = margin + Settings.SUBTITLE_RAISES.last() * screen + normal
        val wanted = with(density) { maxOf(highest, bottom + lines).toDp() } + PreviewAir
        val height by animateDpAsState(wanted, if (animate) PreviewMotion else snap(), label = "captionPreview")
        Box(Modifier.fillMaxWidth().height(height).drawBehind { if (picture == null) drawRect(PreviewBackdrop) }) {
            if (picture != null) {
                Image(picture, contentDescription = null, contentScale = ContentScale.Crop, alignment = Alignment.BottomCenter, modifier = Modifier.matchParentSize())
            }
            AndroidView(
                factory = { SubtitleView(it) },
                modifier = Modifier.matchParentSize(),
                update = { view ->
                    view.applyLook(look, system) { view.setFixedTextSize(TypedValue.COMPLEX_UNIT_PX, it * screen) }
                    view.setPadding(side, 0, side, bottom.roundToInt())
                    view.setCues(cue)
                },
            )
        }
    }
}

/** How tall [text] stands at [textPx] in [typeface], its lines [width] wide, laid out as Media3 lays a cue out. */
private fun cueHeight(text: String, textPx: Float, typeface: Typeface, width: Int): Int {
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = textPx
        this.typeface = typeface
    }
    return StaticLayout.Builder.obtain(text, 0, text.length, paint, width).build().height
}

/** What Media3 keeps beside a cue's text, both sides together, as a share of the text's size. */
private const val CUE_PADDING = 0.25f

/** Over the preview's line where it stands highest. */
private val PreviewAir = 12.dp

/** The preview's height follows the style quickly, as the sheets and panels move. */
private val PreviewMotion = tween<Dp>(200, easing = FastOutSlowInEasing)

/** A dusk over a lit street: subtitles show their outline above, and the box and brightness below. */
private val PreviewBackdrop = Brush.verticalGradient(
    0f to ComposeColor(0xFF1D2733),
    0.55f to ComposeColor(0xFF52606B),
    1f to ComposeColor(0xFFB9AE9C),
)

/** Whether the system's captions are on. */
private fun systemCaptionsOn(context: Context): Boolean =
    context.getSystemService(CaptioningManager::class.java)?.isEnabled == true
