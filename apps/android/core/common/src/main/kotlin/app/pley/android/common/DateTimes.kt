package app.pley.android.common

import android.content.Context
import android.content.SharedPreferences
import android.content.res.Configuration
import android.database.ContentObserver
import android.icu.text.DateFormat as IcuDateFormat
import android.icu.util.TimeZone as IcuTimeZone
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.format.DateFormat
import androidx.core.content.edit
import app.pley.android.model.format.DateStyle
import app.pley.android.model.format.DateTimeWriter
import app.pley.android.model.format.Skeletons
import app.pley.android.model.format.TimeStyle
import app.pley.android.model.format.uses24Hours
import java.time.ZoneId
import java.time.ZoneOffset
import java.util.Date
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** Settings' Date format and Time format, as this device keeps them. */
data class DateTimeFormats(val date: DateStyle = DateStyle.Auto, val time: TimeStyle = TimeStyle.Auto) {
    /** What a device that picked these writes with on a server whose defaults are [server]: each pick, the server's where it is Automatic. */
    fun or(server: DateTimeFormats): DateTimeFormats = DateTimeFormats(date.or(server.date), time.or(server.time))
}

/**
 * What every date and time drawn is written by, beside the language and
 * the configuration: the [formats] written with, and how many times the
 * device's 12- or 24-hour setting changed ([clockChanges]), which no
 * configuration carries.
 */
data class DateTimeWriting(val formats: DateTimeFormats = DateTimeFormats(), val clockChanges: Int = 0)

/** The device's region ([DateTimes.region]) and whether it tells the time in 24 hours ([DateTimes.device24]). */
data class DeviceClock(val region: String?, val hours24: Boolean)

/**
 * How this device writes dates and times (docs/ANDROID.md, "Language"):
 * Settings' Date format and Time format (kept on the device and set here
 * as the app reads them), the server's defaults where those are Automatic
 * ([server]), the device's region, which orders English's Automatic, and
 * its 12- or 24-hour setting, Automatic's clock. Screens write with
 * [writer]; the designsystem's `dateTimes()` makes one again as any of
 * these change.
 *
 * The formats, the device's and the server's, are kept beside the settings
 * too, in a small file read with the first window's startup read
 * ([readKept]): they are the first frame's, before the settings' DataStore
 * is read and the server answers.
 */
object DateTimes {
    private const val PREFERENCES = "date_time"
    private const val DATE = "date"
    private const val TIME = "time"

    /** The server whose defaults are kept (its origin), and they. */
    private const val SERVER = "server"
    private const val SERVER_DATE = "server_date"
    private const val SERVER_TIME = "server_time"

    /** The formats picked in Settings on this device. */
    private var picked = DateTimeFormats()

    private val _serverFormats = MutableStateFlow(DateTimeFormats())
    private val _formats = MutableStateFlow(DateTimeFormats())
    private val _writing = MutableStateFlow(DateTimeWriting())

    /** Whether the settings were heard ([set]): what was kept no longer counts. */
    private var heard = false

    /** Whether the server's defaults were heard ([server]), likewise. */
    private var serverHeard = false

    /**
     * The formats written with: those picked in Settings, and where one is
     * Automatic the server's default. Automatic until they are read, or
     * picked.
     */
    val formats: StateFlow<DateTimeFormats> = _formats.asStateFlow()

    /**
     * The Date format and Time format the server in use gives the devices
     * whose own are Automatic; Automatic where its administrator chose
     * none, and without a server.
     */
    val serverFormats: StateFlow<DateTimeFormats> = _serverFormats.asStateFlow()

    /** [formats], and the changes of the device's clock setting: what is drawn collects this one. */
    val writing: StateFlow<DateTimeWriting> = _writing.asStateFlow()

    @Volatile
    private var app: Context? = null

    /** ICU's formats, made once for each skeleton and locale: the guide writes two times for each program. */
    private val icuFormats = ConcurrentHashMap<Pair<String, Locale>, IcuDateFormat>()

    /**
     * Android's ICU, which writes a skeleton as the language does ("5 déc.
     * 2026", "下午9:05"). The date and time given are written as they are:
     * read as UTC by a format in GMT, so a change of the device's time zone
     * can't shift them. An ICU format isn't safe on two threads at once, and
     * ViewModels write off the main thread.
     */
    private val icu = Skeletons { at, skeleton, locale ->
        val format = icuFormats.getOrPut(skeleton to locale) {
            IcuDateFormat.getInstanceForSkeleton(skeleton, locale).apply { timeZone = IcuTimeZone.GMT_ZONE }
        }
        val date = Date.from(at.toInstant(ZoneOffset.UTC))
        synchronized(format) { format.format(date) }
    }

    /** The application is made (its onCreate): what [writer] reads the device's settings from where nothing is drawn. */
    fun started(context: Context) {
        app = context.applicationContext
    }

