package app.pley.android.common

import android.content.Context
import android.provider.Settings
import androidx.test.core.app.ApplicationProvider
import app.pley.android.model.format.DateForm
import app.pley.android.model.format.DateStyle
import app.pley.android.model.format.TimeStyle
import java.io.File
import java.time.LocalDate
import java.time.LocalTime
import java.util.Locale
import java.util.TimeZone
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/**
 * What DateTimes keeps and reads: ICU's formats made once, the region and
 * clock once per configuration and change of the device's clock setting,
 * the formats picked and the server's defaults for the next start.
 */
@RunWith(RobolectricTestRunner::class)
class DateTimesTest {
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val day = LocalDate.of(2026, 12, 5)

    /** DateTimes is one object for every test: each leaves it as it found it. */
    @After
    fun forget() = DateTimes.forget()

    @Test
    fun icuWritesTheSameEachTimeWhateverTheTimeZone() {
        val french = DateTimes.writer(Locale.FRENCH, DateTimeFormats(), region = null, device24 = false)
        val first = french.date(day, DateForm.Full)
        assertEquals("5 déc. 2026", first)
        val zone = TimeZone.getDefault()
        try {
            // A day ahead of UTC: a format reading the device's zone would write another day.
            TimeZone.setDefault(TimeZone.getTimeZone("Pacific/Kiritimati"))
            assertEquals(first, french.date(day, DateForm.Full))
        } finally {
            TimeZone.setDefault(zone)
        }
        val chinese = DateTimes.writer(Locale.SIMPLIFIED_CHINESE, DateTimeFormats(), region = null, device24 = false)
        val time = chinese.time(LocalTime.of(21, 5))
        assertTrue(time, "9:05" in time)
        assertEquals(time, chinese.time(LocalTime.of(21, 5)))
    }

    /**
     * Japanese's Automatic and a 12-hour time in Chinese and Japanese, through the device's ICU,
     * as packages/tv/test/fixtures/date-format.json has every app write them.
     */
    @Test
    fun icuWritesJapaneseAndChineseAsTheSharedFixtureHasThem() {
        val here = File("").absoluteFile
        val file = generateSequence(here) { it.parentFile }
            .map { File(it, "packages/tv/test/fixtures/date-format.json") }
            .first { it.isFile }
        val spec = JSONObject(file.readText())
        val forms = mapOf("full" to DateForm.Full, "long" to DateForm.Long, "short" to DateForm.Short, "weekday" to DateForm.Weekday)
        val japanese = DateTimes.writer(Locale.JAPANESE, DateTimeFormats(), region = null, device24 = false)
        val automatic = spec.getJSONArray("automaticJapanese")
        for (i in 0 until automatic.length()) {
            val case = automatic.getJSONObject(i)
            val date = LocalDate.parse(case.getString("date"))
            for ((name, form) in forms) assertEquals("$date $name", case.getString(name), japanese.date(date, form))
        }
        val times = spec.getJSONArray("twelveHourWords")
        for (i in 0 until times.length()) {
            val case = times.getJSONObject(i)
            val language = case.getString("language")
            val writer = DateTimes.writer(Locale.forLanguageTag(language), DateTimeFormats(), region = null, device24 = false)
            assertEquals("$language ${case.getString("time")}", case.getString("out"), writer.time(LocalTime.parse(case.getString("time"))))
        }
    }

    /** The other languages' times every app writes (packages/tv/test/fixtures/date-format.json), as ICU writes them. */
    @Test
    fun icuWritesTheSharedTimesOfTheOtherLanguages() {
        val fixture = generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "packages/tv/test/fixtures/date-format.json") }
            .first { it.isFile }
        val times = JSONObject(fixture.readText()).getJSONArray("times")
        var read = 0
        for (i in 0 until times.length()) {
            val case = times.getJSONObject(i)
            val language = case.optString("language", "en").takeIf { it != "en" } ?: continue
            val formats = DateTimeFormats(time = TimeStyle.of(case.getString("format")))
            val writer = DateTimes.writer(Locale.forLanguageTag(language), formats, region = null, device24 = case.getBoolean("device24"))
            assertEquals("$language $case", case.getString("out"), writer.time(LocalTime.parse(case.getString("time"))))
            read++
        }
        assertTrue(read > 0)
    }

    @Test
    fun theRegionAndClockAreReadOnceForEachConfigurationAndClockSetting() {
        val configuration = context.resources.configuration
        Settings.System.putString(context.contentResolver, Settings.System.TIME_12_24, "12")
        DateTimes.clockChanged(context)
        val read = DateTimes.clock(context, configuration)
        assertFalse(read.hours24)
        assertSame(read, DateTimes.clock(context, configuration))
        // Told of a change that isn't one: nothing is read or drawn again.
        val changes = DateTimes.writing.value.clockChanges
        DateTimes.clockChanged(context)
        assertSame(read, DateTimes.clock(context, configuration))
        assertEquals(changes, DateTimes.writing.value.clockChanges)
        // The device's 12- or 24-hour setting changes in the same configuration: read again, and what is drawn told.
        Settings.System.putString(context.contentResolver, Settings.System.TIME_12_24, "24")
        DateTimes.clockChanged(context)
        assertTrue(DateTimes.clock(context, configuration).hours24)
        assertEquals(changes + 1, DateTimes.writing.value.clockChanges)
    }

    @Test
    fun theFormatsPickedAreKeptForTheNextStart() {
        DateTimes.started(context)
        val picked = DateTimeFormats(DateStyle.DmyDots, TimeStyle.Hours24)
        DateTimes.set(picked)
        // Heard from the settings: what was kept before no longer counts.
        DateTimes.readKept(context)
        assertEquals(picked, DateTimes.formats.value)
        val kept = context.getSharedPreferences("date_time", Context.MODE_PRIVATE)
        assertEquals("dmy-dots", kept.getString("date", null))
        assertEquals("24", kept.getString("time", null))
    }

    @Test
    fun automaticTakesTheServersDefaultsKeptForTheNextStart() {
        val nas = "http://nas:7539"
        val defaults = DateTimeFormats(DateStyle.DmyDots, TimeStyle.Hours24)
        DateTimes.started(context)
        DateTimes.server(nas, defaults)
        assertEquals(defaults, DateTimes.formats.value)
        assertEquals(defaults, DateTimes.writing.value.formats)
        // The device's own pick comes first, the date and the time each by itself.
        DateTimes.set(DateTimeFormats(date = DateStyle.Ymd))
        assertEquals(DateTimeFormats(DateStyle.Ymd, TimeStyle.Hours24), DateTimes.formats.value)

        // The next start, before the server answers, or offline: what was kept from it.
        DateTimes.forget()
        DateTimes.started(context)
        DateTimes.readKept(context)
        DateTimes.server(nas, null)
        assertEquals(defaults, DateTimes.serverFormats.value)
        assertEquals(DateTimeFormats(DateStyle.Ymd, TimeStyle.Hours24), DateTimes.formats.value)

        // Another server's defaults are its own: none until it says, and the first server's are kept no longer.
        DateTimes.server("http://other:7539", null)
        assertEquals(DateTimeFormats(), DateTimes.serverFormats.value)
        assertEquals(DateTimeFormats(date = DateStyle.Ymd), DateTimes.formats.value)
        DateTimes.forget()
        DateTimes.readKept(context)
        assertEquals(DateTimeFormats(), DateTimes.serverFormats.value)
    }
}
