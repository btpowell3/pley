package app.pley.android.model.format

import kotlin.math.abs

/*
 * Relative times. The web leaves these to the browser's Intl in the
 * language shown; here they take their words (English by default) and a
 * clock, so tests can pin them. Dates and times of day are DateFormats'.
 */

/** Seconds per unit, and the age below which that unit is used, as the web's table. */
private val RELATIVE_UNITS = listOf(
    Triple(60L, RelativeUnit.Second, 1L),
    Triple(3_600L, RelativeUnit.Minute, 60L),
    Triple(86_400L, RelativeUnit.Hour, 3_600L),
    Triple(86_400L * 7, RelativeUnit.Day, 86_400L),
    Triple(86_400L * 30, RelativeUnit.Week, 86_400L * 7),
    Triple(86_400L * 365, RelativeUnit.Month, 86_400L * 30),
    Triple(Long.MAX_VALUE, RelativeUnit.Year, 86_400L * 365),
)

/**
 * Unix seconds → "3 minutes ago", "in 5 hours", "yesterday", "last week",
 * "now": the largest unit that fits, worded as Intl.RelativeTimeFormat
 * with numeric "auto" words it. "never" without a time.
 */
fun formatRelative(
    ts: Long?,
    nowSeconds: Long = System.currentTimeMillis() / 1000,
    words: FormatWords = FormatWords.English,
): String {
    if (ts == null || ts == 0L) return words.never
    val diff = ts - nowSeconds
    val ageAbs = abs(diff)
    val (_, unit, seconds) = RELATIVE_UNITS.first { ageAbs < it.first }
    val value = Math.round(diff / seconds.toDouble())
    return relativeWords(value, unit, words)
}

private fun relativeWords(value: Long, unit: RelativeUnit, words: FormatWords): String = when {
    value == 0L -> words.thisTime(unit)
    value == -1L -> words.lastTime(unit)
    value == 1L -> words.nextTime(unit)
    value < 0 -> words.ago(-value, unit)
    else -> words.later(value, unit)
}
