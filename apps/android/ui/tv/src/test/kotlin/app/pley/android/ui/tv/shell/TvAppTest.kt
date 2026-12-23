package app.pley.android.ui.tv.shell

import android.graphics.drawable.ColorDrawable
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertiesAndroid
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.requestFocus
import androidx.lifecycle.Lifecycle
import androidx.navigation3.runtime.NavKey
import androidx.test.core.app.ApplicationProvider
import app.pley.android.auth.DevicePoll
import app.pley.android.auth.Needs
import app.pley.android.common.TestTags
import app.pley.android.data.Loadable
import app.pley.android.data.RequestNotice
import app.pley.android.data.Settings
import app.pley.android.designsystem.theme.Appearance
import app.pley.android.designsystem.theme.PleyPalette
import app.pley.android.designsystem.theme.PleyTheme
import app.pley.android.model.ItemDetail
import app.pley.android.model.ItemKind
import app.pley.android.model.Library
import app.pley.android.model.LibraryKind
import app.pley.android.model.LiveRecording
import app.pley.android.model.LiveSummary
import app.pley.android.model.Me
import app.pley.android.model.TitleKind
import app.pley.android.screens.PleyKey
import app.pley.android.screens.onboarding.ProfileGate
import app.pley.android.screens.requests.RequestsEntry
import app.pley.android.testing.screens.onboarding.FakeOnboardingSource
import app.pley.android.ui.tv.item.TV_ITEM_PAGE
import app.pley.android.ui.tv.onboarding.LocalOnboardingSource
import app.pley.android.ui.tv.kit.focused
import app.pley.android.ui.tv.kit.press
import app.pley.android.ui.tv.livetv.TV_LIVE_RECORDED_SHOW
import app.pley.android.ui.tv.livetv.TV_LIVE_RECORDINGS
import app.pley.android.ui.tv.livetv.TV_LIVE_VIEW
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.update
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The frame with the D-pad and Back (D-pad rule 11): initial focus on every
 * start screen, the rail and content, the Back sequence, and a row's focus
 * coming back after Back. Home and the item page are the real ones, over
 * the JSON fixtures ([TvTestGraph]; an item's details stay loading); the
 * screens not built yet are placeholders.
 */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w960dp-h540dp-land-television-xhdpi", application = TvTestApplication::class)
class TvAppTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private var exits = 0

    /** What the home screen's Watch Next row had play. */
    private val played = mutableListOf<Long>()

    /** "Who's watching?" counts in the process the tests share: none shows before each. */
    @Before
    fun noProfilesShowing() = ProfileGate.reset()

    private class FakeSource(
        private val facts: StartFacts,
        libraries: List<Library>,
        override val requests: Flow<RequestsEntry>,
        private val queue: MutableStateFlow<List<TvNotice>>,
        override val liveTv: Flow<Boolean>,
    ) : TvShellSource {
        override suspend fun startFacts() = facts

        override val libraries: Flow<List<Library>> = MutableStateFlow(libraries)

        override val profile: Flow<RailProfile?> = MutableStateFlow(RailProfile("Anna"))

        override suspend fun keepUpdated() = Unit

        override val notices: Flow<List<TvNotice>> = queue

        override fun dismiss(notice: RequestNotice) = queue.update { it.filterNot { n -> n.notice.key == notice.key } }

        override val castRefused = MutableSharedFlow<Unit>(extraBufferCapacity = 4)

        override val signedOut = MutableSharedFlow<String>(extraBufferCapacity = 4)
    }

    private lateinit var source: FakeSource

    /** The way into requests the rail shows, and the news to pop up. */
    private val requests = MutableStateFlow(RequestsEntry.None)
    private val notices = MutableStateFlow<List<TvNotice>>(emptyList())

    /** The rail has Live TV: not unless a test says. */
    private val liveTv = MutableStateFlow(false)

    private val onboarding = FakeOnboardingSource().apply {
        active.value = "http://s"
        profiles = FakeOnboardingSource.household()
    }

    private val home = StartFacts(server = "http://192.168.1.20:7539", signedIn = true)
    private val threeLibraries = listOf(Library(1, "Movies", LibraryKind.Movies), Library(2, "Shows", LibraryKind.Shows), Library(3, "Music", LibraryKind.Music))

    private fun app(facts: StartFacts = home, placeholder: @Composable (NavKey) -> Unit = { Placeholder(it) }) {
        start(facts, placeholder)
        // Every screen starts with focus (D-pad rule 1): Home once its rows are shaped, off the
        // main thread, which waiting for the main thread to be idle doesn't wait for.
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(isFocused()).fetchSemanticsNodes().isNotEmpty() }
    }

    /** The window, which has focus until a test gives it to another one. */
    private val window = object : WindowInfo {
        override var isWindowFocused by mutableStateOf(true)
    }

    /** The app, without waiting for its first screen. */
    private fun start(facts: StartFacts = home, placeholder: @Composable (NavKey) -> Unit = { Placeholder(it) }) =
        compose.setContent { CompositionLocalProvider(LocalWindowInfo provides window) { Shell(facts, placeholder) } }

    @Composable
    private fun Shell(facts: StartFacts, placeholder: @Composable (NavKey) -> Unit = { Placeholder(it) }, opened: Flow<Long?> = emptyFlow()) {
        // Getting in reads a fake server: a household of four, a code to show, nobody on the network.
        CompositionLocalProvider(LocalOnboardingSource provides onboarding) {
            TvApp(
                FakeSource(facts, threeLibraries, requests, notices, liveTv).also { source = it },
                onExit = { exits++ },
                reducedMotion = true,
                placeholder = placeholder,
                opened = opened,
                onOpened = { played += it },
            )
        }
    }

    private val testGraph get() = ApplicationProvider.getApplicationContext<TvTestApplication>().screensGraph as TvTestGraph

    /** Home's data in the test graph, which a test can hold back. */
    private val homeData get() = testGraph.sources.home

    /** Waits for [text], which a screen shows once its state is worked out off the main thread. */
    private fun waitFor(text: String, ofContentDescription: Boolean = false) {
        val matcher = if (ofContentDescription) hasContentDescription(text) else hasText(text)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() }
        compose.waitForIdle()
    }

    private fun back() {
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
    }

    private fun railEntry(id: String) = compose.onNodeWithTag("${TestTags.TV_RAIL}.$id")

    private fun focusedDescription(): String = compose.onAllNodes(isFocused()).fetchSemanticsNodes().firstOrNull()
        ?.config?.getOrElse(SemanticsProperties.ContentDescription) { emptyList() }?.joinToString().orEmpty()

    @Test
    fun serversStartsFocused() {
        app(StartFacts(null, false))
        compose.onNodeWithText("Choose your server").assertExists()
        compose.onNodeWithText("Enter an address").assertIsFocused()
    }

    @Test
    fun linkStartsFocused() {
        app(StartFacts("http://s", false))
        compose.onNodeWithText("Sign in to Pley").assertExists()
        compose.onNodeWithText("Change server").assertIsFocused()
    }

    /** The window's color: the page's, which ThemedWindow sets as the shell draws. */
    private fun windowColor(): Int = (compose.activity.window.decorView.background as ColorDrawable).color

    /** Midday picked on this TV: a theme without a glow, so the window is its plain color. */
    private fun pickMidday() {
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        context.getSharedPreferences("appearance", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        Appearance.attach(context)
        Appearance.pick(context, PleyTheme.Midday)
    }

    @After
    fun midnightAgain() {
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        context.getSharedPreferences("appearance", android.content.Context.MODE_PRIVATE).edit().clear().commit()
        Appearance.attach(context)
    }

    @Test
    fun outsideAProfileIsMidnightAndInsideItsPick() {
        pickMidday()
        // "Who's watching?": Midnight in its own accent, whatever the profile picked.
        app(StartFacts("http://s", true, profiles = 2))
        compose.onNodeWithText("Who's watching?").assertExists()
        compose.runOnIdle { assertEquals(PleyPalette.Default.bg.toArgb(), windowColor()) }
        // A profile chosen: inside it, its pick.
        compose.onNodeWithTag("pley.profiles.profile.1").performClick()
        compose.waitUntil(STARTS_WITHIN_MS) { windowColor() == PleyPalette.of(PleyTheme.Midday, null).bg.toArgb() }
    }

    @Test
    fun aStartInsideAProfileIsInItsPick() {
        pickMidday()
        app()
        compose.runOnIdle { assertEquals(PleyPalette.of(PleyTheme.Midday, null).bg.toArgb(), windowColor()) }
    }

    @Test
    fun whoIsWatchingStartsFocused() {
        app(StartFacts("http://s", true, profiles = 2))
        compose.onNodeWithText("Who's watching?").assertExists()
        // The profile in use, so one OK continues.
        compose.onNodeWithTag("pley.profiles.profile.1").assertIsFocused()
    }

    @Test
    fun whoIsWatchingKeepsTheProfileInUseFocusedAsTheWindowTakesFocus() {
        // The third of the household, whose saved list shows before the window has focus.
        onboarding.profiles = FakeOnboardingSource.household(currentId = 3)
        onboarding.signIn("http://s", Me(3, "robin", "Robin"))
        window.isWindowFocused = false
        compose.setContent { CompositionLocalProvider(LocalWindowInfo provides window) { Shell(StartFacts("http://s", true, profiles = 2)) } }
        waitFor("Who's watching?")
        compose.onNodeWithTag("pley.profiles.profile.3").assertIsFocused()
        window.isWindowFocused = true
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithTag("pley.profiles.profile.3").assertIsFocused()
    }

    @Test
    fun alwaysStartAsOpensOnThePadOfAProfileWithAPin() {
        ProfileGate.passed = false
        onboarding.signIn("http://s", Me(1, "anna", "Anna", hasPin = true))
        assertFalse(ProfileGate.showing)
        app(StartFacts("http://s", true, profiles = 2, alwaysStartAs = 1, hasPin = true))
        waitFor("Enter Anna's PIN")
        // No cast plays over the pad, nor over the profiles.
        assertTrue(ProfileGate.showing)
        back()
        compose.onNodeWithText("Who's watching?").assertExists()
        assertTrue(ProfileGate.showing)
    }

    @Test
    fun aCastThatCouldNotSwitchTheProfileSaysSo() {
        app()
        source.castRefused.tryEmit(Unit)
        waitFor("Couldn't switch to the remote's profile")
    }

    @Test
    fun homeStartsFocused() {
        app()
        compose.onNodeWithText("Play").assertIsFocused()
    }

    @Test
    fun homeStartsOnItsRowsWithTheBannerOffAsItIsByDefault() {
        testGraph.settingsFlow.value = Settings()
        app()
        compose.onNodeWithText("Play").assertDoesNotExist()
        compose.onNode(isFocused()).assert(hasContentDescription("Half Loop", substring = true))
    }

    @Test
    fun itsTagsAreResourceIdsForTheBenchmarks() {
        app()
        compose.onNodeWithTag(TestTags.TV_ROOT).assert(SemanticsMatcher.expectValue(SemanticsPropertiesAndroid.TestTagsAsResourceId, true))
    }

    @Test
    fun leftFromContentEntersTheRailAtTheCurrentPage() {
        app()
        compose.onNodeWithText("Play").assertIsFocused()
        compose.press(Key.DirectionLeft)
        railEntry("home").assertIsFocused()
        // Right goes back to where focus was.
        compose.press(Key.DirectionRight)
        compose.onNodeWithText("Play").assertIsFocused()
    }

    @Test
    fun rightFromTheRailGoesBackToTheRowsTile() {
        app()
        compose.press(Key.DirectionDown)
        val tile = focusedDescription()
        assertTrue(tile, tile.startsWith("Half Loop"))
        compose.press(Key.DirectionLeft)
        railEntry("home").assertIsFocused()
        compose.press(Key.DirectionRight)
        assertEquals(tile, focusedDescription())
    }

    @Test
    fun theRailOpensItsPagesAndFocusFollows() {
        app()
        compose.press(Key.DirectionLeft)
        compose.press(Key.DirectionDown)
        railEntry("library:1").assertIsFocused()
        compose.press(Key.DirectionDown, 3)
        railEntry("playlists").assertIsFocused()
        compose.press(Key.DirectionCenter)
        // The playlists page, worked out off the main thread: none yet, so New playlist has focus.
        waitFor("No playlists yet")
        compose.onNodeWithText("New playlist").assertIsFocused()
    }

    @Test
    fun backGoesFromThePageToTheRailThenLeaves() {
        app()
        // A page opened from Home: Back returns to Home, on the tile it was opened from.
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        back()
        compose.focused().assertContentDescriptionEquals(HALF_LOOP)
        assertEquals(0, exits)
        // On the rail's page: Back goes to the rail's current entry.
        back()
        railEntry("home").assertIsFocused()
        assertEquals(0, exits)
        // On the rail: Back leaves the app.
        back()
        assertEquals(1, exits)
    }

    /** Left to the rail from the page, up to the profile, and OK: "Who's watching?". */
    private fun switchProfile() {
        compose.press(Key.DirectionLeft)
        repeat(MOST_ROWS_UP) { if (!onSwitchProfile()) compose.press(Key.DirectionUp) }
        assertTrue(onSwitchProfile())
        compose.press(Key.DirectionCenter)
        waitFor("Who's watching?")
        compose.onNode(hasTestTag(TestTags.TV_RAIL)).assertDoesNotExist()
        compose.onNodeWithTag("pley.profiles.profile.1").assertIsFocused()
    }

    private fun onSwitchProfile() = compose.onAllNodes(hasText("Switch profile") and isFocused()).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun backFromSwitchProfileGoesBackToThePageAsItWas() {
        app()
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        switchProfile()
        back()
        assertEquals(0, exits)
        compose.onNodeWithText("Who's watching?").assertDoesNotExist()
        compose.focused().assertContentDescriptionEquals(DUNE)
        // And Back goes on from there as before: to the rail, then out.
        back()
        railEntry("home").assertIsFocused()
        assertEquals(0, exits)
        back()
        assertEquals(1, exits)
    }

    @Test
    fun backFromSwitchProfileGoesBackToAPageOpenedFromAnother() {
        app()
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        switchProfile()
        back()
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        back()
        compose.focused().assertContentDescriptionEquals(HALF_LOOP)
        assertEquals(0, exits)
    }

    @Test
    fun aProfileChosenStartsOnAHomeOfItsOwn() {
        app()
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        switchProfile()
        compose.press(Key.DirectionCenter)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasText("Play") and isFocused()).fetchSemanticsNodes().isNotEmpty() }
        // Nothing of before is left to go back to.
        back()
        railEntry("home").assertIsFocused()
        back()
        assertEquals(1, exits)
    }

    @Test
    fun backWaitsForASwitchUnderWay() {
        val answered = CompletableDeferred<Unit>()
        onboarding.signIn("http://s", Me(1, "anna", "Anna"))
        onboarding.profiles = FakeOnboardingSource.household().map { if (it.id == 2L) it.copy(needs = Needs.NONE) else it }
        onboarding.onSwitch = { _, _ -> answered.await() }
        app()
        switchProfile()
        compose.press(Key.DirectionRight)
        compose.press(Key.DirectionCenter)
        // Half switched: neither the page under it, as nobody in particular, nor out of the app.
        back()
        compose.onNodeWithText("Who's watching?").assertExists()
        assertEquals(0, exits)
        answered.complete(Unit)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasText("Play") and isFocused()).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(listOf(2L to null), onboarding.switches)
    }

    @Test
    fun backOnThePadWaitsForASwitchUnderWay() {
        val answered = CompletableDeferred<Unit>()
        onboarding.signIn("http://s", Me(1, "anna", "Anna"))
        onboarding.onSwitch = { _, _ -> answered.await() }
        app()
        switchProfile()
        compose.press(Key.DirectionRight)
        compose.press(Key.DirectionCenter)
        waitFor("Enter Sam's PIN")
        for (digit in listOf(Key.One, Key.Two, Key.Three, Key.Four)) compose.press(digit)
        compose.press(Key.DirectionCenter)
        compose.waitUntil(STARTS_WITHIN_MS) { onboarding.switches.isNotEmpty() }
        back()
        back()
        compose.onNodeWithText("Enter Sam's PIN").assertExists()
        assertEquals(0, exits)
        answered.complete(Unit)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasText("Play") and isFocused()).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(listOf(2L to "1234"), onboarding.switches)
    }

    @Test
    fun backWaitsForAProfileApprovedOnAPhone() {
        val known = CompletableDeferred<Unit>()
        onboarding.signIn("http://s", Me(1, "anna", "Anna"))
        onboarding.onRefresh = { known.await() }
        app()
        switchProfile()
        compose.press(Key.DirectionRight, times = 2)
        compose.press(Key.DirectionCenter)
        waitFor("Use another profile")
        // Approved, and who it is isn't known yet: the pages under it are Anna's.
        onboarding.polls.trySend(DevicePoll.SignedIn("http://s"))
        compose.waitUntil(STARTS_WITHIN_MS) { onboarding.refreshes == 1 }
        back()
        back()
        compose.press(Key.DirectionCenter)
        compose.onNodeWithText("Use another profile").assertExists()
        assertEquals(0, exits)
        onboarding.signIn("http://s", Me(3, "robin", "Robin"))
        known.complete(Unit)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasText("Play") and isFocused()).fetchSemanticsNodes().isNotEmpty() }
    }

    /** The app as [facts] start it, which [comeBack] restores. */
    private fun restorable(facts: () -> StartFacts, opened: Flow<Long?> = emptyFlow()): StateRestorationTester {
        ProfileGate.passed = false
        val restoration = StateRestorationTester(compose)
        restoration.setContent { Shell(facts(), opened = opened) }
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(isFocused()).fetchSemanticsNodes().isNotEmpty() }
        return restoration
    }

    /** The window made anew from what it saved: after the system [ended] the app, or in the same run of it. */
    private fun StateRestorationTester.comeBack(ended: Boolean = true) {
        if (ended) AppRun.id += "+"
        emulateSavedInstanceStateRestore()
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(isFocused()).fetchSemanticsNodes().isNotEmpty() }
    }

    private val withPin = StartFacts("http://s", true, profiles = 2, hasPin = true)

    @Test
    fun aPageRestoredAfterTheAppEndedWaitsForThePin() {
        var facts = home
        onboarding.signIn("http://s", Me(1, "anna", "Anna", hasPin = true))
        val restoration = restorable({ facts })
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        facts = withPin
        restoration.comeBack()
        waitFor("Who's watching?")
        compose.onNodeWithTag(TV_ITEM_PAGE).assertDoesNotExist()
        compose.onNode(hasTestTag(TestTags.TV_RAIL)).assertDoesNotExist()
        compose.onNodeWithTag("pley.profiles.profile.1").assertIsFocused()
        // Nothing is under it, and going on as Anna asks the PIN.
        back()
        assertEquals(1, exits)
        compose.press(Key.DirectionCenter)
        waitFor("Enter Anna's PIN")
        for (digit in listOf(Key.One, Key.Two, Key.Three, Key.Four)) compose.press(digit)
        compose.press(Key.DirectionCenter)
        // Home from its top, not where the one restored was.
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasText("Play") and isFocused()).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(listOf(1L to "1234"), onboarding.pinChecks)
    }

    @Test
    fun aPageRestoredGoesToThePadOfTheProfileToStartAs() {
        var facts = home
        onboarding.signIn("http://s", Me(1, "anna", "Anna", hasPin = true))
        val restoration = restorable({ facts })
        facts = withPin.copy(alwaysStartAs = 1)
        restoration.comeBack()
        waitFor("Enter Anna's PIN")
    }

    @Test
    fun whoIsWatchingRestoredAfterTheAppEndedNeverGoesPastThePin() {
        var facts = home
        val restoration = restorable({ facts })
        switchProfile()
        facts = withPin
        restoration.comeBack()
        waitFor("Who's watching?")
        back()
        compose.onNodeWithText("Who's watching?").assertExists()
        assertEquals(1, exits)
    }

    @Test
    fun withoutAPinThePageRestoredStays() {
        // In a household of several, and alone.
        for (facts in listOf(withPin.copy(hasPin = false), withPin.copy(profiles = 1))) assertEquals(PleyKey.Home, startKey(facts))
        val restoration = restorable({ withPin.copy(hasPin = false) })
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        restoration.comeBack()
        compose.onNodeWithText("Who's watching?").assertDoesNotExist()
        compose.focused().assertContentDescriptionEquals(DUNE)
    }

    @Test
    fun aWindowMadeAnewInTheSameRunNeverAsks() {
        // A PIN set since the app started, then another language: the page comes back as it was.
        var facts = home
        val restoration = restorable({ facts })
        compose.press(Key.DirectionDown, times = 2)
        facts = withPin
        repeat(2) {
            restoration.comeBack(ended = false)
            compose.onNodeWithText("Who's watching?").assertDoesNotExist()
            compose.focused().assertContentDescriptionEquals(DUNE)
        }
    }

    @Test
    fun aWatchNextProgramPlaysOnceThePinIsAnswered() {
        var facts = home
        val opened = MutableStateFlow<Long?>(null)
        onboarding.signIn("http://s", Me(1, "anna", "Anna", hasPin = true))
        val restoration = restorable({ facts }, opened)
        facts = withPin
        restoration.comeBack()
        opened.value = 7
        waitFor("Who's watching?")
        assertEquals(emptyList<Long>(), played.toList())
        compose.press(Key.DirectionCenter)
        waitFor("Enter Anna's PIN")
        for (digit in listOf(Key.One, Key.Two, Key.Three, Key.Four)) compose.press(digit)
        compose.press(Key.DirectionCenter)
        compose.waitUntil(STARTS_WITHIN_MS) { played.isNotEmpty() }
        assertEquals(listOf(7L), played.toList())
    }

    @Test
    fun aSecondOkOnSwitchProfileOpensItOnce() {
        val stack = mutableListOf<NavKey>(PleyKey.Home)
        val navigator = TvNavigator(stack, RailState()) {}
        navigator.open(PleyKey.Profiles())
        navigator.open(PleyKey.Profiles())
        assertEquals(listOf<NavKey>(PleyKey.Home, PleyKey.Profiles()), stack)
    }

    @Test
    fun whoIsWatchingAsTheAppStartsHasNothingToGoBackTo() {
        app(StartFacts("http://s", true, profiles = 2))
        back()
        assertEquals(1, exits)
    }

    @Test
    fun signedOutWhileSwitchingProfileThereIsNoPageToGoBackTo() {
        app()
        switchProfile()
        source.signedOut.tryEmit("http://s")
        compose.waitForIdle()
        compose.onNodeWithText("Who's watching?").assertExists()
        back()
        assertEquals(1, exits)
    }

    @Test
    fun aPageLoadingLeavesTheRailClosed() {
        app()
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        // The item's details are still on their way: nothing on its page to focus yet, and focus
        // isn't handed to the rail meanwhile (which would open it, and make Back leave the app).
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        compose.onNode(isFocused() and hasAnyAncestor(hasTestTag(TestTags.TV_RAIL))).assertDoesNotExist()
        back()
        compose.focused().assertContentDescriptionEquals(HALF_LOOP)
        assertEquals(0, exits)
        // Left with nothing focused goes to the rail's current entry, as from the page.
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        compose.press(Key.DirectionLeft)
        railEntry("home").assertIsFocused()
    }

    @Test
    fun leftWhileHomeLoadsStaysOnTheRailOnceItHasLoaded() {
        val ready = homeData.value
        homeData.value = Loadable.Loading
        start()
        waitFor("Loading your home screen", ofContentDescription = true)
        // The skeleton has nothing to focus: Left goes to the rail.
        compose.press(Key.DirectionLeft)
        railEntry("home").assertIsFocused()
        // Home comes in with the featured title's Play, its initial focus, which leaves focus where it was sent.
        homeData.value = ready
        waitFor("Play")
        railEntry("home").assertIsFocused()
        // Right goes to the page, starting on Play.
        compose.press(Key.DirectionRight)
        compose.onNodeWithText("Play").assertIsFocused()
    }

    @Test
    fun theSignInScreensHaveNoRail() {
        app(StartFacts(null, false))
        compose.onNode(hasTestTag(TestTags.TV_RAIL)).assertDoesNotExist()
        compose.press(Key.DirectionLeft)
        compose.onNodeWithText("Enter an address").assertIsFocused()
        back()
        assertEquals(1, exits)
    }

    @Test
    fun rightFromTheRailComesBackToTheTile() {
        app()
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        compose.press(Key.DirectionLeft)
        railEntry("home").assertIsFocused()
        compose.press(Key.DirectionRight)
        compose.focused().assertContentDescriptionEquals(DUNE)
    }

    @Test
    fun backComesBackToATilePastTheRowsFirst() {
        app()
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionRight)
        val second = compose.onNode(isFocused()).fetchSemanticsNode().config.getOrElse(SemanticsProperties.ContentDescription) { emptyList() }.joinToString()
        compose.press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        back()
        // Home as it was under the page: the same tile, not the row's first.
        compose.focused().assertContentDescriptionEquals(second)
        assertTrue(second, second.isNotEmpty() && second != HALF_LOOP)
    }

    @Test
    fun aRowsFocusComesBackAfterBack() {
        app()
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        compose.press(Key.DirectionCenter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
        back()
        compose.focused().assertContentDescriptionEquals(DUNE)
    }

    /**
     * The player, a window of its own, takes the window's focus and gives
     * it back as it ends, stopping this one between; the page keeps its
     * element focused meanwhile. [meanwhile] happens while it plays.
     */
    private fun throughThePlayer(meanwhile: () -> Unit = {}) {
        window.isWindowFocused = false
        compose.waitForIdle()
        compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        meanwhile()
        compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        window.isWindowFocused = true
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(500)
    }

    private fun recorded(id: Long, title: String, episode: Int? = null, positionMs: Long = 0) = LiveRecording(
        id = id, state = LiveRecording.DONE, itemId = 9100 + id, title = title, season = episode?.let { 1 }, episode = episode, film = episode == null,
        group = title.lowercase(), start = id, positionMs = positionMs, durationMs = 1_800_000,
    )

    private fun recordings(recordings: List<LiveRecording>) {
        testGraph.live.recordings.value = Loadable.Ready(recordings, fresh = true)
    }

    /** Live TV on [recorded] alone, from the rail of the app that [starts]. */
    private fun onRecordings(recorded: List<LiveRecording>, starts: () -> Unit = { app() }) {
        recordings(recorded)
        testGraph.live.summary.value = Loadable.Ready(LiveSummary(available = false, allowed = true, hasRecordings = true), fresh = true)
        liveTv.value = true
        starts()
        railEntry("live-tv").performClick()
        inTheRecordings()
    }

    /** Waits for the recordings' rows to have focus. */
    private fun inTheRecordings() = compose.waitUntil(STARTS_WITHIN_MS) {
        compose.onAllNodes(isFocused() and hasAnyAncestor(hasTestTag(TV_LIVE_RECORDINGS))).fetchSemanticsNodes().isNotEmpty()
    }

    /** Waits for focus on the tile of [title], [saying] that too: the rows are worked out off the main thread. */
    private fun waitForFocusOn(title: String, saying: String = "") = compose.waitUntil(STARTS_WITHIN_MS) {
        focusedDescription().let { it.startsWith(title) && saying in it }
    }

    private val twoShows = listOf(recorded(1, "Morning Show", 1), recorded(2, "Quiz Night", 1), recorded(3, "Quiz Night", 2))

    /** The page of the second of [twoShows], from its tile. */
    private fun openQuizNight() {
        compose.press(Key.DirectionDown)
        assertTrue(focusedDescription(), focusedDescription().startsWith("Quiz Night, 2 episodes"))
        compose.press(Key.DirectionCenter)
        waitForFocusOn("S1 E2")
    }

    @Test
    fun aRecordedShowWithNothingLeftClosesItsPageBackToTheRecordings() {
        onRecordings(twoShows)
        openQuizNight()
        recordings(twoShows.take(2))
        waitForFocusOn("S1 E1")
        recordings(twoShows.take(1))
        inTheRecordings()
        compose.onNodeWithTag(TV_LIVE_RECORDED_SHOW).assertDoesNotExist()
        assertTrue(focusedDescription(), focusedDescription().startsWith("Morning Show"))
        assertEquals(0, exits)
    }

    @Test
    fun aRecordedShowWithNothingLeftLeavesFocusInTheRail() {
        onRecordings(twoShows)
        openQuizNight()
        compose.press(Key.DirectionLeft)
        railEntry("live-tv").assertIsFocused()
        recordings(twoShows.take(1))
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodesWithTag(TV_LIVE_RECORDED_SHOW).fetchSemanticsNodes().isEmpty() }
        compose.mainClock.advanceTimeBy(500)
        railEntry("live-tv").assertIsFocused()
        compose.press(Key.DirectionRight)
        inTheRecordings()
        assertEquals(0, exits)
    }

    @Test
    fun aRecordedShowsPageRestoredAfterItsShowWentCloses() {
        lateinit var restoration: StateRestorationTester
        onRecordings(twoShows) { restoration = restorable({ home }) }
        openQuizNight()
        recordings(twoShows.take(1))
        restoration.comeBack()
        inTheRecordings()
        compose.onNodeWithTag(TV_LIVE_RECORDED_SHOW).assertDoesNotExist()
    }

    @Test
    fun backFromARecordingIsOnTheOnePlayed() {
        val recordings = listOf(recorded(1, "Quiz Night", 1), recorded(2, "Quiz Night", 2), recorded(3, "Quiz Night", 3), recorded(4, "Paper Kites"), recorded(5, "Copper Line"), recorded(6, "Quiet Harbour"))
        onRecordings(recordings)
        // The last of the Films row, the third.
        compose.press(Key.DirectionDown, times = 2)
        compose.press(Key.DirectionRight, times = 2)
        assertTrue(focusedDescription(), focusedDescription().startsWith("Paper Kites"))
        compose.press(Key.DirectionCenter)
        assertEquals(listOf(9104L), testGraph.sources.played.map { it.itemId })
        throughThePlayer()
        assertTrue(focusedDescription(), focusedDescription().startsWith("Paper Kites"))
        // Stopped where it was left, its tile is another: focus is still on it.
        throughThePlayer { testGraph.live.recordings.value = Loadable.Ready(recordings.map { if (it.id == 4L) recorded(4, "Paper Kites", positionMs = 600_000) else it }, fresh = true) }
        waitForFocusOn("Paper Kites", saying = "left")
    }

    @Test
    fun backFromAnEpisodeOnARecordedShowsPageIsOnTheOnePlayed() {
        val recordings = listOf(recorded(1, "Quiz Night", 1), recorded(2, "Quiz Night", 2), recorded(3, "Quiz Night", 3))
        onRecordings(recordings)
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionCenter)
        waitForFocusOn("S1 E3")
        compose.press(Key.DirectionRight)
        assertTrue(focusedDescription(), focusedDescription().startsWith("S1 E2"))
        compose.press(Key.DirectionCenter)
        assertEquals(listOf(9102L), testGraph.sources.played.map { it.itemId })
        throughThePlayer { testGraph.live.recordings.value = Loadable.Ready(recordings.map { if (it.id == 2L) recorded(2, "Quiz Night", 2, positionMs = 600_000) else it }, fresh = true) }
        waitForFocusOn("S1 E2", saying = "left")
        // Back: the show's own tile.
        back()
        assertTrue(focusedDescription(), focusedDescription().startsWith("Quiz Night, 3 episodes"))
    }

    @Test
    fun aRecordedShowsPageRestoredGoesBackToTheRecordingsWithChannelsToo() {
        recordings(twoShows)
        liveTv.value = true
        val restoration = restorable({ home })
        railEntry("live-tv").performClick()
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodesWithTag(TV_LIVE_VIEW + "Recordings").fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").requestFocus()
        compose.press(Key.DirectionCenter)
        compose.waitUntil(STARTS_WITHIN_MS) { compose.onAllNodes(hasContentDescription("Quiz Night, 2 episodes", substring = true)).fetchSemanticsNodes().isNotEmpty() }
        compose.press(Key.DirectionDown)
        inTheRecordings()
        openQuizNight()
        restoration.comeBack()
        waitForFocusOn("S1 E2")
        back()
        inTheRecordings()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsSelected()
    }

    @Test
    fun aRecordingsItemPageIsTheRecordingsAndBackIsThePageBefore() {
        recordings(twoShows)
        testGraph.sources.detail(104).value =
            Loadable.Ready(ItemDetail(id = 104, libraryId = 9, kind = ItemKind.Movie, title = "Paper Kites", liveRecording = true), fresh = true)
        app()
        compose.press(Key.DirectionDown, times = 2)
        compose.focused().assertContentDescriptionEquals(DUNE)
        compose.press(Key.DirectionCenter)
        inTheRecordings()
        compose.onNodeWithTag(TV_ITEM_PAGE).assertDoesNotExist()
        compose.onNodeWithTag(TV_LIVE_VIEW + "Recordings").assertIsSelected()
        back()
        compose.focused().assertContentDescriptionEquals(DUNE)
        assertEquals(0, exits)
    }

    @Test
    fun theWindowComingBackIsOnTheTileOfAnyRow() {
        app()
        compose.press(Key.DirectionDown)
        compose.press(Key.DirectionRight)
        val second = focusedDescription()
        assertTrue(second, second.isNotEmpty() && second != HALF_LOOP)
        throughThePlayer()
        assertEquals(second, focusedDescription())
    }

    @Test
    fun theRailLeadsToDiscoverAfterHomeWithItsNumber() {
        requests.value = RequestsEntry(discover = true, requests = true, badge = 2)
        app()
        compose.press(Key.DirectionLeft)
        compose.press(Key.DirectionDown)
        railEntry("discover").assertIsFocused()
        railEntry("discover").assert(hasText("Discover")).assert(hasContentDescription("2 of your requests have news"))
    }

    @Test
    fun aManagersRailLeadsToTheRequestsWithWhatWaitsForThem() {
        requests.value = RequestsEntry(requests = true, manage = true, badge = 3, failed = 1)
        app()
        compose.press(Key.DirectionLeft)
        compose.press(Key.DirectionDown)
        railEntry("requests").assertIsFocused()
        railEntry("requests").assert(hasText("Requests")).assert(hasContentDescription("3 requests need you, 1 couldn't be sent"))
    }

    @Test
    fun newsOfARequestPopsUpOverThePageAndBackGivesFocusBack() {
        app()
        compose.onNodeWithText("Play").assertIsFocused()
        notices.value = listOf(arrivalIsReady)
        waitFor("“Arrival” is ready to watch.")
        compose.onNodeWithText("Open").assertIsFocused()
        back()
        compose.onNodeWithTag(TV_REQUEST_NOTICE).assertDoesNotExist()
        compose.onNodeWithText("Play").assertIsFocused()
        assertEquals(0, exits)
    }

    @Test
    fun theWindowComingBackWhileNewsShowsKeepsThePagesPlaceForWhenItCloses() {
        app()
        compose.press(Key.DirectionDown)
        val tile = compose.onNode(isFocused()).fetchSemanticsNode().config.getOrElseNullable(SemanticsProperties.ContentDescription) { null }?.firstOrNull()
        assertNotNull(tile)
        notices.value = listOf(arrivalIsReady)
        compose.mainClock.advanceTimeBy(2_000)
        waitFor("“Arrival” is ready to watch.")
        compose.onNodeWithText("Open").assertIsFocused()
        // The assistant takes the window over the app, and gives it back.
        window.isWindowFocused = false
        compose.waitForIdle()
        window.isWindowFocused = true
        compose.waitForIdle()
        compose.onNodeWithText("Open").assertIsFocused()
        back()
        compose.onNodeWithTag(TV_REQUEST_NOTICE).assertDoesNotExist()
        compose.onNode(isFocused()).assert(hasContentDescription(tile!!))
    }

    @Test
    fun aNoticesOpenOpensTheTitlesPage() {
        app()
        notices.value = listOf(arrivalIsReady)
        waitFor("“Arrival” is ready to watch.")
        compose.mainClock.advanceTimeBy(OK_GUARD_MS + 100)
        compose.press(Key.Enter)
        compose.onNodeWithTag(TV_ITEM_PAGE).assertExists()
    }

    private val arrivalIsReady = TvNotice(
        RequestNotice.Ready(1, requestId = 1, title = "Arrival", kind = TitleKind.Movie, itemId = 7, seasons = null, complete = true),
    )

    private companion object {
        const val STARTS_WITHIN_MS = 5_000L

        /** From Home's entry in the rail up to the profile, over Search. */
        const val MOST_ROWS_UP = 3

        /** What the fixtures' tiles say to screen readers. */
        const val HALF_LOOP = "Half Loop, Severance, Season 1 Episode 2, 34 minutes left"
        const val DUNE = "Dune: Part Two, 2024"
    }
}
