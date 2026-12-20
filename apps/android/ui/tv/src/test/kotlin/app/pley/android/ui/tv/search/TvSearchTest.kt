package app.pley.android.ui.tv.search

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import app.pley.android.common.Tier
import app.pley.android.designsystem.tile.ArtworkTileModel
import app.pley.android.model.DiscoverPage
import app.pley.android.model.DiscoverTitle
import app.pley.android.model.LiveChannel
import app.pley.android.screens.requests.RequestProblem
import app.pley.android.screens.search.SearchGroup
import app.pley.android.screens.search.SearchGroupKind
import app.pley.android.screens.search.SearchResultsState
import app.pley.android.screens.search.SearchUiState
import app.pley.android.screens.search.TmdbSection
import app.pley.android.testing.Fixtures
import app.pley.android.ui.tv.kit.focused
import app.pley.android.ui.tv.kit.press
import app.pley.android.ui.tv.theme.TvTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Search with the remote (design spec §4.5, D-pad rules 1 and 7): focus
 * starts on the field; Down goes into the results' rows and Up back to
 * the field; recent searches are chips under it, which move only when
 * one would pass the gutter or the safe area's edge. After the results,
 * for a profile that may ask, Discover's row of what TMDB has
 * (packages/tv's requests.test.tsx, "search").
 */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w960dp-h540dp-xhdpi")
class TvSearchTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val opened = mutableListOf<Pair<SearchGroupKind, Long>>()
    private val chosen = mutableListOf<String>()
    private val watched = mutableListOf<Long>()
    private val tmdbOpened = mutableListOf<DiscoverTitle>()
    private val allOf = mutableListOf<String>()
    private var tmdbRetries = 0

    private fun show(state: SearchUiState<ArtworkTileModel>, tmdb: TmdbSection = TmdbSection.Hidden, reduced: Boolean = true) {
        compose.setContent {
            TvTheme(Tier.T2, reducedMotion = reduced) {
                TvSearchContent(
                    state = state,
                    field = TextFieldState(state.query),
                    onSearch = {},
                    onRecent = { chosen += it },
                    onClearRecent = {},
                    onOpen = { group, id -> opened += group to id },
                    onActions = {},
                    onWatch = { watched += it.id },
                    tmdb = tmdb,
                    onTmdbRetry = { tmdbRetries++ },
                    onTmdbOpen = { tmdbOpened += it },
                    onTmdbAll = { allOf += it },
                )
            }
        }
        compose.waitForIdle()
    }

    private fun tile(id: Long, title: String) = ArtworkTileModel(id = id, title = title, description = title)

    @Test
    fun focusStartsOnTheFieldAndDownGoesIntoTheResults() {
        val groups = listOf(
            SearchGroup(SearchGroupKind.Movies, listOf(tile(1, "Northern Lights"), tile(2, "North Star")), listOf(1, 2)),
            SearchGroup(SearchGroupKind.Episodes, listOf(tile(3, "The North Wind")), listOf(3)),
        )
        show(SearchUiState("north", emptyList(), SearchResultsState.Ready("north", groups, loading = false)))
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
        compose.onNodeWithText("Movies").assertExists()
        compose.onNodeWithText("Episodes").assertExists()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("Northern Lights"))
        compose.press(Key.DirectionRight)
        compose.press(Key.Enter)
        assertEquals(listOf(SearchGroupKind.Movies to 2L), opened)
        compose.press(Key.DirectionLeft)
        compose.press(Key.DirectionUp)
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
    }

    @Test
    fun selectOnTheFieldMovesFocusIntoItsTextWithoutLettingGo() {
        val field = TextFieldState()
        var watching = false
        var letGo = false
        compose.setContent {
            TvTheme(Tier.T2, reducedMotion = true) {
                Box(
                    Modifier.fillMaxSize().onFocusChanged { if (watching && !it.hasFocus) letGo = true },
                ) {
                    TvSearchContent(
                        state = SearchUiState("", emptyList(), SearchResultsState.Idle),
                        field = field,
                        onSearch = {},
                        onRecent = {},
                        onClearRecent = {},
                        onOpen = { _, _ -> },
                        onActions = {},
                    )
                }
            }
        }
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
        watching = true
        compose.press(Key.DirectionCenter)
        // A moment with no focus is one a list around the field (Live TV's categories) fills itself.
        assertFalse("Focus left the page between Select and the text", letGo)
        compose.onNode(hasSetTextAction()).assertIsFocused()
    }

    @Test
    fun channelsFoundAreARowBetweenTitlesAndPeopleThatPlays() {
        val groups = listOf(
            SearchGroup(SearchGroupKind.Movies, listOf(tile(1, "Northern Lights")), listOf(1)),
            SearchGroup(SearchGroupKind.People, listOf(tile(70, "Lena North")), listOf(70)),
        )
        val channels = listOf(LiveChannel(id = 7, name = "North Sport", number = "101"), LiveChannel(id = 8, name = "North News"))
        show(SearchUiState("north", emptyList(), SearchResultsState.Ready("north", groups, loading = false, channels = channels)))
        compose.onNodeWithText("Live TV").assertExists()
        compose.onNodeWithTag(TV_SEARCH_CHANNEL + 7).assertExists()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("Northern Lights"))
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionRight)
        compose.press(Key.Enter)
        assertEquals(listOf(8L), watched)
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("Lena North"))
    }

    @Test
    fun theChannelRowBringsItsFocusedChannelToTheGutterAsRowsDo() {
        val groups = listOf(SearchGroup(SearchGroupKind.Movies, listOf(tile(1, "Northern Lights")), listOf(1)))
        val channels = (1L..12L).map { LiveChannel(id = it, name = "North $it", number = "$it") }
        show(SearchUiState("north", emptyList(), SearchResultsState.Ready("north", groups, loading = false, channels = channels)))
        compose.press(Key.DirectionDown, times = 2)
        compose.press(Key.DirectionRight, times = 3)
        // The fourth channel, at the gutter, 96 dp in, where the rows' tiles come.
        assertEquals(96f, compose.onNodeWithTag(TV_SEARCH_CHANNEL + 4).getBoundsInRoot().left.value, 1f)
        compose.press(Key.DirectionRight)
        assertEquals(96f, compose.onNodeWithTag(TV_SEARCH_CHANNEL + 5).getBoundsInRoot().left.value, 1f)
        compose.press(Key.Enter)
        assertEquals(listOf(5L), watched)
    }

    @Test
    fun recentSearchesAreChipsUnderTheField() {
        show(SearchUiState("", listOf("north", "halcyon"), SearchResultsState.Idle))
        compose.onNodeWithText("Recent searches").assertExists()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasText("north"))
        compose.press(Key.DirectionRight)
        compose.press(Key.Enter)
        assertEquals(listOf("halcyon"), chosen)
        // The chips go once results come: focus waits on the field.
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
    }

    @Test
    fun aRecentSearchMayBeNamedAsTheClearButtonsRow() {
        show(SearchUiState("", listOf("pley.clear"), SearchResultsState.Idle))
        compose.onNodeWithText("pley.clear").assertExists()
        compose.onNodeWithText("Clear").assertExists()
    }

    /** TMDB's trending titles, as its search finds them for [query]. */
    private fun tmdbFound(query: String) =
        TmdbSection.Ready(query, Fixtures.decode<DiscoverPage>("discover/trending.json").results, origin = "http://127.0.0.1:1")

    @Test
    fun discoverComesAfterTheLibrariesResultsWithSeeAll() {
        val groups = listOf(SearchGroup(SearchGroupKind.Movies, listOf(tile(1, "Northern Lights")), listOf(1)))
        val tmdb = tmdbFound("north")
        show(SearchUiState("north", emptyList(), SearchResultsState.Ready("north", groups, loading = false)), tmdb)
        compose.onNodeWithText("Discover").assertExists()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("Northern Lights"))
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("The Wild Robot", substring = true))
        compose.press(Key.Enter)
        assertEquals(listOf(tmdb.titles.first()), tmdbOpened)
        // See all, after the titles.
        compose.press(Key.DirectionRight, tmdb.titles.size)
        compose.press(Key.Enter)
        assertEquals(listOf("north"), allOf)
    }

    @Test
    fun withNothingInTheLibrariesTheLineSaysSoAboveDiscover() {
        show(SearchUiState("robot", emptyList(), SearchResultsState.Empty("robot")), tmdbFound("robot"))
        compose.onNodeWithText("Nothing in your libraries matches").assertExists()
        compose.onNodeWithText("No results for “robot”").assertDoesNotExist()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasContentDescription("The Wild Robot", substring = true))
        compose.press(Key.DirectionUp)
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
    }

    @Test
    fun whenTmdbDoesntAnswerTheRowSaysSoWithRetry() {
        show(SearchUiState("robot", emptyList(), SearchResultsState.Empty("robot")), TmdbSection.Failed("robot", RequestProblem.TmdbDown))
        compose.onNodeWithText("Nothing in your libraries matches").assertExists()
        compose.onNodeWithText("TMDB isn't answering").assertExists()
        compose.press(Key.DirectionDown)
        compose.focused().assert(hasText("Retry"))
        compose.press(Key.Enter)
        assertEquals(1, tmdbRetries)
        // Asked again: focus waits on the field.
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
    }

    @Test
    fun whileTmdbIsAskedTheRowIsStill() {
        show(SearchUiState("robot", emptyList(), SearchResultsState.Empty("robot")), TmdbSection.Loading("robot"))
        compose.onNodeWithText("Discover").assertExists()
        // Nothing in it takes focus: Down stays on the field.
        compose.press(Key.DirectionDown)
        compose.onNodeWithTag(TV_SEARCH_FIELD).assertIsFocused()
    }

    @Test
    fun recentChipsMoveOnlyWhenOneWouldPassTheEdge() {
        show(SearchUiState("", List(12) { "a longer search $it" }, SearchResultsState.Idle))
        compose.press(Key.DirectionDown)
        // Along the chips that show between the gutter and the safe area's edge, nothing moves.
        compose.press(Key.DirectionRight, times = 5)
        compose.focused().assert(hasText("a longer search 5"))
        assertEquals(96f, compose.onNodeWithText("a longer search 0").getBoundsInRoot().left.value, 1f)
        // On to Clear, past the edge: the row moves just far enough for it, to the safe area's edge.
        compose.press(Key.DirectionRight, times = 7)
        compose.press(Key.DirectionLeft)
        assertEquals(912f, compose.onNodeWithText("Clear").getBoundsInRoot().right.value, 1f)
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun recentChipsGlideOver150MsEasedOutWhenTheyMove() {
        show(SearchUiState("", List(18) { "a longer search $it" }, SearchResultsState.Idle), reduced = false)
        compose.press(Key.DirectionDown)
        compose.mainClock.autoAdvance = false
        // Right until a chip would pass the edge: that press moves the row as rows move, eased out,
        // each frame moving it no more than the one before. The first chip to pass the edge may pass
        // it by a few dp only, a move soon over; the next ones are a chip's width, 150 ms and so
        // several frames.
        var glides = 0
        for (chip in 1..17) {
            // Where the chip focus goes to is drawn says how far the row has moved: the first chip
            // leaves the row as it goes.
            val next = compose.onNodeWithText("a longer search $chip")
            var at = next.getBoundsInRoot().left.value
            compose.onRoot().performKeyInput { pressKey(Key.DirectionRight) }
            val steps = mutableListOf<Float>()
            repeat(20) {
                compose.mainClock.advanceTimeByFrame()
                val now = next.getBoundsInRoot().left.value
                if (now != at) steps += at - now
                at = now
            }
            if (steps.isEmpty()) continue
            assertTrue("$steps at chip $chip", steps.zipWithNext().all { (a, b) -> b <= a + 0.5f })
            if (steps.size >= 5) glides++
        }
        assertTrue("The chips never glided", glides > 0)
    }

    @Test
    fun noResultsSaysSo() {
        show(SearchUiState("zzz", emptyList(), SearchResultsState.Empty("zzz")))
        compose.onNodeWithText("No results for “zzz”").assertExists()
        compose.onNodeWithText("Try a different spelling or fewer words.").assertExists()
    }
}
