package app.pley.android.model.format

import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.chrono.IsoChronology
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeFormatterBuilder
import java.time.format.FormatStyle
import java.util.Locale

/*
 * Dates and times as Settings' Date format and Time format write them,
 * apart from the language: "5 Dec 2026" or "05.12.2026" in English, a
 * 24-hour clock on a phone set to 12 hours. Every app writes them the same
 * way (packages/tv/test/fixtures/date-format.json, docs/TV_PLATFORMS.md).
 *
 * While a device's own pick is Automatic it writes with the server's
 * default, when an administrator set one ([DateStyle.or]). Otherwise
 * Automatic writes a date as the language shown does, except English,
 * whose order is the region's: month first in the United States and the
 * few regions that write it so, day first everywhere else. Its words
 * (month and weekday names) are always the language shown's.
 */

/** Settings' Date format, in the order Settings offers them: [code] is what every app keeps. */
enum class DateStyle(val code: String) {
    /** The language's own way; English's in the region's order. */
    Auto("auto"),

    /** "5 Dec 2026". */
    Dmy("dmy"),

    /** "Dec 5, 2026". */
    Mdy("mdy"),

    /** "05.12.2026". */
    DmyDots("dmy-dots"),

    /** "05/12/2026". */
    DmySlashes("dmy-slashes"),

    /** "12/05/2026". */
    MdySlashes("mdy-slashes"),

    /** "2026-12-05". */
    Ymd("ymd"),
    ;

    /**
     * The style a device writes with when this is its own pick: the pick,
     * and only while that is Automatic the server's default ([server],
     * GET /api/server's `date_format`), itself Automatic when the
     * administrator chose none.
     */
    fun or(server: DateStyle): DateStyle = if (this == Auto) server else this

    companion object {
        /** The style kept, or sent by the server, as [code]; Automatic for anything else. */
        fun of(code: String?): DateStyle = entries.firstOrNull { it.code == code } ?: Auto
    }
}

/** Settings' Time format, in the order Settings offers them: [code] is what every app keeps. */
enum class TimeStyle(val code: String) {
    /** The device's 12- or 24-hour setting. */
    Auto("auto"),

    /** "21:05". */
    Hours24("24"),

    /** "9:05 PM". */
    Hours12("12"),
    ;

    /** The style a device writes with when this is its own pick: the pick, else the server's default ([server]), as [DateStyle.or]. */
    fun or(server: TimeStyle): TimeStyle = if (this == Auto) server else this

    companion object {
        /** The style kept, or sent by the server, as [code]; Automatic for anything else. */
        fun of(code: String?): TimeStyle = entries.firstOrNull { it.code == code } ?: Auto
    }
}

/**
 * How much of a date is written: [Full] with the year ("5 Dec 2026"),
 * [Long] with the month's whole name ("5 December 2026"), [Short] without
 * the year ("5 Dec"), [Weekday] with the day of the week and no year
 * ("Sat 5 Dec").
 */
enum class DateForm { Full, Long, Short, Weekday }

/** The regions that write the month before the day in English (CLDR's en-US, en-CA, en-PH and the US's territories). */
private val MONTH_FIRST = setOf("US", "CA", "PH", "PR", "GU", "VI", "AS", "MP", "UM", "FM", "MH", "PW")

private val SUBTAG_REGION = Regex("^[A-Za-z]{2}$|^\\d{3}$")

/** The region of a language tag ("de-DE", "en_GB", "zh-Hant-TW" → "DE", "GB", "TW"), if it has one. */
fun regionOf(tag: String?): String? {
    val parts = tag.orEmpty().trim().substringBefore('.').split('-', '_')
    return parts.drop(1).firstOrNull { SUBTAG_REGION.matches(it) }?.uppercase(Locale.ROOT)
}

/** English's order in [region]: [DateStyle.Mdy] in the United States and the regions that write it so (and with none), else [DateStyle.Dmy]. */
fun englishOrder(region: String?): DateStyle =
    if (region.isNullOrEmpty() || region.uppercase(Locale.ROOT) in MONTH_FIRST) DateStyle.Mdy else DateStyle.Dmy

