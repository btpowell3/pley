package app.pley.android.screens.livetv

import app.pley.android.data.LiveTvRepository
import app.pley.android.data.Loadable
import app.pley.android.data.valueOrNull
import app.pley.android.model.LiveCategory
import app.pley.android.model.LiveChannel
import app.pley.android.model.LiveChannelPage
import app.pley.android.model.LiveGroup
import app.pley.android.model.LiveGuide
import app.pley.android.model.LiveProgram
import java.time.Instant
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn

/**
 * What a Live TV page shows: the guide (channels by time), the channels as
 * cards, or the recordings. Only the first two are kept for the profile
 * ([LiveTv.keptView]): coming back, Live TV opens on the one kept.
 */
enum class LiveView { Guide, Channels, Recordings }

/** A region ("UK") gathering its groups ("UK| Sport", "UK| News"…), with their channels' [count]. */
data class GroupRegion(val region: String, val groups: List<LiveGroup>, val count: Int)

/**
 * The groups as the categories list them (the web's CategoryRail
 * `groupSections`): [regions] in alphabetical order, each opening to its
 * groups, then [others] (no region, or a region of one group) in the
 * provider's order. With fewer than two regions, every group is in
 * [others], in the provider's order.
 */
data class GroupSections(val regions: List<GroupRegion>, val others: List<LiveGroup>)

/**
 * A category's channels as far as they are loaded: [total] in the list
 * (`null` until its first page is in), and the pages in, by number.
 */
data class ChannelPages(
    val total: Int? = null,
    val pages: Map<Int, List<LiveChannel>> = emptyMap(),
    /** The first page failed, with nothing to show. */
    val error: Throwable? = null,
) {
    /** The channel at [index], once its page is in. */
    operator fun get(index: Int): LiveChannel? = pages[index / LiveTvRepository.PAGE]?.getOrNull(index % LiveTvRepository.PAGE)

    /** Every channel loaded, in order. */
    val loaded: List<LiveChannel> get() = pages.toSortedMap().values.flatten()
}

/** Live TV's rules, shared by its pages and its player, the web's (apps/web/src/pages/livetv). */
object LiveTv {
    /** The guide's columns: half an hour each. */
    const val SLOT_S = 30 * 60L

    /** How far ahead the guide goes from where it starts. */
    const val GUIDE_SPAN_S = 48 * 3600L

    /**
     * The views Live TV offers (packages/tv/test/fixtures/recordings.json,
     * `live`): with channels ([available]) the guide and the channels, and
     * the recordings while there are some ([hasRecordings]); without
     * channels, the recordings alone. With neither, Live TV has no way in,
     * and a page still open has the guide and the channels, which say that
     * there are none.
     */
    fun views(available: Boolean, hasRecordings: Boolean): List<LiveView> = when {
        hasRecordings && !available -> listOf(LiveView.Recordings)
        hasRecordings -> listOf(LiveView.Guide, LiveView.Channels, LiveView.Recordings)
        else -> listOf(LiveView.Guide, LiveView.Channels)
    }

    /**
     * The view Live TV shows: Recordings while there are some, once chosen
     * ([recordings]) or without channels; else the one [kept], Guide or
     * Channels.
     */
    fun shownView(available: Boolean, hasRecordings: Boolean, kept: LiveView, recordings: Boolean): LiveView =
        if (hasRecordings && (!available || recordings)) LiveView.Recordings else kept

    /** [name], kept for the profile, as a view to open on: Guide or Channels, never Recordings; `null` for anything else. */
    fun keptView(name: String?): LiveView? = when (name) {
        LiveView.Guide.name -> LiveView.Guide
        LiveView.Channels.name -> LiveView.Channels
        else -> null
    }

