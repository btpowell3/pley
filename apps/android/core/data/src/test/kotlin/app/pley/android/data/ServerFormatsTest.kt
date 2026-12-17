package app.pley.android.data

import app.pley.android.common.DateTimeFormats
import app.pley.android.model.ServerInfo
import app.pley.android.model.format.DateStyle
import app.pley.android.model.format.TimeStyle
import app.pley.android.testing.data.TestData
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * The Date format and Time format a server gives its devices (GET
 * /api/server) are learnt while signed in, for the server in use; one that
 * names none, or a format this app doesn't have, gives Automatic.
 */
class ServerFormatsTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun theServersFormatsAreLearntOnceItAnswers() = runTest {
        val data = signedIn(folder.newFolder()) {
            api.answer("server", ServerInfo("Home", "1.0", dateFormat = "dmy-dots", timeFormat = "24"))
            api.hold()
        }
        val seen = collect(data.graph.serverFormats)
        testScheduler.runCurrent()
        // Not said yet: what the device kept from this server stands.
        assertEquals(ServerFormats(TestData.ISSUER, null), seen.last())
        data.api.release()
        testScheduler.runCurrent()
        assertEquals(ServerFormats(TestData.ISSUER, DateTimeFormats(DateStyle.DmyDots, TimeStyle.Hours24)), seen.last())
    }

    @Test
    fun aServerBeforeThemOrWithAnUnknownFormatGivesAutomatic() = runTest {
        val before = signedIn(folder.newFolder()) { api.answer("server", ServerInfo("Home", "1.0")) }
        val none = collect(before.graph.serverFormats)
        testScheduler.runCurrent()
        assertEquals(ServerFormats(TestData.ISSUER, DateTimeFormats()), none.last())
        val later = signedIn(folder.newFolder()) {
            api.answer("server", ServerInfo("Home", "1.0", dateFormat = "dd.mm.yyyy", timeFormat = "12"))
        }
        val known = collect(later.graph.serverFormats)
        testScheduler.runCurrent()
        assertEquals(ServerFormats(TestData.ISSUER, DateTimeFormats(time = TimeStyle.Hours12)), known.last())
    }

    @Test
    fun withoutAServerThereAreNone() = runTest {
        val data = TestData(this, folder.newFolder())
        val seen = collect(data.graph.serverFormats)
        testScheduler.runCurrent()
        assertEquals(ServerFormats("", null), seen.last())
    }
}
