package app.pley.android.ui.tv.shell

import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.pley.android.data.SessionState
import app.pley.android.screens.PleyKey
import app.pley.android.screens.ScreensGraph
import app.pley.android.screens.onboarding.Household
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext

/**
 * Whether a player's window may play. In the run of the app ([AppRun]) that
 * opened it, always. One the system brings back after it ended the app waits
 * for the sign-in to be read, then plays on, unless a start would ask who's
 * watching ([startKey]): it goes, and the pages under it ask.
 */
internal class PlayerGate(intent: Intent, saved: Bundle?) {
    /** The run that opened the player, or that let it play since; `null` from a version of the app that didn't say. */
    private var run by mutableStateOf(saved?.getString(STATE_RUN) ?: intent.getStringExtra(EXTRA_RUN))

    /** Whether it may play now, with nothing to wait for. */
    val open: Boolean get() = run == AppRun.id

    /** Whether it may play, once that is known. */
    suspend fun pass(context: Context, graph: ScreensGraph): Boolean {
        if (!open && !asksWho(context, graph)) run = AppRun.id
        return open
    }

    /** Kept with the window: one made anew while it waited still has to ask. */
    fun save(state: Bundle) = state.putString(STATE_RUN, run)

    /**
     * Whether a start would ask who's watching, as one knows it: from this
     * device, asking the server again for the next time. Signed out, it asks
     * nobody, and a video on a drive plays on.
     */
    private suspend fun asksWho(context: Context, graph: ScreensGraph): Boolean = withContext(Dispatchers.Default) {
        val state = graph.data.session.state.first { it !is SessionState.Starting }
        val session = (state as? SessionState.SignedIn)?.session ?: return@withContext false
        val profiles = Household.sizeAtStart(context, { graph }, session.issuer, signedIn = true)
        startKey(StartFacts(session.issuer, signedIn = true, profiles = profiles, hasPin = session.me?.hasPin)) is PleyKey.Profiles
    }

    companion object {
        /** The run of the app that opens the player ([AppRun]). */
        const val EXTRA_RUN = "run"

        private const val STATE_RUN = "pley.player.run"
    }
}
