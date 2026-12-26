package app.pley.android.screens.livetv

import app.pley.android.model.LiveRecording
import app.pley.android.model.LiveSummary
import app.pley.android.model.PleyJson
import java.io.File
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Live TV's Recordings rules against packages/tv/test/fixtures/recordings.json,
 * the rules every app follows: what plays, the rows and their order, where
 * each recording starts, and when Live TV shows and which views it offers.
 */
class LiveRecordingsTest {
    private val fixture: JsonObject by lazy {
        val here = File("").absoluteFile
        val file = generateSequence(here) { it.parentFile }
            .map { File(it, "packages/tv/test/fixtures/recordings.json") }
            .firstOrNull { it.isFile }
            ?: error("no packages/tv/test/fixtures/recordings.json above $here")
        PleyJson.parseToJsonElement(file.readText()).jsonObject
    }

    private fun ids(value: Any?): List<Long> = (value as JsonArray).map { it.jsonPrimitive.long }

    @Test
    fun recentlyRecordedHoldsAsManyAsTheFixtureSays() {
        assertEquals(fixture.getValue("recent_limit").jsonPrimitive.int, LiveRecordings.RECENT)
    }

    @Test
    fun everyCaseHasTheFixturesRows() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertEquals(4, cases.size)
        for (case in cases) {
            val name = case.getValue("name").jsonPrimitive.content
            val recordings = PleyJson.decodeFromJsonElement(ListSerializer(LiveRecording.serializer()), case.getValue("recordings"))
            val out = case.getValue("out").jsonObject
            val rows = LiveRecordings.rows(recordings)

            assertEquals("$name: recent", ids(out["recent"]), rows.recent.map { it.id })
            assertEquals("$name: films", ids(out["films"]), rows.films.map { it.id })
            assertEquals("$name: empty", out.getValue("empty").jsonPrimitive.boolean, rows.empty)
            val shows = out.getValue("shows").jsonArray.map { it.jsonObject }
            assertEquals("$name: shows", shows.map { it.getValue("group").jsonPrimitive.content }, rows.shows.map { it.group })
            for ((expected, show) in shows.zip(rows.shows)) {
                val group = show.group
                assertEquals("$name, $group: title", expected.getValue("title").jsonPrimitive.content, show.title)
                assertEquals("$name, $group: count", expected.getValue("count").jsonPrimitive.int, show.count)
                assertEquals("$name, $group: unwatched", expected.getValue("unwatched").jsonPrimitive.int, show.unwatched)
                assertEquals("$name, $group: latest", expected.getValue("latest").jsonPrimitive.long, show.latest.id)
                assertEquals("$name, $group: episodes", ids(expected["episodes"]), show.episodes.map { it.id })
            }

            // Where each that plays starts; the others don't play at all.
            val starts = out.getValue("start_ms").jsonObject.mapKeys { it.key.toLong() }.mapValues { it.value.jsonPrimitive.long }
            assertEquals("$name: what plays", starts.keys, recordings.filter(LiveRecordings::plays).map { it.id }.toSet())
            for (recording in recordings) {
                val start = starts[recording.id]
                val request = LiveRecordings.playRequest(recording)
                if (start == null) {
                    assertNull("$name, ${recording.id}: plays", request)
                } else {
                    assertEquals("$name, ${recording.id}: start", start, LiveRecordings.startMs(recording))
                    assertEquals("$name, ${recording.id}: item", recording.itemId, request?.itemId)
                    assertEquals("$name, ${recording.id}: request's start", start, request?.startMs)
                }
            }
        }
    }

    @Test
    fun liveTvShowsWithChannelsOrRecordings() {
        val cases = fixture.getValue("live").jsonArray.map { it.jsonObject }
        assertEquals(4, cases.size)
        for (case in cases) {
            val name = case.getValue("name").jsonPrimitive.content
            val available = case.getValue("available").jsonPrimitive.boolean
            val hasRecordings = case.getValue("has_recordings").jsonPrimitive.boolean
            val summary = LiveSummary(available = available, allowed = true, hasRecordings = hasRecordings)
            val out = case.getValue("out").jsonObject
            val shown = out.getValue("shown").jsonPrimitive.boolean
            assertEquals("$name: shown", shown, summary.shown)
            val views = out.getValue("views").jsonArray.map { it.jsonPrimitive.content }
            // With no way in, a page still open has the channels' views, which say there are none.
            val offered = if (shown) views else KEPT.map { it.name.lowercase() }
            assertEquals("$name: views", offered, LiveTv.views(available, hasRecordings).map { it.name.lowercase() })
            when (val opens = out.getValue("opens").takeUnless { it is JsonNull }?.jsonPrimitive?.content) {
                // The view kept, Guide or Channels, whichever it is.
                "kept" -> for (kept in KEPT) {
                    assertEquals("$name: opens", kept, LiveTv.shownView(available, hasRecordings, kept, recordings = false))
                    // Recordings, once chosen, shows only while it is offered.
                    val chosen = if ("recordings" in views) LiveView.Recordings else kept
                    assertEquals("$name: Recordings chosen", chosen, LiveTv.shownView(available, hasRecordings, kept, recordings = true))
                }
                "recordings" -> for (kept in KEPT) assertEquals("$name: opens", LiveView.Recordings, LiveTv.shownView(available, hasRecordings, kept, recordings = false))
                null -> {
                    assertEquals(name, false, shown)
                    for (kept in KEPT) assertEquals("$name: still open", kept, LiveTv.shownView(available, hasRecordings, kept, recordings = true))
                }
                else -> error("$name: opens $opens")
            }
        }
    }

    @Test
    fun aShowsTileIsTheSameWhicheverRecordingIsItsNewest() {
        fun recorded(id: Long, group: String) = LiveRecording(id = id, state = LiveRecording.DONE, itemId = 1000 + id, title = group, group = group, start = id)
        val before = LiveRecordings.rows(listOf(recorded(1, "quiznight"), recorded(2, "eveningnews"))).shows.associate { it.group to it.tileId }
        val after = LiveRecordings.rows(listOf(recorded(1, "quiznight"), recorded(2, "eveningnews"), recorded(3, "quiznight"))).shows.associate { it.group to it.tileId }
        assertEquals(before, after)
        assertEquals(2, before.values.toSet().size)
    }

    @Test
    fun theViewKeptIsNeverRecordings() {
        assertEquals(LiveView.Guide, LiveTv.keptView("Guide"))
        assertEquals(LiveView.Channels, LiveTv.keptView("Channels"))
        assertNull(LiveTv.keptView("Recordings"))
        assertNull(LiveTv.keptView("guide"))
        assertNull(LiveTv.keptView(null))
    }

    private companion object {
        /** The views Live TV keeps to open on. */
        val KEPT = listOf(LiveView.Guide, LiveView.Channels)
    }
}
