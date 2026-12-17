package app.pley.android.data

import app.pley.android.common.DateTimeFormats
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull

/**
 * The server in use ([server], its origin; empty with none) and the Date
 * format and Time format it gives the devices whose own are Automatic
 * ([formats], GET /api/server's `date_format` and `time_format`); `null`
 * while it hasn't said since the app started: what the device kept from
 * that server stands (DateTimes).
 */
data class ServerFormats(val server: String, val formats: DateTimeFormats?)

/**
 * The server in use and its default formats, from the session: nothing
 * while it is still read at start, so what was kept stays; a server signed
 * out of keeps the last it said.
 */
internal fun SessionManager.formatsOfServer(): Flow<ServerFormats> = combine(state, serverFormats) { state, said ->
    val server = when (state) {
        SessionState.Starting -> return@combine null
        SessionState.NoServer -> ""
        is SessionState.SignedOut -> state.issuer
        is SessionState.SignedIn -> state.session.issuer
    }
    ServerFormats(server, said?.takeIf { it.issuer == server }?.formats)
}.filterNotNull().distinctUntilChanged()
