package app.pley.android.common

import android.content.Context
import android.content.res.Configuration
import android.os.LocaleList
import androidx.test.core.app.ApplicationProvider
import app.pley.android.model.DynamicRange
import app.pley.android.model.DynamicRangeFilter
import app.pley.android.model.ItemKind
import app.pley.android.model.ItemSummary
import app.pley.android.model.MediaStream
import app.pley.android.model.MediaSummary
import app.pley.android.model.StreamAction
import app.pley.android.model.StreamKind
import app.pley.android.model.TranscodeInfo
import app.pley.android.model.UserState
import app.pley.android.model.format.Counted
import app.pley.android.model.format.FormatWords
import app.pley.android.model.format.RelativeUnit
import app.pley.android.model.format.cardSubtitle
import app.pley.android.model.format.dolbyVisionDetails
import app.pley.android.model.format.dynamicRangeFilterLabel
import app.pley.android.model.format.episodeLabel
import app.pley.android.model.format.episodeLongLabel
import app.pley.android.model.format.formatBitrate
import app.pley.android.model.format.formatBytes
import app.pley.android.model.format.formatRelative
import app.pley.android.model.format.formatRuntime
import app.pley.android.model.format.formatTimeLeft
import app.pley.android.model.format.formatUptime
import app.pley.android.model.format.frameRateLabel
import app.pley.android.model.format.languageName
import app.pley.android.model.format.mediaLine
import app.pley.android.model.format.seasonTitle
import app.pley.android.model.format.spokenDuration
import app.pley.android.model.format.streamLabel
import app.pley.android.model.format.tileDescription
import app.pley.android.model.format.transcodeSummary
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** The format functions' words from the app's resources: English as FormatWords.English writes it, and French, Spanish, German, Polish, Turkish, Japanese and Korean. */
@RunWith(RobolectricTestRunner::class)
class FormatWordsTest {
    private val context = ApplicationProvider.getApplicationContext<Context>()

    private fun wordsIn(tag: String): FormatWords = formatWords(
        context.createConfigurationContext(Configuration().apply { setLocales(LocaleList(Locale.forLanguageTag(tag))) }).resources,
    )

    private val english = wordsIn("en-US")
    private val french = wordsIn("fr")
    private val spanish = wordsIn("es")
    private val polish = wordsIn("pl")
    private val german = wordsIn("de")
    private val turkish = wordsIn("tr")
    private val japanese = wordsIn("ja")
    private val korean = wordsIn("ko")

    private val counts = listOf(0, 1, 2, 5, 21, 1_000_000)

    @Test
    fun englishIsWhatTheFormatFunctionsAlwaysWrote() {
        val plain = FormatWords.English
        for (n in counts.map(Int::toLong)) {
            for (f in listOf<FormatWords.(Long) -> String>(
                { seconds(it) }, { minutes(it) }, { hours(it) }, { hoursMinutes(it, 7) }, { daysHours(it, 3) },
                { runtimeMinutes(it) }, { spokenSeconds(it) }, { spokenMinutes(it) }, { spokenHours(it) },
            )) {
                assertEquals(plain.f(n), english.f(n))
            }
            for (unit in RelativeUnit.entries) {
                assertEquals(plain.ago(n, unit), english.ago(n, unit))
                assertEquals(plain.later(n, unit), english.later(n, unit))
            }
        }
        for (unit in RelativeUnit.entries) {
            assertEquals(plain.thisTime(unit), english.thisTime(unit))
            assertEquals(plain.lastTime(unit), english.lastTime(unit))
            assertEquals(plain.nextTime(unit), english.nextTime(unit))
        }
        for (n in counts) {
            assertEquals(plain.seasonEpisode(n, n + 1), english.seasonEpisode(n, n + 1))
            assertEquals(plain.seasonShort(n), english.seasonShort(n))
            assertEquals(plain.episodeShort(n), english.episodeShort(n))
            assertEquals(plain.season(n), english.season(n))
            assertEquals(plain.episode(n), english.episode(n))
            for (what in Counted.entries) assertEquals(plain.count(what, n, "$n"), english.count(what, n, "$n"))
            assertEquals(plain.unwatched(n), english.unwatched(n))
            assertEquals(plain.channels(n), english.channels(n))
            assertEquals(plain.bitDepth(n), english.bitDepth(n))
            assertEquals(plain.version(n), english.version(n))
        }
        for (power in 0..4) assertEquals(plain.size("1.5", power), english.size("1.5", power))
        for (f in listOf<FormatWords.(String) -> String>(
            { left(it) }, { spokenHoursMinutes(it, "x") }, { spokenLeft(it) }, { megabits(it) }, { kilobits(it) }, { copied(it) },
            { decoded(it) }, { level(it) }, { frameRate(it) }, { dvProfile(it) }, { dvBaseLayer(it) },
        )) {
            assertEquals(plain.f("5.1"), english.f("5.1"))
        }
        for (f in listOf<FormatWords.() -> String>(
            { never }, { seasonUnnumbered }, { specials }, { watched }, { finished }, { unknown }, { stereo }, { forced }, { external },
            { bitrateUnknown }, { anyHdr }, { videoTranscode }, { video }, { burnIn }, { dvNoBaseLayer }, { dvFullLayer },
            { dvMinimalLayer },
        )) {
            assertEquals(plain.f(), english.f())
        }
        for (code in listOf("und", "mul", "zxx", "qaa", "cmn", "eng")) assertEquals(plain.ownLanguageName(code), english.ownLanguageName(code))
        assertEquals('.', english.decimalSeparator)
    }

