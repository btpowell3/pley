package app.pley.android.ui.phone.admin.users

import java.time.YearMonth
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** When a limit that follows a birthday ends, written in the order and words of the language shown. */
@RunWith(RobolectricTestRunner::class)
class MonthAndYearTest {
    private val end = YearMonth.of(2030, 12)

    @Test
    fun aMonthAndItsYearAreWrittenAsTheLanguageWritesThem() {
        assertEquals("December 2030", monthAndYear(end, Locale.ENGLISH))
        assertEquals("décembre 2030", monthAndYear(end, Locale.FRENCH))
        assertEquals("2030년 12월", monthAndYear(end, Locale.forLanguageTag("ko")))
        assertEquals("2030年12月", monthAndYear(end, Locale.forLanguageTag("zh-CN")))
        assertEquals("2030年12月", monthAndYear(end, Locale.forLanguageTag("zh-TW")))
    }
}
