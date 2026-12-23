package app.pley.android.ui.tv.shell

import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.navigation3.runtime.NavKey
import app.pley.android.screens.Navigator
import app.pley.android.screens.PleyKey

/**
 * The TV's navigation: one back stack (Navigation 3), started over by the
 * rail, and the TV's Back (tv-addendum §3.3, design spec §5.2 rule 6):
 *
 * 1. overlays close first (their own BackHandlers, nearer the screen);
 * 2. a page opened from another goes back to it;
 * 3. a page the rail opened gives focus to the rail's current entry;
 * 4. Back on the rail leaves the app. Never "press again to exit".
 *
 * Switching profile is a page over the others too ([switchingProfile]), so
 * Back keeps the profile in use and the page it was asked on. Only the
 * "Who's watching?" the app starts on has nothing under it.
 */
@Stable
class TvNavigator internal constructor(
    private val backStack: MutableList<NavKey>,
    private val rail: RailState,
    private val switches: MutableIntState = mutableIntStateOf(0),
    private val exit: () -> Unit,
) : Navigator {
    /** The page the stack starts at, which the rail shows as current. */
    val root: PleyKey? get() = backStack.firstOrNull() as? PleyKey

    /** Whether the pages are a profile's, rather than getting in: choosing a server, signing in, the start's "Who's watching?". */
    val inside: Boolean
        get() = when (root) {
            null, is PleyKey.Servers, is PleyKey.Link, is PleyKey.SignIn, is PleyKey.Profiles -> false
            else -> true
        }

    /** Whether "Who's watching?" shows over a profile's pages. */
    val switchingProfile: Boolean get() = inside && backStack.lastOrNull() is PleyKey.Profiles

    /**
     * How many times switching profile started the pages over. Part of what
     * tells a page from the one before it ([ofSwitch]): the Home of the
     * profile chosen is never the Home left under "Who's watching?".
     */
    internal val generation: Int get() = switches.intValue

    override fun open(key: PleyKey) {
        // A second OK on Switch profile, before the first one's screen shows.
        if (switchingProfile && key is PleyKey.Profiles) return
        backStack.add(key)
        rail.pageChanged()
    }

    override fun back() {
        when {
            rail.hasFocus -> exit()
            backStack.size > 1 -> {
                backStack.removeAt(backStack.lastIndex)
                rail.pageChanged()
            }
            !rail.focusCurrent() -> exit()
        }
    }

    /** Focus goes to the page under it, or stays in the rail when it is there. */
    override fun close(key: PleyKey) {
        if (backStack.size < 2 || backStack.lastOrNull() != key) return
        backStack.removeAt(backStack.lastIndex)
        if (!rail.hasFocus) rail.pageChanged()
    }

    /**
     * Shows [key] in place of the page on top, which turned out to be
     * another (an album's track opens the album). Unlike [back] then
     * [open], it never leaves the app, whatever has focus.
     */
    fun replace(key: PleyKey) {
        if (backStack.isEmpty()) backStack.add(key) else backStack[backStack.lastIndex] = key
        rail.pageChanged()
    }

    override fun restart(key: PleyKey) {
        if (backStack.size == 1 && backStack[0] == key) return
        if (switchingProfile) switches.intValue++
        backStack.clear()
        backStack.add(key)
        rail.pageChanged()
    }

    /**
     * The server ended the sign-in to [issuer], or forgot it: signing in to
     * it again. "Who's watching?" says so itself, and may be showing the
     * code of a new sign-in: it stays, without the pages under it, which
     * have no sign-in to go back to.
     */
    internal fun signedOut(issuer: String) {
        when {
            switchingProfile -> while (backStack.size > 1) backStack.removeAt(0)
            inside -> restart(PleyKey.Link(issuer))
        }
    }

    /**
     * The pages came back after the system ended the app, which starts at
     * [start]: when that is "Who's watching?", a profile's pages wait
     * behind it no more than at any start. Without a PIN they stay.
     */
    internal fun restored(start: PleyKey) {
        if (!inside || start !is PleyKey.Profiles) return
        // The Home of whoever is chosen is a new one, not the one restored.
        switches.intValue++
        backStack.clear()
        backStack.add(start)
    }
}

/** The TV's navigator, for screens: the shell provides it. */
val LocalTvNavigator = staticCompositionLocalOf<TvNavigator> { error("No TvNavigator: screens run inside TvApp") }