    /**
     * The formats this device kept last, off the main thread as the first
     * window's startup read is made: unless the settings were heard first.
     */
    fun readKept(context: Context) {
        val preferences = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)
        val kept = preferences.formats(DATE, TIME)
        val server = preferences.formats(SERVER_DATE, SERVER_TIME)
        synchronized(this) {
            if (!heard) picked = kept
            if (!serverHeard) _serverFormats.value = server
            written()
        }
    }

    /** The formats read from, or picked in, Settings: what is drawn next writes with them, and the next start's first frame. */
    fun set(formats: DateTimeFormats) {
        synchronized(this) {
            heard = true
            picked = formats
            written()
        }
        val preferences = app?.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE) ?: return
        if (preferences.getString(DATE, null) != formats.date.code || preferences.getString(TIME, null) != formats.time.code) {
            preferences.edit {
                putString(DATE, formats.date.code)
                putString(TIME, formats.time.code)
            }
        }
    }

    /**
     * The server in use ([server], its origin; empty without one) and the
     * defaults it gave ([said], GET /api/server's `date_format` and
     * `time_format`); `null` while it hasn't answered since the app
     * started. Until it does, the defaults kept from it stay, so a start
     * offline writes as the last one did; another server's never do. What
     * is drawn next writes with them, and the next start's first frame.
     */
    fun server(server: String, said: DateTimeFormats?) {
        val preferences = app?.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)
        val sameServer = preferences?.getString(SERVER, null) == server
        // Nothing new: what was kept from this server stays, as readKept read it or will.
        if (said == null && sameServer) return
        val formats = said ?: DateTimeFormats()
        synchronized(this) {
            serverHeard = true
            _serverFormats.value = formats
            written()
        }
        if (preferences != null && (!sameServer || preferences.formats(SERVER_DATE, SERVER_TIME) != formats)) {
            preferences.edit {
                putString(SERVER, server)
                putString(SERVER_DATE, formats.date.code)
                putString(SERVER_TIME, formats.time.code)
            }
        }
    }

    /** As before anything was read, picked or heard: for tests, which share this object. */
    internal fun forget() {
        synchronized(this) {
            heard = false
            serverHeard = false
            picked = DateTimeFormats()
            _serverFormats.value = DateTimeFormats()
            written()
        }
        app = null
        clockIn = null
    }

    /** The formats now written with, from the device's and the server's; called holding the lock. */
    private fun written() {
        val formats = picked.or(_serverFormats.value)
        _formats.value = formats
        _writing.update { it.copy(formats = formats) }
    }

    private fun SharedPreferences.formats(date: String, time: String) =
        DateTimeFormats(DateStyle.of(getString(date, null)), TimeStyle.of(getString(time, null)))

    /**
     * The device's region: the country of its first language ("en-GB" →
     * GB), which Android's language settings set as the region; `null`
     * without one. Never the app's locale, which is the language shown.
     */
    fun region(context: Context): String? = AppLanguage.deviceLocales(context).firstOrNull()?.country?.takeIf { it.isNotEmpty() }

    /** Whether the device tells the time in 24 hours: Automatic's clock. */
    fun device24(context: Context): Boolean = DateFormat.is24HourFormat(context)

    /** The last configuration [clock] was read in, and what it read. */
    @Volatile
    private var clockIn: Pair<Configuration, DeviceClock>? = null

    /**
     * The device's region and clock, read once for each [configuration]
     * (its region can ask the system) and again after the device's 12- or
     * 24-hour setting changed ([clockChanged]): every date drawn asks, a
     * guide's cells each time they are drawn.
     */
    fun clock(context: Context, configuration: Configuration): DeviceClock {
        clockIn?.let { (at, read) -> if (at == configuration) return read }
        return DeviceClock(region(context), device24(context)).also { clockIn = Configuration(configuration) to it }
    }

    /**
     * Follows the device's 12- or 24-hour setting, which changes in no
     * configuration: Android tells of it, so nothing is read as dates are
     * drawn. Called once as the app starts, off the main thread
     * (registering asks the system).
     */
    fun followClock(context: Context) {
        val application = context.applicationContext
        val changed = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = clockChanged(application)
        }
        application.contentResolver.registerContentObserver(Settings.System.getUriFor(Settings.System.TIME_12_24), false, changed)
    }

    /**
     * The device's 12- or 24-hour setting may have changed: when it has,
     * [clock] reads it again and what is drawn ([writing]) writes its times
     * again.
     */
    fun clockChanged(context: Context) {
        if (clockIn?.second?.hours24 == device24(context)) return
        clockIn = null
        _writing.update { it.copy(clockChanges = it.clockChanges + 1) }
    }

    /**
     * A writer for [locale] (the language shown) in [formats] (those
     * written with: the server's where a pick is Automatic), with
     * [context]'s region and 12- or 24-hour setting, reading unix seconds
     * in [zone]. Before the app is made (unit tests), no region and a
     * 12-hour clock.
     */
    fun writer(
        locale: Locale = AppLanguage.locale,
        formats: DateTimeFormats = _formats.value,
        context: Context? = app,
        zone: ZoneId = ZoneId.systemDefault(),
    ): DateTimeWriter = writer(locale, formats, region = context?.let(::region), device24 = context?.let(::device24) ?: false, zone = zone)

    /**
     * A writer for [locale] in [formats] as they are (a pick takes the
     * server's default with [DateTimeFormats.or]), with the device's [region] and
     * 12- or 24-hour setting ([device24]) as already read: for what writes
     * many ([region] can ask the system).
     */
    fun writer(
        locale: Locale,
        formats: DateTimeFormats,
        region: String?,
        device24: Boolean,
        zone: ZoneId = ZoneId.systemDefault(),
    ): DateTimeWriter = DateTimeWriter(
        locale = locale,
        dateStyle = formats.date,
        hours24 = uses24Hours(device24, formats.time),
        region = region,
        zone = zone,
        skeletons = icu,
    )
}