    /** The regions of two or more groups, alphabetically, then the rest in the provider's order; one list with fewer than two regions. */
    fun groupSections(groups: List<LiveGroup>): GroupSections {
        val regions = groups.filter { it.region != null }.groupBy { it.region!! }
            .filterValues { it.size > 1 }
            .map { (region, gs) -> GroupRegion(region, gs, gs.sumOf { it.count }) }
            .sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.region })
        if (regions.size < 2) return GroupSections(emptyList(), groups)
        val gathered = regions.mapTo(HashSet()) { it.region }
        return GroupSections(regions, groups.filter { it.region == null || it.region !in gathered })
    }

    /** The groups a search names, as quick links beside its channels (the web's, a dozen at most). */
    fun foundGroups(groups: List<LiveGroup>, query: String): List<LiveGroup> {
        val q = caseless(query.trim())
        if (q.isEmpty()) return emptyList()
        return groups.filter { caseless(it.name).contains(q) }.take(FOUND_GROUPS)
    }

    /**
     * [text] in small letters with Turkish's dotted and dotless i alike, for a
     * search to find it: "İSTANBUL", "Istanbul" and "ıstanbul" are all
     * "istanbul". `lowercase()` alone makes "İ" an "i" with a dot above, which a
     * typed "i" doesn't find, and a keyboard without "ı" or "İ" types "i" or "I".
     */
    private fun caseless(text: String): String = text.replace('İ', 'i').replace('ı', 'i').lowercase()

    /** At most this many groups show for a search. */
    const val FOUND_GROUPS = 12

    /** Where the guide starts for [now] (unix seconds): the start of the half hour before the one it is in. */
    fun guideStart(now: Long): Long = Math.floorDiv(now, SLOT_S) * SLOT_S - SLOT_S

    /**
     * The guide's chunks that cover [from] to [to], and one either side, so
     * what comes into view next is there already; none before [start] or
     * past its span.
     */
    fun chunks(start: Long, from: Long, to: Long): List<Long> {
        val size = LiveTvRepository.GUIDE_CHUNK_S
        val first = Math.floorDiv(maxOf(from, start), size) * size - size
        val last = Math.floorDiv(minOf(to, start + GUIDE_SPAN_S), size) * size + size
        val floor = Math.floorDiv(start, size) * size
        return (first..last step size).filter { it >= floor && it < start + GUIDE_SPAN_S }
    }

    /** The programs of [guides] by channel, each list by start, one program per start. */
    fun merge(guides: List<LiveGuide>): Map<Long, List<LiveProgram>> {
        val out = HashMap<Long, MutableMap<Long, LiveProgram>>()
        for (guide in guides) {
            for ((channel, programs) in guide.programs) {
                val known = out.getOrPut(channel) { HashMap() }
                for (p in programs) known.putIfAbsent(p.start, p)
            }
        }
        return out.mapValues { (_, byStart) -> byStart.values.sortedBy { it.start } }
    }

    /** The programs that show between [from] and [to] (unix seconds). */
    fun between(programs: List<LiveProgram>?, from: Long, to: Long): List<LiveProgram> =
        programs.orEmpty().filter { it.stop > from && it.start < to }

    /** A program's rest at [now], as hours and minutes ("1 h 5 min left"). */
    fun left(program: LiveProgram, now: Long): Pair<Int, Int> {
        val minutes = maxOf(1, Math.round((program.stop - now) / 60.0).toInt())
        return minutes / 60 to minutes % 60
    }

    /**
     * How many days [seconds]'s date is from [now]'s (unix seconds) in
     * [zone]: 1 tomorrow, -1 yesterday. Dates, not 24-hour steps: a day is
     * 23 or 25 hours when daylight saving starts or ends.
     */
    fun daysApart(seconds: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): Long =
        ChronoUnit.DAYS.between(Instant.ofEpochSecond(now).atZone(zone).toLocalDate(), Instant.ofEpochSecond(seconds).atZone(zone).toLocalDate())
}

/**
 * The channel last watched: a list opens back at it, coming back from the
 * player. Kept for the profile too ([app.pley.android.data.LiveTvViews]),
 * which sets it again after a restart.
 */
object LastWatched {
    val channel = MutableStateFlow<Long?>(null)
}

