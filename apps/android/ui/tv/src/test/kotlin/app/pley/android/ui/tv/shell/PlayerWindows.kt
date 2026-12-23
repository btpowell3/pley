package app.pley.android.ui.tv.shell

import android.app.Activity
import android.content.Context
import android.os.Bundle
import app.pley.android.common.sha1Hex
import app.pley.android.data.Session
import app.pley.android.data.SessionState
import app.pley.android.model.Me
import app.pley.android.network.NetworkGraph
import app.pley.android.player.MusicControl
import app.pley.android.player.PlaybackServices
import app.pley.android.player.PlayerEngine
import app.pley.android.player.PlayerGraph
import app.pley.android.testing.auth.FakeAuthGraph
import app.pley.android.testing.player.engine.FakePlayerEngine
import app.pley.android.testing.player.session.FakePlaybackServices
import java.io.File
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.robolectric.android.controller.ActivityController

/** The server the players' tests are signed in to. */
private const val SERVER = "http://192.168.1.20:7539"

/** Signed in as Anna, in a household of [profiles] as this device last saw it. */
internal fun TvTestGraph.signIn(context: Context, hasPin: Boolean, profiles: Int = 2) {
    context.household(profiles)
    sessionState.value = SessionState.SignedIn(Session(SERVER, Me(1, "anna", "Anna", hasPin = hasPin), scopes = emptySet()))
}

/** Signed in as someone this device never heard who it is, in a household of [profiles]. */
internal fun TvTestGraph.signInAsUnknown(context: Context, profiles: Int = 2) {
    context.household(profiles)
    sessionState.value = SessionState.SignedIn(Session(SERVER, me = null, scopes = emptySet()))
}

/** The household as the app keeps it for the next start. */
private fun Context.household(profiles: Int) {
    val file = File(filesDir, "onboarding/household-${sha1Hex(SERVER)}.json")
    file.parentFile?.mkdirs()
    file.writeText(householdOf(profiles))
}

private fun householdOf(profiles: Int) = (1..profiles).joinToString(",", "[", "]") { """{"id":$it,"name":"Profile $it"}""" }

/** The server says, when it's asked, that the household has [profiles] now. */
internal fun TvTestGraph.serverSays(context: Context, profiles: Int) {
    val server = OkHttpClient.Builder().addInterceptor { chain ->
        Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(200).message("OK").body(householdOf(profiles).toResponseBody()).build()
    }.build()
    val auth = FakeAuthGraph(server)
    authParts = auth
    networkParts = NetworkGraph.create(context, server, auth, device, context.cacheDir)
}

/** The app's process ended and started again: another run, nothing playing in it, the sign-in still to be read. */
internal fun TvTestGraph.startAgain(playback: PlaybackServices = FakePlaybackServices(), engines: PlayerEngine.Factory = FakePlayerEngine.Factory()) {
    AppRun.id += "+"
    sessionState.value = SessionState.Starting
    this.playback = object : PlayerGraph {
        override val engines = engines
        override val services = playback
        override val music: MusicControl get() = error("the players' tests play no music")
    }
}

/** The window leaves the screen, as for Home; what it saved then. */
internal fun ActivityController<out Activity>.leave(): Bundle {
    pause().stop()
    return Bundle().also { saveInstanceState(it) }
}