    @Test
    fun timesInFrenchAndSpanish() {
        assertEquals("58 min", formatRuntime(3_480_000, french))
        assertEquals("1 h 52 min", formatRuntime(6_720_000, french))
        assertEquals("Il reste 26 min", formatTimeLeft(1_920_000, 3_480_000, french))
        assertEquals("Quedan 1 h 12 min", formatTimeLeft(3_000_000, 7_320_000, spanish))
        assertEquals("1 heure 12 minutes", spokenDuration(4_320_000, french))
        assertEquals("1 hora y 12 minutos", spokenDuration(4_320_000, spanish))
        assertEquals("1 j 1 h", formatUptime(90_000, french))

        val now = 1_700_000_000L
        assertEquals("il y a 3 minutes", formatRelative(now - 180, now, french))
        assertEquals("hace 3 minutos", formatRelative(now - 180, now, spanish))
        assertEquals("hier", formatRelative(now - 86_400, now, french))
        assertEquals("la semana pasada", formatRelative(now - 86_400 * 8, now, spanish))
        assertEquals("dans 5 heures", formatRelative(now + 18_000, now, french))
        assertEquals("maintenant", formatRelative(now, now, french))
        assertEquals("nunca", formatRelative(null, now, spanish))
    }

    @Test
    fun episodesAndCountsInFrenchAndSpanish() {
        assertEquals("S1 · É3", episodeLabel(1, 3, french))
        assertEquals("T1 · E3", episodeLabel(1, 3, spanish))
        assertEquals("É3", episodeLabel(null, 3, french))
        assertEquals("Épisodes spéciaux", seasonTitle(null, 0, french))
        assertEquals("Temporada 2", seasonTitle(null, 2, spanish))
        assertEquals("Saison 2 · Épisode 5", episodeLongLabel(2, 5, french))

        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("3 saisons", cardSubtitle(show, french))
        assertEquals("1 temporada", cardSubtitle(show.copy(childCount = 1), spanish))
        // French counts 0 as one.
        assertEquals("0 épisode", cardSubtitle(item(ItemKind.Season, leafCount = 0), french))
        assertEquals("Severance, 3 saisons, 6 non vus", tileDescription(show, french))
        assertEquals("Severance, 3 temporadas, 6 sin ver", tileDescription(show, spanish))

        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, Saison 2 Épisode 5, il reste 26 minutes", tileDescription(episode, french))
        assertEquals("Severance, Glasshouse, Temporada 2 Episodio 5, quedan 26 minutos", tileDescription(episode, spanish))
    }

    @Test
    fun polishCountsTakeTheirFourForms() {
        // One is 1 alone; few ends in 2 to 4, but not in 12 to 14; many is every other whole number, 0 among them.
        fun seasons(n: Int) = cardSubtitle(item(ItemKind.Show, childCount = n), polish)
        assertEquals("1 sezon", seasons(1))
        assertEquals("3 sezony", seasons(3))
        assertEquals("22 sezony", seasons(22))
        assertEquals("5 sezonów", seasons(5))
        assertEquals("12 sezonów", seasons(12))
        assertEquals("21 sezonów", seasons(21))
        assertEquals("0 odcinków", cardSubtitle(item(ItemKind.Season, leafCount = 0), polish))
        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("Severance, 3 sezony, 6 nieobejrzanych", tileDescription(show, polish))
        assertEquals("Severance, 3 sezony, 2 nieobejrzane", tileDescription(show.copy(viewedLeafCount = 28), polish))

        val now = 1_700_000_000L
        assertEquals("1 minutę temu", formatRelative(now - 60, now, polish))
        assertEquals("3 minuty temu", formatRelative(now - 180, now, polish))
        assertEquals("5 minut temu", formatRelative(now - 300, now, polish))
        assertEquals("za 2 godziny", formatRelative(now + 7_200, now, polish))
        assertEquals("za 5 godzin", formatRelative(now + 18_000, now, polish))
        assertEquals("wczoraj", formatRelative(now - 86_400, now, polish))
        assertEquals("1 godzina 12 minut", spokenDuration(4_320_000, polish))
        assertEquals("26 min do końca", formatTimeLeft(1_920_000, 3_480_000, polish))
        assertEquals("S1 · O3", episodeLabel(1, 3, polish))

        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, Sezon 2 Odcinek 5, do końca 26 minut", tileDescription(episode, polish))
    }

