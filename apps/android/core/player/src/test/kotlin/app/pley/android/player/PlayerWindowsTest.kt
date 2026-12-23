package app.pley.android.player

import android.app.Activity
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class PlayerWindowsTest {
    @After
    fun closed() = PlayerWindows.closeAll()

    private fun player(ownTask: Boolean): Activity {
        val window = Robolectric.buildActivity(Activity::class.java).get()
        shadowOf(window).setIsTaskRoot(ownTask)
        PlayerWindows.opened(window)
        return window
    }

    @Test
    fun `a player in picture in picture closes before another opens`() {
        val shrunken = player(ownTask = true)
        PlayerWindows.opening()
        assertEquals(true, shrunken.isFinishing)
    }

    @Test
    fun `a player over the app closes once the next has opened`() {
        val shown = player(ownTask = false)
        PlayerWindows.opening()
        assertEquals("the app would show between the two", false, shown.isFinishing)
        player(ownTask = false)
        assertEquals(true, shown.isFinishing)
    }
}
