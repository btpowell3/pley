package app.pley.android.ui.tv.onboarding

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.requestFocus
import app.pley.android.auth.Needs
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyFocus
import app.pley.android.screens.onboarding.ProfileTile
import app.pley.android.screens.onboarding.ProfilesUiState
import app.pley.android.ui.tv.theme.TvTheme
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** "Who's watching?" as it is drawn: looked for in the picture. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w960dp-h540dp-land-television-xhdpi")
class TvProfilesPickerTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var input: InputModeManager
    private var ringColor = Color.Unspecified

    private fun picker(needs: Needs, busy: Boolean = false) {
        val sam = ProfileTile(1, "Sam", null, "#3d9970", needs, current = true)
        compose.setContent {
            input = LocalInputModeManager.current
            TvTheme(reducedMotion = true) {
                ringColor = PleyColors.palette.accentHover
                val state = ProfilesUiState(loading = false, profiles = listOf(sam), focus = sam.id, busy = sam.id.takeIf { busy })
                Box(Modifier.background(Color.Black)) { Picker(state, onPick = {}, onRetry = {}, onAnotherProfile = {}) }
            }
        }
        compose.waitForIdle()
        // A TV isn't in touch mode, where a profile (clickable, as tiles are) takes no focus.
        compose.runOnUiThread { input.requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithTag(PROFILE_TAG + sam.id).requestFocus().assertIsFocused()
    }

    /** The degrees, clockwise from the right, at which the focused avatar's ring shows, at [alpha]. */
    private fun ring(alpha: Float = 1f): List<Int> {
        val color = ringColor.copy(alpha = alpha).compositeOver(Color.Black)
        val tile = compose.onNodeWithTag(PROFILE_TAG + 1).getBoundsInRoot()
        val radius = (tile.right - tile.left).value / 2f
        val image = compose.onRoot().captureToImage().toPixelMap()
        val at = radius * PleyFocus.AVATAR_SCALE + PleyFocus.RingOffset.value
        return (0 until 360).filter { degree ->
            val angle = degree * PI / 180
            val x = tile.left.value + radius + at * cos(angle)
            val y = tile.top.value + radius + at * sin(angle)
            // xhdpi: two pixels a dp.
            image[(x * 2).toInt(), (y * 2).toInt()].isAlike(color)
        }
    }

    private fun Color.isAlike(other: Color) = abs(red - other.red) + abs(green - other.green) + abs(blue - other.blue) < 0.1f

    @Test
    fun theFocusRingGoesAllAroundAnAvatar() {
        picker(Needs.NONE)
        assertEquals(360, ring().size)
    }

    @Test
    fun aSwitchUnderWayDimsTheRingWhole() {
        picker(Needs.NONE, busy = true)
        assertEquals(360, ring(alpha = 0.6f).size)
    }

    @Test
    fun theFocusRingGoesUnderTheLock() {
        picker(Needs.PIN)
        val hidden = (0 until 360) - ring().toSet()
        // The lock, 28 dp across, is at the bottom right: the ring ends at its edges, and shows everywhere else.
        assertTrue("hidden at $hidden", hidden.size in 26..33 && hidden.last() - hidden.first() == hidden.size - 1)
        assertEquals(45f, (hidden.first() + hidden.last()) / 2f, 1.5f)
    }
}