    @Test
    fun polishWritesADecimalComma() {
        assertEquals(',', polish.decimalSeparator)
        assertEquals("1,5 KB", formatBytes(1536, polish))
        assertEquals("8,2 Mb/s", formatBitrate(8_200_000, polish))
        assertEquals("23,976 kl./s", frameRateLabel(23.976, polish))
        val audio = MediaStream(index = 1, kind = StreamKind.Audio, codec = "aac", language = "eng", channels = 2)
        assertEquals("Angielski (AAC Stereo)", streamLabel(audio, polish))
    }

    @Test
    fun germanCountsAsEnglishDoesAndWritesADecimalComma() {
        fun seasons(n: Int) = cardSubtitle(item(ItemKind.Show, childCount = n), german)
        assertEquals("1 Staffel", seasons(1))
        assertEquals("3 Staffeln", seasons(3))
        assertEquals("0 Folgen", cardSubtitle(item(ItemKind.Season, leafCount = 0), german))
        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("Severance, 3 Staffeln, 6 nicht gesehen", tileDescription(show, german))

        val now = 1_700_000_000L
        assertEquals("vor 1 Minute", formatRelative(now - 60, now, german))
        assertEquals("vor 3 Minuten", formatRelative(now - 180, now, german))
        assertEquals("in 2 Stunden", formatRelative(now + 7_200, now, german))
        assertEquals("gestern", formatRelative(now - 86_400, now, german))
        assertEquals("1 Stunde 12 Minuten", spokenDuration(4_320_000, german))
        assertEquals("noch 26 Min.", formatTimeLeft(1_920_000, 3_480_000, german))
        assertEquals("S1 · F3", episodeLabel(1, 3, german))
        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, Staffel 2 Folge 5, noch 26 Minuten", tileDescription(episode, german))

        assertEquals(',', german.decimalSeparator)
        assertEquals("1,5 KB", formatBytes(1536, german))
        assertEquals("8,2 Mbit/s", formatBitrate(8_200_000, german))
        assertEquals("23,976 fps", frameRateLabel(23.976, german))
    }

    @Test
    fun turkishKeepsTheNounSingularAfterANumberAndWritesADecimalComma() {
        fun seasons(n: Int) = cardSubtitle(item(ItemKind.Show, childCount = n), turkish)
        assertEquals("1 sezon", seasons(1))
        assertEquals("3 sezon", seasons(3))
        assertEquals("0 bölüm", cardSubtitle(item(ItemKind.Season, leafCount = 0), turkish))
        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("Severance, 3 sezon, 6 izlenmemiş", tileDescription(show, turkish))

        val now = 1_700_000_000L
        assertEquals("1 dakika önce", formatRelative(now - 60, now, turkish))
        assertEquals("3 dakika önce", formatRelative(now - 180, now, turkish))
        assertEquals("2 saat sonra", formatRelative(now + 7_200, now, turkish))
        assertEquals("dün", formatRelative(now - 86_400, now, turkish))
        assertEquals("1 saat 12 dakika", spokenDuration(4_320_000, turkish))
        assertEquals("26 dk kaldı", formatTimeLeft(1_920_000, 3_480_000, turkish))
        assertEquals("S1 · B3", episodeLabel(1, 3, turkish))
        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, 2. Sezon 5. Bölüm, 26 dakika kaldı", tileDescription(episode, turkish))

        assertEquals(',', turkish.decimalSeparator)
        assertEquals("1,5 KB", formatBytes(1536, turkish))
        assertEquals("8,2 Mbps", formatBitrate(8_200_000, turkish))
        assertEquals("23,976 fps", frameRateLabel(23.976, turkish))
        // A language's name takes its capital as Turkish writes it, with the dotted İ.
        val audio = MediaStream(index = 1, kind = StreamKind.Audio, codec = "aac", language = "eng", channels = 2)
        assertEquals("İngilizce (AAC Stereo)", streamLabel(audio, turkish))
    }

