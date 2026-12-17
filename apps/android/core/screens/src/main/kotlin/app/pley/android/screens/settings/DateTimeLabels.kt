package app.pley.android.screens.settings

import android.content.Context
import android.content.res.Resources
import app.pley.android.common.DateTimeFormats
import app.pley.android.common.DateTimes
import app.pley.android.model.format.DateForm
import app.pley.android.model.format.DateStyle
import app.pley.android.model.format.TimeStyle
import app.pley.android.screens.R
import java.time.LocalDateTime
import java.util.Locale

/**
 * The words of Settings' Date format and Time format choices, on phones
 * and TVs: each is today's date, or the time [now], as it writes them
 * ("05.12.2026", "24-hour (21:05)"); Automatic says what it writes on this
 * device ("Automatic (Dec 5, 2026)"): the [server]'s default when its
 * administrator set one, else with [context]'s region and clock, read
 * once. Words from [res], dates in [locale]: the language shown. Made as a
 * choice opens, so [now] is the time it opened.
 */
class DateTimeLabels(
    private val res: Resources,
    context: Context,
    private val locale: Locale,
    private val server: DateTimeFormats = DateTimes.serverFormats.value,
    private val now: LocalDateTime = LocalDateTime.now(),
) {
    private val clock = DateTimes.clock(context, context.resources.configuration)

    /** The Date formats offered, in Settings' order. */
    val dateStyles: List<DateStyle> get() = DateStyle.entries

    /** The Time formats offered, in Settings' order. */
    val timeStyles: List<TimeStyle> get() = TimeStyle.entries

    fun date(style: DateStyle): String {
        val written = writer(DateTimeFormats(date = style)).date(now.toLocalDate(), DateForm.Full)
        return if (style == DateStyle.Auto) res.getString(R.string.dates_automatic, written) else written
    }

    fun time(style: TimeStyle): String {
        val written = writer(DateTimeFormats(time = style)).time(now.toLocalTime())
        val words = when (style) {
            TimeStyle.Auto -> R.string.dates_automatic
            TimeStyle.Hours24 -> R.string.dates_24_hour
            TimeStyle.Hours12 -> R.string.dates_12_hour
        }
        return res.getString(words, written)
    }

    private fun writer(formats: DateTimeFormats) =
        DateTimes.writer(locale, formats.or(server), region = clock.region, device24 = clock.hours24)
}
