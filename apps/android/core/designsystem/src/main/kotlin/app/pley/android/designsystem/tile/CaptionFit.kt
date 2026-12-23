package app.pley.android.designsystem.tile

import android.graphics.Paint
import android.text.TextPaint
import android.text.TextUtils
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import app.pley.android.designsystem.PleyType

/**
 * Shortens a TV tile's second line ([TileCaption]) by a rule of its own
 * where the ordinary cut, at its end, would take what tells the tile from
 * its neighbors: when a recording aired. As the native Samsung app's
 * Caption.Fit does it.
 */
@Stable
class CaptionFit internal constructor(private val paint: TextPaint, private val density: Density) {
    /**
     * [text] for a tile [width] wide, [kept] in it whole: what is after it
     * goes first, whole (a length cut, "4 min l…", says nothing), then the
     * end of what is before it ("Meridian Ne… · Today · 1:19 PM"). Left as
     * it is where it fits, or, for the caption to cut, with no room for more
     * than [kept].
     */
    fun fit(text: String, kept: String, width: Dp): String {
        val room = with(density) { width.roundToPx() }.toFloat()
        val at = if (kept.isEmpty()) -1 else text.indexOf(kept)
        if (at < 0 || paint.measureText(text) <= room) return text
        val upTo = text.substring(0, at + kept.length)
        if (paint.measureText(upTo) <= room) return upTo
        val start = cut(text.substring(0, at), room - paint.measureText(kept))
        return if (start.isEmpty()) text else start + kept
    }

    private fun cut(text: String, room: Float): String = TextUtils.ellipsize(text, paint, room, TextUtils.TruncateAt.END).toString()
}

/** The [CaptionFit] of the screen's density and font scale. */
@Composable
fun rememberCaptionFit(): CaptionFit {
    val density = LocalDensity.current
    val resolver = LocalFontFamilyResolver.current
    return remember(density, resolver) {
        val style = TileStyle.Tv.captionSubtitle
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG)
        density.setUp(paint, style, style.fontWeight ?: PleyType.Medium, resolver)
        CaptionFit(paint, density)
    }
}