/** Whether times are written on a 24-hour clock: the style picked, else the device's ([device24]). */
fun uses24Hours(device24: Boolean, style: TimeStyle): Boolean = when (style) {
    TimeStyle.Auto -> device24
    TimeStyle.Hours24 -> true
    TimeStyle.Hours12 -> false
}

/** A time of day in English: "21:05" on a 24-hour clock, "9:05 PM" on a 12-hour one ("9:05:30 PM" with [seconds]). */
fun writeTime(time: LocalTime, hours24: Boolean, seconds: Boolean = false): String {
    val tail = ":" + pad2(time.minute) + if (seconds) ":" + pad2(time.second) else ""
    if (hours24) return pad2(time.hour) + tail
    val h12 = if (time.hour % 12 == 0) 12 else time.hour % 12
    return "$h12$tail ${if (time.hour < 12) "AM" else "PM"}"
}

/**
 * A date or time in a skeleton's fields ("yMMMd", "EEEMMMd", "hm"), in
 * the order and words [locale] writes them: Android's ICU on a device, a
 * stand-in from java.time's styles here ([Jvm]). Only languages other
 * than English go through it.
 */
fun interface Skeletons {
    fun format(at: LocalDateTime, skeleton: String, locale: Locale): String

    companion object {
        /** java.time's medium and long styles for a whole date, a day and month without the year otherwise. */
        val Jvm = Skeletons { at, skeleton, locale ->
            val pattern = when (skeleton) {
                "yMMMd" -> localized(FormatStyle.MEDIUM, locale)
                "yMMMMd" -> localized(FormatStyle.LONG, locale)
                "MMMd" -> "d MMM"
                "EEEMMMd" -> "EEE d MMM"
                "hm" -> "h:mm a"
                "hms" -> "h:mm:ss a"
                else -> skeleton
            }
            at.format(DateTimeFormatter.ofPattern(pattern, locale))
        }

        private fun localized(style: FormatStyle, locale: Locale): String =
            DateTimeFormatterBuilder.getLocalizedDateTimePattern(style, null, IsoChronology.INSTANCE, locale)
    }
}

/**
 * Writes dates and times as Settings' Date format ([dateStyle]) and Time format
 * ([hours24], worked out with [uses24Hours]) say, in [locale]: the
 * language shown. [region] is the device's, which orders English's
 * Automatic ([englishOrder]); [zone] is where unix seconds are read.
 */
