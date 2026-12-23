package app.pley.android.ui.tv.shell

import android.content.Intent
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import app.pley.android.data.SessionState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Whether a player's window may play: in the run that opened it, and brought back after the system ended the app. */
@RunWith(RobolectricTestRunner::class)
@Config(application = TvTestApplication::class)
class PlayerGateTest {
    private val app = ApplicationProvider.getApplicationContext<TvTestApplication>()
    private val graph = app.screensGraph as TvTestGraph

    /** The gate of a window opened in [run]; `null`: by a version of the app that didn't say. */
    private fun gate(run: String?, saved: Bundle? = null) = PlayerGate(Intent().putExtra(PlayerGate.EXTRA_RUN, run), saved)

    private fun PlayerGate.passes(): Boolean = runBlocking { pass(app, graph) }

    @Test
    fun theRunThatOpenedItWaitsForNothing() {
        // The sign-in isn't read, and no matter who: they are watching.
        val gate = gate(AppRun.id)
        assertTrue(gate.open)
        assertTrue(gate.passes())
        graph.signIn(app, hasPin = true)
        assertTrue(gate.passes())
    }

    @Test
    fun anotherRunWaitsForTheSignIn() = runBlocking {
        val gate = gate("before")
        val passes = async(Dispatchers.Default) { gate.pass(app, graph) }
        delay(200)
        assertFalse(passes.isCompleted || gate.open)
        graph.signIn(app, hasPin = false)
        assertTrue(passes.await() && gate.open)
    }

    @Test
    fun aPinIsNeverPassed() {
        graph.signIn(app, hasPin = true)
        val gate = gate("before")
        assertFalse(gate.passes() || gate.open)
        // Nor by asking again.
        assertFalse(gate.passes() || gate.open)
    }

    @Test
    fun aProfileNeverHeardOfMayHaveAPin() {
        graph.signInAsUnknown(app)
        assertFalse(gate("before").passes())
    }

    @Test
    fun aHouseholdOfOneIsNotAsked() {
        graph.signIn(app, hasPin = true, profiles = 1)
        assertTrue(gate("before").passes())
    }

    @Test
    fun whoJoinedTheHouseholdSinceIsKnownForTheNextTime() = runBlocking {
        graph.signIn(app, hasPin = true, profiles = 1)
        graph.serverSays(app, profiles = 2)
        assertTrue(gate("before").pass(app, graph))
        // The server is asked a few seconds later, as after a start.
        withTimeout(20_000) { while (gate("before").pass(app, graph)) delay(500) }
    }

    @Test
    fun signedOutThereIsNobodyToAsk() {
        graph.sessionState.value = SessionState.SignedOut("http://192.168.1.20:7539")
        assertTrue(gate("before").passes())
        graph.sessionState.value = SessionState.NoServer
        assertTrue(gate("before").passes())
    }

    @Test
    fun aWindowOfAnOlderVersionAsks() {
        graph.signIn(app, hasPin = true)
        val gate = gate(run = null)
        assertFalse(gate.open || gate.passes())
    }

    @Test
    fun madeAnewItIsAsFarAsItWas() {
        val gate = gate("before")
        // Not known yet: the next one doesn't take this run for the one that opened it.
        val waiting = Bundle().also(gate::save)
        graph.signIn(app, hasPin = true)
        assertFalse(gate("before", waiting).open)
        assertFalse(gate("before", waiting).passes())
        // Allowed: it plays on.
        graph.signIn(app, hasPin = false)
        assertTrue(gate.passes())
        assertTrue(gate("before", Bundle().also(gate::save)).open)
    }
}