/**
 * The channel a page opens the live player on, as the page has it: the
 * player shows it at once (its tuning card's logo, number, name and
 * what's on) rather than black until the server says what the channel
 * is. Handed over in memory, as [LastWatched] is; the player of that
 * channel takes it once.
 */
object ChannelHandoff {
    private val given = AtomicReference<LiveChannel?>(null)

    /** [channel] is about to be watched. */
    fun give(channel: LiveChannel) = given.set(channel)

    /** The channel given for [id], once; `null` when none was, or another. */
    fun take(id: Long): LiveChannel? = given.getAndSet(null)?.takeIf { it.id == id }
}

/**
 * A category's channels a page at a time, as a list scrolls ([showing]):
 * its first page (which says how many there are) and the pages covering
 * the rows in view, so a lineup of tens of thousands costs what's on
 * screen. A page that failed is asked for again once [RETRY_MS] have
 * passed, as the list moves (Samsung's ChannelPaging). Made and used on
 * the main thread; [clock] is in ms.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ChannelPaging(
    private val live: LiveTvRepository,
    category: Flow<LiveCategory>,
    query: Flow<String>,
    scope: CoroutineScope,
    private val clock: () -> Long = System::currentTimeMillis,
) {
    private val rows = MutableStateFlow(0..0)

    /** Moved on to collect the pages wanted again: the cache asks the server again for those that failed. */
    private val again = MutableStateFlow(0)

    /** The pages that failed, by number, and when. */
    private val failed = HashMap<Int, Long>()

    val pages: StateFlow<ChannelPages> = combine(category.distinctUntilChanged(), query.map { it.trim() }.distinctUntilChanged(), ::Pair)
        .flatMapLatest { (c, q) ->
            failed.clear()
            combine(rows.map { pagesFor(it) }.distinctUntilChanged(), again, ::Pair).flatMapLatest { (wanted, _) ->
                combine(wanted.map { p -> live.page(c, q, p).map { p to it } }) { loads -> pagesOf(loads.toList()) }
            }
        }
        .stateIn(scope, SharingStarted.WhileSubscribed(LiveTvViewModel.STOP_AFTER_MS), ChannelPages())

    /** Rows [first] to [last] are in view (a few either side are asked for with them). Cheap: call it as the list scrolls. */
    fun showing(first: Int, last: Int) {
        rows.value = first.coerceAtLeast(0)..last.coerceAtLeast(first)
        // Moving on, a page that failed a while ago is asked for again: its skeleton rows would
        // otherwise stay until the category changed or Live TV was asked for again.
        val now = clock()
        val wanted = pagesFor(rows.value)
        if (wanted.any { p -> failed[p]?.let { now - it >= RETRY_MS } == true }) {
            wanted.forEach(failed::remove)
            again.value++
        }
    }

    private fun pagesFor(range: IntRange): List<Int> {
        val from = (range.first - MARGIN).coerceAtLeast(0) / LiveTvRepository.PAGE
        val to = (range.last + MARGIN) / LiveTvRepository.PAGE
        return (setOf(0) + (from..to)).sorted()
    }

    private fun pagesOf(loads: List<Pair<Int, Loadable<LiveChannelPage>>>): ChannelPages {
        val now = clock()
        for ((p, load) in loads) if (load is Loadable.Failed) failed.putIfAbsent(p, now) else failed.remove(p)
        val first = loads.firstOrNull { it.first == 0 }?.second
        val total = first?.valueOrNull?.total
        // A page past the end (the list got shorter) shows nothing.
        val pages = loads.mapNotNull { (p, load) -> load.valueOrNull?.let { page -> p to page.channels } }.toMap()
        return ChannelPages(total, pages, (first as? Loadable.Failed)?.takeIf { total == null }?.error)
    }

    companion object {
        /** A page that failed is asked for again this long after, as the list moves. */
        const val RETRY_MS = 10_000L

        /** Rows asked for either side of what shows. */
        private const val MARGIN = 20
    }
}

/**
 * Where Live TV's changes run (a favorite set): to their end on the main
 * thread's loop, whatever happens to the screen that asked.
 */
internal val LiveWork: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