class DateTimeWriter(
    val locale: Locale,
    val dateStyle: DateStyle = DateStyle.Auto,
    val hours24: Boolean = false,
    val region: String? = null,
    private val zone: ZoneId = ZoneId.systemDefault(),
    private val skeletons: Skeletons = Skeletons.Jvm,
) {
    private val english = locale.language == "en"
    // Chinese and Japanese write the month as a number ("12月").
    private val cjk = locale.language == "zh" || locale.language == "ja"

    // Chinese, Japanese and Korean put a day and its time side by side, without a comma.
    private val noComma = cjk || locale.language == "ko"

    // Other languages' month and weekday names, made once for each writer: a guide or a list writes many.
    private val shortMonth by lazy { DateTimeFormatter.ofPattern("MMM", locale) }
    private val longMonth by lazy { DateTimeFormatter.ofPattern("MMMM", locale) }
    private val shortWeekday by lazy { DateTimeFormatter.ofPattern("EEE", locale) }

    /** The style dates are written in: the one picked; English's Automatic in the region's order. */
    val style: DateStyle = if (dateStyle == DateStyle.Auto && english) englishOrder(region) else dateStyle

    /** [day] as [form] says. */
    fun date(day: LocalDate, form: DateForm): String {
        val dd = pad2(day.dayOfMonth)
        val mm = pad2(day.monthValue)
        val y = day.year
        return when (style) {
            DateStyle.Auto -> skeletons.format(day.atTime(12, 0), AUTOMATIC.getValue(form), locale)
            DateStyle.Dmy, DateStyle.Mdy -> named(day, form)
            DateStyle.DmyDots -> numeric(day, form, "$dd.$mm.$y", "$dd.$mm.")
            DateStyle.DmySlashes -> numeric(day, form, "$dd/$mm/$y", "$dd/$mm")
            DateStyle.MdySlashes -> numeric(day, form, "$mm/$dd/$y", "$mm/$dd")
            DateStyle.Ymd -> numeric(day, form, "$y-$mm-$dd", "$mm-$dd")
        }
    }

    /** The day of unix seconds [ts], as [form] says. */
    fun date(ts: Long, form: DateForm): String = date(Instant.ofEpochSecond(ts).atZone(zone).toLocalDate(), form)

    /** "2023-04-01" as [form] says; what doesn't parse comes back as it is, nothing as "". */
    fun date(iso: String?, form: DateForm): String {
        if (iso.isNullOrEmpty()) return ""
        val day = runCatching { LocalDate.parse(iso.take(10)) }.getOrNull() ?: return iso
        return date(day, form)
    }

    /** A time of day: "21:05", "9:05 PM" ("21:05:30", "9:05:30 PM" with [seconds]). */
    fun time(at: LocalTime, seconds: Boolean = false): String {
        if (hours24 || english) return writeTime(at, hours24, seconds)
        // Other languages keep their own words for the two halves of the day, and where they go ("下午9:05").
        return skeletons.format(LocalDate.of(2000, 1, 1).atTime(at), if (seconds) "hms" else "hm", locale)
    }

    /** The time of day of unix seconds [ts]. */
    fun time(ts: Long, seconds: Boolean = false): String = time(Instant.ofEpochSecond(ts).atZone(zone).toLocalTime(), seconds)

    /** The time of day of unix milliseconds [ms]. */
    fun timeOfMillis(ms: Long, seconds: Boolean = false): String = time(Instant.ofEpochMilli(ms).atZone(zone).toLocalTime(), seconds)

    /** A day and a time of unix seconds [ts]: "Dec 5, 2026, 9:05 PM" ("2026年12月5日 21:05", "2026년 12월 5일 오후 9:05"). */
    fun dateTime(ts: Long): String = date(ts, DateForm.Full) + (if (noComma) " " else ", ") + time(ts)

    private val DateForm.withYear get() = this == DateForm.Full || this == DateForm.Long

    private fun weekday(day: LocalDate, form: DateForm): String = if (form == DateForm.Weekday) weekdayName(day) + " " else ""

    /** A numeric style: [whole] with the year, else [noYear], after the weekday's name in [DateForm.Weekday]. */
    private fun numeric(day: LocalDate, form: DateForm, whole: String, noYear: String): String =
        if (form.withYear) whole else weekday(day, form) + noYear

    private fun named(day: LocalDate, form: DateForm): String {
        val d = day.dayOfMonth
        val month = monthName(day, form == DateForm.Long)
        return if (style == DateStyle.Dmy) {
            if (form.withYear) "$d $month ${day.year}" else weekday(day, form) + "$d $month"
        } else {
            when (form) {
                DateForm.Full, DateForm.Long -> "$month $d, ${day.year}"
                DateForm.Weekday -> "${weekdayName(day)}, $month $d"
                DateForm.Short -> "$month $d"
            }
        }
    }

    /*
     * Month names as a date says them, not as they stand alone: "MMM" and
     * "MMMM" are the format forms, Polish's "grudnia" where the month alone
     * is "grudzień". Spanish's month has no "de" this way ("5 diciembre
     * 2026"), and Chinese and Japanese write the month as a number ("12月").
     */
    private fun monthName(day: LocalDate, long: Boolean): String = when {
        english -> MONTHS[day.monthValue - 1].let { if (long) it else it.take(3) }
        cjk -> "${day.monthValue}月"
        else -> day.format(if (long) longMonth else shortMonth)
    }

    private fun weekdayName(day: LocalDate): String =
        if (english) DAYS[day.dayOfWeek.value - 1] else day.format(shortWeekday)

    private companion object {
        /** Automatic's skeletons outside English: what the language writes for each form. */
        val AUTOMATIC = mapOf(
            DateForm.Full to "yMMMd",
            DateForm.Long to "yMMMMd",
            DateForm.Short to "MMMd",
            DateForm.Weekday to "EEEMMMd",
        )

        val MONTHS = listOf("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")

        /** Monday first, as java.time numbers them. */
        val DAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    }
}

private fun pad2(n: Int): String = if (n < 10) "0$n" else n.toString()
