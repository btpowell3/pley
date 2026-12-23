package app.pley.android.designsystem.tile

import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A caption's second line that keeps a part of it whole ([CaptionFit]). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w960dp-h540dp-xhdpi")
class CaptionFitTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var captions: CaptionFit

    @Before
    fun made() = compose.setContent { captions = rememberCaptionFit() }

    private fun fit(text: String, kept: String, width: Dp = TileKind.Episode.tvWidth): String = compose.runOnIdle { captions.fit(text, kept, width) }

    @Test
    fun aLineThatFitsIsLeftAsItIs() {
        assertEquals("Pley One · Today · 6 min", fit("Pley One · Today · 6 min", " · Today"))
    }

    @Test
    fun theStartIsShortenedForTheTime() {
        val shown = fit("Meridian News 24 · Today · 1:19 PM · 6 min", " · Today · 1:19 PM")
        assertTrue(shown, Regex("Meridian.*… · Today · 1:19 PM").matches(shown))
        // In a wider tile, more of it.
        val wider = fit("Meridian News 24 · Today · 1:19 PM", " · Today · 1:19 PM", TileKind.Landscape.tvWidth)
        assertTrue("$wider, $shown", wider.endsWith("… · Today · 1:19 PM") && wider.length > shown.length)
    }

    /** From wide to narrow: whole, without what follows the time (never cut part way), then the start shortened. */
    @Test
    fun theTimeIsWholeInATileOfAnyWidthWithRoomForIt() {
        val line = "Meridian News 24 · Yesterday · 1:19 PM · 1 h 25 min left"
        val kept = " · Yesterday · 1:19 PM"
        val shown = (400 downTo 160).associateWith { fit(line, kept, it.dp) }
        assertTrue("$shown", shown.values.containsAll(listOf(line, "Meridian News 24$kept", "Meridian…$kept")))
        shown.forEach { (width, text) ->
            assertTrue("$width: $text", text == line || text.endsWith(kept))
            // It fits as it is: drawn, it isn't cut again.
            assertEquals(text, fit(text, kept, width.dp))
            // Whole only where it fits: with its end kept, it is shortened as soon as it doesn't.
            assertEquals("$width: $text", fit(line, " left", width.dp) == line, text == line)
        }
        val lengths = shown.values.map { it.length }
        assertEquals(lengths.sortedDescending(), lengths)
    }

    @Test
    fun withRoomForThatPartOnlyOrWithoutItTheLineIsLeftToTheOrdinaryCut() {
        val line = "Meridian News 24 · Today · 1:19 PM"
        assertEquals(line, fit(line, " · Today · 1:19 PM", 60.dp))
        assertEquals(line, fit(line, " · Yesterday", 60.dp))
        assertEquals(line, fit(line, "", 60.dp))
    }
}