    @Test
    fun japaneseHasOneFormAndPutsItsCounterRightAfterTheNumber() {
        fun seasons(n: Int) = cardSubtitle(item(ItemKind.Show, childCount = n), japanese)
        assertEquals("1シーズン", seasons(1))
        assertEquals("3シーズン", seasons(3))
        assertEquals("0話", cardSubtitle(item(ItemKind.Season, leafCount = 0), japanese))
        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("Severance, 3シーズン, 未視聴6話", tileDescription(show, japanese))

        val now = 1_700_000_000L
        assertEquals("1分前", formatRelative(now - 60, now, japanese))
        assertEquals("3分前", formatRelative(now - 180, now, japanese))
        assertEquals("2時間後", formatRelative(now + 7_200, now, japanese))
        assertEquals("昨日", formatRelative(now - 86_400, now, japanese))
        assertEquals("先週", formatRelative(now - 86_400 * 8, now, japanese))
        assertEquals("1時間12分", spokenDuration(4_320_000, japanese))
        assertEquals("58分", formatRuntime(3_480_000, japanese))
        assertEquals("1時間52分", formatRuntime(6_720_000, japanese))
        assertEquals("残り26分", formatTimeLeft(1_920_000, 3_480_000, japanese))
        assertEquals("1日1時間", formatUptime(90_000, japanese))
        assertEquals("S1 · E3", episodeLabel(1, 3, japanese))
        assertEquals("シーズン2", seasonTitle(null, 2, japanese))
        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, シーズン2 エピソード5, 残り26分", tileDescription(episode, japanese))

        // Japanese writes a decimal point, as English does.
        assertEquals('.', japanese.decimalSeparator)
        assertEquals("1.5 KB", formatBytes(1536, japanese))
        assertEquals("8.2 Mbps", formatBitrate(8_200_000, japanese))
        assertEquals("23.976 fps", frameRateLabel(23.976, japanese))
        val audio = MediaStream(index = 1, kind = StreamKind.Audio, codec = "aac", language = "eng", channels = 2)
        assertEquals("英語 (AAC ステレオ)", streamLabel(audio, japanese))
    }

    @Test
    fun koreanCountsWithOneFormAndWritesADecimalPoint() {
        fun seasons(n: Int) = cardSubtitle(item(ItemKind.Show, childCount = n), korean)
        assertEquals("시즌 1개", seasons(1))
        assertEquals("시즌 3개", seasons(3))
        assertEquals("에피소드 0개", cardSubtitle(item(ItemKind.Season, leafCount = 0), korean))
        val show = item(ItemKind.Show, childCount = 3, leafCount = 30, viewedLeafCount = 24)
        assertEquals("Severance, 시즌 3개, 안 본 에피소드 6개", tileDescription(show, korean))

        val now = 1_700_000_000L
        assertEquals("1분 전", formatRelative(now - 60, now, korean))
        assertEquals("3분 전", formatRelative(now - 180, now, korean))
        assertEquals("2시간 후", formatRelative(now + 7_200, now, korean))
        assertEquals("어제", formatRelative(now - 86_400, now, korean))
        assertEquals("1시간 12분", spokenDuration(4_320_000, korean))
        assertEquals("26분 남음", formatTimeLeft(1_920_000, 3_480_000, korean))
        assertEquals("S1 · E3", episodeLabel(1, 3, korean))
        val episode = item(ItemKind.Episode, index = 5, parentIndex = 2, grandparentTitle = "Glasshouse", durationMs = 3_480_000)
            .copy(userState = UserState(positionMs = 1_920_000))
        assertEquals("Severance, Glasshouse, 시즌 2 에피소드 5, 26분 남음", tileDescription(episode, korean))

        assertEquals('.', korean.decimalSeparator)
        assertEquals("1.5 KB", formatBytes(1536, korean))
        assertEquals("8.2 Mbps", formatBitrate(8_200_000, korean))
        assertEquals("23.976 fps", frameRateLabel(23.976, korean))
        val audio = MediaStream(index = 1, kind = StreamKind.Audio, codec = "aac", language = "eng", channels = 2)
        assertEquals("영어 (AAC 스테레오)", streamLabel(audio, korean))
    }

