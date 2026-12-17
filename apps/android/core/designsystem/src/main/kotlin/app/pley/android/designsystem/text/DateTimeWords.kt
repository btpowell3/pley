package app.pley.android.designsystem.text

import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import app.pley.android.common.DateTimes
import app.pley.android.model.format.DateTimeWriter

/**
 * What the screen writes dates and times with: Settings' Date format and
 * Time format (the server's defaults where they are Automatic), in the
 * locale shown ([shownLocale]), with the device's region and 12- or
 * 24-hour setting, read once for each configuration and each change of
 * that setting. Made again when a format is picked, the server's default
 * is heard, or the locale, region or clock changes, so a pick shows at
 * once; not for a change of anything else.
 */
@Composable
fun dateTimes(): DateTimeWriter {
    // Read before the clock: a change of the device's 12- or 24-hour setting comes in no configuration, and draws this again.
    val writing by DateTimes.writing.collectAsState()
    val formats = writing.formats
    val clock = DateTimes.clock(LocalContext.current, LocalConfiguration.current)
    val locale = shownLocale()
    return remember(locale, clock, formats) { DateTimes.writer(locale, formats, region = clock.region, device24 = clock.hours24) }
}