    @Test
    fun aBookHeardToItsEndIsFinishedInEveryLanguage() {
        val book = item(ItemKind.Audiobook).copy(title = "Harbor Lights", authors = listOf("Ilse Brandt"), userState = UserState(watched = true))
        assertEquals("Harbor Lights, Ilse Brandt, finished", tileDescription(book, english))
        assertEquals("Harbor Lights, Ilse Brandt, terminé", tileDescription(book, french))
        assertEquals("Harbor Lights, Ilse Brandt, terminado", tileDescription(book, spanish))
        assertEquals("Harbor Lights, Ilse Brandt, 已听完", tileDescription(book, wordsIn("zh-CN")))
        assertEquals("Harbor Lights, Ilse Brandt, 已聽完", tileDescription(book, wordsIn("zh-TW")))
        assertEquals("Harbor Lights, Ilse Brandt, wysłuchane", tileDescription(book, polish))
        assertEquals("Harbor Lights, Ilse Brandt, zu Ende gehört", tileDescription(book, german))
        assertEquals("Harbor Lights, Ilse Brandt, dinlendi", tileDescription(book, turkish))
        assertEquals("Harbor Lights, Ilse Brandt, 聴き終わり", tileDescription(book, japanese))
        assertEquals("Harbor Lights, Ilse Brandt, 다 들음", tileDescription(book, korean))
        // A video is still watched.
        assertEquals("Harbor Lights, vu", tileDescription(book.copy(kind = ItemKind.Movie, authors = emptyList()), french))
    }

    @Test
    fun streamsAndFilesInFrenchAndSpanish() {
        assertEquals("1,5 Ko", formatBytes(1536, french))
        assertEquals("1,5 KB", formatBytes(1536, spanish))
        assertEquals("8,2 Mbit/s", formatBitrate(8_200_000, french))
        assertEquals("Débit inconnu", mediaLine(MediaSummary(), french))
        assertEquals("23,976 i/s", frameRateLabel(23.976, french))
        assertEquals("Tout HDR", dynamicRangeFilterLabel(DynamicRangeFilter.Hdr, french))
        assertEquals("Dolby Vision", dynamicRangeFilterLabel(DynamicRangeFilter.DolbyVision, spanish))

        val audio = MediaStream(index = 1, kind = StreamKind.Audio, codec = "aac", language = "eng", channels = 2)
        assertEquals("Anglais (AAC Stéréo)", streamLabel(audio, french))
        assertEquals("Inglés (AAC Estéreo)", streamLabel(audio, spanish))
        // A title that names the language in English adds nothing.
        val subtitle = MediaStream(index = 2, kind = StreamKind.Subtitle, codec = "subrip", language = "ger", title = "German Forced", forced = true)
        assertEquals("Allemand (SRT, Forcés)", streamLabel(subtitle, french))
        assertEquals("Desconocido (AAC 5 canales)", streamLabel(audio.copy(language = null, channels = 5), spanish))

        val video = MediaStream(index = 0, kind = StreamKind.Video, codec = "hevc", dynamicRange = DynamicRange.DolbyVision, dvProfile = 8, dvBlCompat = 1, dvLevel = 6)
        assertEquals("Profil 8.1 · Niveau 6 · couche de base compatible HDR10", dolbyVisionDetails(video, french))
        assertEquals("Perfil 8.1 · Nivel 6 · capa base compatible con HDR10", dolbyVisionDetails(video, spanish))

        val job = TranscodeInfo(jobId = "j", video = StreamAction.Copy, videoIn = "HEVC", audio = StreamAction.Copy, audioIn = "EAC3 5.1", speed = 3.2)
        assertEquals("HEVC (copie) · EAC3 5.1 (copie) · 3,2×", transcodeSummary(job, french))
    }

    @Test
    fun languagesAreNamedInTheLanguageShown() {
        assertEquals("Anglais", languageName("eng", french))
        assertEquals("Portugais (BR)", languageName("pt-BR", french))
        assertEquals("Francés", languageName("fre", spanish))
        assertEquals("Langue inconnue", languageName("und", french))
        assertEquals("Mandarín", languageName("cmn", spanish))
        assertEquals("XX", languageName("xx", french))
        // English names stay the table's.
        assertEquals("Norwegian Bokmål", languageName("nob", english))
        assertEquals("Unknown", languageName("und", english))
    }

    private fun item(
        kind: ItemKind,
        index: Int? = null,
        parentIndex: Int? = null,
        grandparentTitle: String? = null,
        childCount: Int? = null,
        leafCount: Int? = null,
        viewedLeafCount: Int? = null,
        durationMs: Long? = null,
    ) = ItemSummary(
        id = 1, libraryId = 1, kind = kind, title = "Severance", index = index, parentIndex = parentIndex,
        grandparentTitle = grandparentTitle, childCount = childCount, leafCount = leafCount, viewedLeafCount = viewedLeafCount,
        durationMs = durationMs,
    )
}
