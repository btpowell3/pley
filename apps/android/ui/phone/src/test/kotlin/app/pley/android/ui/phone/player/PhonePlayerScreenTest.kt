package app.pley.android.ui.phone.player

import android.view.View
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.pley.android.model.Marker
import app.pley.android.model.MarkerKind
import app.pley.android.model.MarkerSource
import app.pley.android.player.ChapterMark
import app.pley.android.player.FoundSubtitle
import app.pley.android.player.PlayerPhase
import app.pley.android.player.PlayerUiState
import app.pley.android.player.QualityChoice
import app.pley.android.player.SubtitleSearchUi
import app.pley.android.player.TrackChoice
import app.pley.android.player.UpNextUi
import app.pley.android.player.subtitles.CaptionLook
import app.pley.android.testing.player.session.FakePlaybackController
import app.pley.android.ui.phone.theme.PhoneTheme
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The phone player over a FakePlaybackController: timing, Skip, Up Next, menus, errors and recompositions. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w915dp-h412dp-land")
class PhonePlayerScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private class Host : PlayerHost {
        var backs = 0
        var level = 0.5f

        override fun back() {
            backs++
        }

        override val pipSupported = true

        override fun enterPip() = Unit

        override fun volume() = level

        override fun setVolume(level: Float) {
            this.level = level
        }

        override fun brightness() = level

        override fun setBrightness(level: Float) {
            this.level = level
        }
    }

    private val host = Host()

    private fun playing(change: (PlayerUiState) -> PlayerUiState = { it }) = change(
        PlayerUiState(
            phase = PlayerPhase.Playing,
            itemId = 20_001,
            title = "Fixture Show",
            subtitle = "S1 E1 — Pilot",
            positionMs = 30_000,
            durationMs = 600_000,
            bufferedMs = 60_000,
            method = "Direct play",
            audio = listOf(TrackChoice(1, "English (AAC Stereo)", true), TrackChoice(2, "French (EAC3 5.1)", false)),
            subtitles = listOf(
                TrackChoice(null, "Off", false),
                TrackChoice(3, "English (SRT)", true),
                TrackChoice(4, "French (PGS)", false, burnIn = true),
            ),
            subtitleStyled = true,
            quality = "Original",
            qualities = listOf(
                QualityChoice("original", "Original", "4K · 62 Mbps", true),
                QualityChoice("4m", "4 Mbps 720p", null, false),
            ),
            chapters = listOf(ChapterMark("Intro", 0, 60_000, null), ChapterMark("Part 1", 60_000, 600_000, null)),
        ),
    )

    private fun show(controller: FakePlaybackController) {
        compose.setContent {
            PhoneTheme {
                PhonePlayerScreen(controller, host, PictureState(), CaptionLook(), SubtitleChoice(), {}, inPip = false)
            }
        }
        compose.waitForIdle()
    }

    @After
    fun forget() {
        PlayerProbe.composed = null
    }

    @Test
    fun controlsHideAfterThreeSecondsWhilePlayingAndStayWhilePaused() {
        val fake = FakePlaybackController(playing())
        compose.mainClock.autoAdvance = false
        show(fake)
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(2_000)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(1_500)
        assertTrue(compose.onAllNodesWithTextCount("Fixture Show") == 0)

        // A tap in the middle brings them back; paused, they stay.
        fake.update { it.copy(phase = PlayerPhase.Paused) }
        compose.mainClock.autoAdvance = true
        compose.onNodeWithTag(TAG_PLAYER).performTouchInput { click(center) }
        compose.waitForIdle()
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(10_000)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTextCount(text: String): Int =
        onAllNodes(androidx.compose.ui.test.hasText(text)).fetchSemanticsNodes().size

    @Test
    fun aPauseFromAnywhereShowsTheControlsButTheRemotesSaysSoInAToast() {
        val fake = FakePlaybackController(playing())
        compose.mainClock.autoAdvance = false
        show(fake)
        compose.mainClock.advanceTimeBy(4_000)
        assertTrue(compose.onAllNodesWithTextCount("Fixture Show") == 0)

        // The remote, on another device, pauses: its toast, not the controls.
        fake.update { it.copy(phase = PlayerPhase.Paused, pausedByRemote = true, remoteNotice = "Paused") }
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Paused").assertIsDisplayed()
        assertTrue(compose.onAllNodesWithTextCount("Fixture Show") == 0)
        assertEquals(1, fake.calls("dismissRemoteNotice").size)

        // Played again, then paused here (a headset): the controls show, and stay.
        fake.update { it.copy(phase = PlayerPhase.Playing, pausedByRemote = false) }
        compose.mainClock.advanceTimeBy(500)
        fake.update { it.copy(phase = PlayerPhase.Paused) }
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(10_000)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
    }

    @Test
    fun theRemotesPauseKeepsNoControlsUntilATouchMakesThePauseThePersons() {
        val fake = FakePlaybackController(playing())
        compose.mainClock.autoAdvance = false
        show(fake)
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()

        // Showing as the remote pauses: they go after their time, as while playing.
        fake.update { it.copy(phase = PlayerPhase.Paused, pausedByRemote = true) }
        compose.mainClock.advanceTimeBy(4_000)
        assertTrue(compose.onAllNodesWithTextCount("Fixture Show") == 0)

        // A tap brings them back; the pause is the person's now, and they stay.
        compose.mainClock.autoAdvance = true
        compose.onNodeWithTag(TAG_PLAYER).performTouchInput { click(center) }
        compose.waitForIdle()
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(10_000)
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
    }

    @Test
    fun theNextItemShowsTheControlsWithItsTitleAsItBegins() {
        val fake = FakePlaybackController(playing())
        compose.mainClock.autoAdvance = false
        show(fake)
        compose.mainClock.advanceTimeBy(4_000)
        assertTrue(compose.onAllNodesWithTextCount("Fixture Show") == 0)

        // The next episode plays: its title shows at the top, then goes with the controls.
        fake.update { it.copy(itemId = 20_002, title = "Second Show", subtitle = "S1 E2 — Second") }
        compose.mainClock.advanceTimeBy(500)
        compose.onNodeWithText("Second Show").assertIsDisplayed()
        compose.mainClock.advanceTimeBy(3_500)
        assertTrue(compose.onAllNodesWithTextCount("Second Show") == 0)
    }

    @Test
    fun skipShowsWhileAMarkerRunsAndSkips() {
        val fake = FakePlaybackController(
            playing {
                it.copy(
                    skipLabel = "Skip Intro",
                    markers = listOf(Marker(1, MarkerKind.Intro, 2_000, 80_000, MarkerSource.Fingerprint)),
                )
            },
        )
        show(fake)
        compose.onNodeWithText("Skip Intro").assertIsDisplayed().performClick()
        assertEquals(1, fake.calls("skip").size)

        fake.update { it.copy(skipLabel = null) }
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTextCount("Skip Intro"))
    }

    @Test
    fun skipShowsByItselfForItsFirstSecondsThenOnlyWithTheControls() {
        val fake = FakePlaybackController(
            playing {
                it.copy(
                    skipLabel = "Skip Intro",
                    skipAlone = true,
                    markers = listOf(Marker(1, MarkerKind.Intro, 2_000, 80_000, MarkerSource.Fingerprint)),
                )
            },
        )
        compose.mainClock.autoAdvance = false
        show(fake)
        // The controls go after 3 s; Skip stays, by itself.
        compose.mainClock.advanceTimeBy(4_000)
        assertEquals(0, compose.onAllNodesWithTextCount("Fixture Show"))
        compose.onNodeWithText("Skip Intro").assertIsDisplayed()

        // Its 8 s over, it goes...
        fake.update { it.copy(skipAlone = false) }
        compose.mainClock.advanceTimeBy(1_000)
        assertEquals(0, compose.onAllNodesWithTextCount("Skip Intro"))
        assertTrue("nothing skipped by itself", fake.calls("skip").isEmpty())

        // ...and comes back with the controls, where a tap skips.
        compose.mainClock.autoAdvance = true
        compose.onNodeWithTag(TAG_PLAYER).performTouchInput { click(center) }
        compose.waitForIdle()
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fixture Show").assertIsDisplayed()
        compose.onNodeWithText("Skip Intro").assertIsDisplayed().performClick()
        assertEquals(1, fake.calls("skip").size)

        // The controls gone again, so is Skip.
        compose.mainClock.advanceTimeBy(4_000)
        assertEquals(0, compose.onAllNodesWithTextCount("Fixture Show"))
        assertEquals(0, compose.onAllNodesWithTextCount("Skip Intro"))
    }

    @Test
    fun upNextCountsDownAndCancelsOrPlaysNow() {
        val fake = FakePlaybackController(
            playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 7), upNext = "Second", upNextSecondsLeft = 7) },
        )
        show(fake)
        compose.onNodeWithText("Up next · S1 E2").assertIsDisplayed()
        compose.onNodeWithText("Play now (7)").assertIsDisplayed()

        fake.update { it.copy(upNextCard = it.upNextCard?.copy(secondsLeft = 6), upNextSecondsLeft = 6) }
        compose.onNodeWithText("Play now (6)").assertIsDisplayed()

        compose.onNodeWithText("Cancel").performClick()
        assertEquals(1, fake.calls("cancelUpNext").size)
        compose.onNodeWithText("Play now (6)").performClick()
        assertEquals(1, fake.calls("playNext").size)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun upNextsButtonsSitSideBySideWhileTheyFit() {
        show(FakePlaybackController(playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 7), upNextSecondsLeft = 7) }))
        assertWhole("Play now (7)")
        val play = compose.onNodeWithText("Play now (7)").fetchSemanticsNode().boundsInRoot
        val cancel = compose.onNodeWithText("Cancel").fetchSemanticsNode().boundsInRoot
        assertTrue("Cancel at $cancel, Play now at $play", cancel.left >= play.right && cancel.top < play.bottom)
    }

    @Test
    @Config(qualifiers = "fr-w915dp-h412dp-land")
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun upNextsCountdownIsNeverCutCancelGoesUnderItInstead() {
        show(FakePlaybackController(playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "À suivre · S1 E2", 10), upNextSecondsLeft = 10) }))
        assertWhole("Lire maintenant (10)")
        val play = compose.onNodeWithText("Lire maintenant (10)").fetchSemanticsNode().boundsInRoot
        val cancel = compose.onNodeWithText("Annuler").fetchSemanticsNode().boundsInRoot
        assertTrue("Annuler at $cancel, Lire maintenant at $play", cancel.top >= play.bottom)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun onACarsScreenUpNextsCountdownIsWholeToo() {
        val fake = FakePlaybackController(playing { it.copy(upNextCard = UpNextUi(20_002, "Second", "Up next · S1 E2", 7), upNextSecondsLeft = 7) })
        compose.setContent {
            PhoneTheme {
                CarSized(car = true) {
                    PhonePlayerScreen(fake, host, PictureState(), CaptionLook(), SubtitleChoice(), {}, inPip = false)
                }
            }
        }
        compose.waitForIdle()
        assertWhole("Play now (7)")
        // The countdown going down never puts them back side by side.
        fake.update { it.copy(upNextCard = it.upNextCard?.copy(secondsLeft = 1), upNextSecondsLeft = 1) }
        compose.waitForIdle()
        val play = compose.onNodeWithText("Play now (1)").fetchSemanticsNode().boundsInRoot
        val cancel = compose.onNodeWithText("Cancel").fetchSemanticsNode().boundsInRoot
        assertTrue("Cancel at $cancel, Play now at $play", cancel.top >= play.bottom)
    }

    /** [text] is drawn whole: as wide as it is, no ellipsis. */
    private fun assertWhole(text: String) {
        val node = compose.onNode(hasText(text), useUnmergedTree = true).fetchSemanticsNode()
        val layouts = mutableListOf<TextLayoutResult>()
        node.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts)
        val layout = layouts.single()
        val fits = layout.multiParagraph.intrinsics.maxIntrinsicWidth <= layout.layoutInput.constraints.maxWidth
        assertTrue("$text is cut", fits && (0 until layout.lineCount).none { layout.isLineEllipsized(it) })
    }

    @Test
    fun qualityListsTheOriginalWithItsHintAndTheLowerQualities() {
        val fake = FakePlaybackController(playing())
        show(fake)
        compose.onNodeWithText("Quality").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("4K · 62 Mbps").assertIsDisplayed()
        compose.onNodeWithText("4 Mbps 720p").performClick()
        assertEquals(listOf<Any?>("4m"), fake.calls("selectQuality").single().args)
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTextCount("4K · 62 Mbps"))
    }

    @Test
    fun qualityPutsAutomaticUnderOriginalAndSaysWhatItPlays() {
        val fake = FakePlaybackController(
            playing {
                it.copy(
                    quality = "Automatic · 8 Mbps 1080p",
                    note = "Lowered for your connection",
                    qualities = listOf(
                        QualityChoice("original", "Original", "4K · 62 Mbps", false),
                        QualityChoice("auto", "Automatic", "Now 8 Mbps 1080p", true),
                        QualityChoice("30m", "30 Mbps 4K", null, false),
                        QualityChoice("15m", "15 Mbps 4K", null, false),
                        QualityChoice("20m", "20 Mbps 1080p", null, false),
                    ),
                )
            },
        )
        show(fake)
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        // The settings' row says what Automatic plays.
        compose.onNodeWithText("Automatic · 8 Mbps 1080p").assertIsDisplayed().performClick()
        compose.waitForIdle()
        val tops = listOf("Original", "Automatic", "30 Mbps 4K", "15 Mbps 4K").map { compose.onNodeWithText(it).getBoundsInRoot().top }
        assertEquals(tops.sorted(), tops)
        compose.onNodeWithText("Now 8 Mbps 1080p").assertIsDisplayed()
        compose.onNodeWithText("15 Mbps 4K").performClick()
        assertEquals(listOf<Any?>("15m"), fake.calls("selectQuality").single().args)
    }

    @Test
    fun findSubtitlesListsWhatTheServerFoundAndAddsThePickedOne() {
        val fake = FakePlaybackController(playing { it.copy(canFindSubtitles = true) })
        show(fake)
        compose.onNodeWithText("Subtitles").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Find subtitles…").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(1, fake.calls("searchSubtitles").size)
        fake.update {
            it.copy(subtitleSearch = SubtitleSearchUi.Found(listOf(FoundSubtitle("opensubtitles:7", "Pilot.1080p.WEB", "English · Made for this file")), null))
        }
        compose.waitForIdle()
        compose.onNodeWithText("English · Made for this file").assertIsDisplayed()
        compose.onNodeWithText("Pilot.1080p.WEB").performClick()
        assertEquals(listOf<Any?>("opensubtitles:7"), fake.calls("addFoundSubtitle").single().args)
        // Not set up on the server: it says so.
        fake.update { it.copy(subtitleSearch = SubtitleSearchUi.Unavailable("Subtitle search isn't set up on this server")) }
        compose.waitForIdle()
        compose.onNodeWithText("Subtitle search isn't set up on this server").assertIsDisplayed()
    }

    @Test
    fun findSubtitlesIsOfferedOnlyWhereTheServerCanSearch() {
        val fake = FakePlaybackController(playing { it.copy(canFindSubtitles = false) })
        show(fake)
        compose.onNodeWithText("Subtitles").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("English (SRT)").assertIsDisplayed()
        assertEquals(0, compose.onAllNodesWithTextCount("Find subtitles…"))
        // The next title has no subtitles: the sheet would be empty, so it closes, and nothing opens it.
        fake.update { it.copy(itemId = 20_002, subtitles = emptyList(), subtitleStyled = false) }
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTextCount("Subtitles"))
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Subtitles") and hasText("None")).assertIsNotEnabled()
    }

    @Test
    fun speedAndAudioDelayAreInTheSettings() {
        val fake = FakePlaybackController(playing())
        show(fake)
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Speed") and hasText("1×")).performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("1.5×").performClick()
        assertEquals(listOf<Any?>(1.5f), fake.calls("setSpeed").single().args)
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Audio") and hasText("English (AAC Stereo)")).performClick()
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Play the sound later").performClick()
        assertEquals(listOf<Any?>(50L), fake.calls("setAudioDelay").single().args)
    }

    @Test
    fun subtitlesListPictureTracksByNameAlone() {
        val fake = FakePlaybackController(playing())
        show(fake)
        compose.onNodeWithText("Subtitles").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("French (PGS)").performClick()
        assertEquals(listOf<Any?>(4L), fake.calls("selectSubtitle").single().args)
    }

    @Test
    fun styleSitsUnderSyncAndPreviewsTheChoicesItSaves() {
        val fake = FakePlaybackController(playing())
        val chosen = mutableListOf<SubtitleChoice>()
        compose.setContent {
            PhoneTheme {
                var style by remember { mutableStateOf(SubtitleChoice()) }
                PhonePlayerScreen(fake, host, PictureState(), CaptionLook(), style, {
                    chosen += it
                    style = it
                }, inPip = false)
            }
        }
        compose.waitForIdle()
        compose.onNodeWithText("Subtitles").performClick()
        compose.waitForIdle()
        // Style comes before the tracks, and says the size now.
        val style = compose.onNode(hasText("Style") and hasText("Normal"))
        val track = compose.onNodeWithText("English (SRT)")
        assertTrue(style.fetchSemanticsNode().boundsInRoot.top < track.fetchSemanticsNode().boundsInRoot.top)
        style.performClick()
        compose.waitForIdle()
        compose.onNodeWithTag(TAG_STYLE_PREVIEW, useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Large").performClick()
        compose.onNodeWithText("55%").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(SubtitleChoice(sizeIndex = 2, brightnessIndex = 3), chosen.last())
        // Choosing keeps the page open; Back goes to Subtitles.
        compose.onNodeWithTag(TAG_STYLE_PREVIEW, useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Back to subtitles").performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Style") and hasText("Large")).assertIsDisplayed()
    }

    @Test
    fun styleShowsOnlyWhileTheSubtitlesChosenAreText() {
        val fake = FakePlaybackController(playing())
        show(fake)
        // Settings has no style of its own: it is under Subtitles.
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTextCount("Style"))
        compose.onNode(hasText("Subtitles") and hasText("English (SRT)")).performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Style") and hasText("Normal")).performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Large").assertIsDisplayed()
        // The next episode starts with pictures: they keep their own look, and the sheet goes back to Subtitles.
        fake.update { it.copy(subtitles = it.subtitles.map { t -> t.copy(selected = t.index == 4L) }, subtitleStyled = false) }
        compose.waitForIdle()
        assertEquals(0, compose.onAllNodesWithTextCount("Large"))
        assertEquals(0, compose.onAllNodesWithTextCount("Style"))
        compose.onNodeWithText("French (PGS)").assertIsDisplayed()
    }

    @Test
    fun settingsLeadToEachMenuAndBack() {
        val fake = FakePlaybackController(playing())
        show(fake)
        compose.onNodeWithContentDescription("Playback settings").performClick()
        compose.waitForIdle()
        compose.onNode(hasText("Quality") and hasText("Original")).assertIsDisplayed()
        compose.onNode(hasText("Audio") and hasText("English (AAC Stereo)")).performClick()
        compose.waitForIdle()
        compose.onNodeWithText("French (EAC3 5.1)").assertIsDisplayed()
        compose.onNodeWithContentDescription("Back to settings").performClick()
        compose.waitForIdle()
        // Below Speed: scrolled to on a short sheet.
        compose.onNodeWithText("Playback details").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(listOf<Any?>(true), fake.calls("setDetailsOpen").first().args)
        compose.onNodeWithContentDescription("Close").performClick()
        compose.waitForIdle()
        assertEquals(listOf<Any?>(false), fake.calls("setDetailsOpen").last().args)
    }

    @Test
    fun aDoubleTapOnTheRightSeeksTenSecondsAndMoreTapsAddUp() {
        val fake = FakePlaybackController(playing())
        show(fake)
        val player = compose.onNodeWithTag(TAG_PLAYER)
        player.performTouchInput { click(androidx.compose.ui.geometry.Offset(width * 0.9f, height * 0.5f)) }
        compose.mainClock.advanceTimeBy(80)
        player.performTouchInput { click(androidx.compose.ui.geometry.Offset(width * 0.9f, height * 0.5f)) }
        compose.waitForIdle()
        assertEquals(listOf<Any?>(40_000L), fake.calls("seekTo").single().args)
        compose.onNodeWithText("+10 s").assertIsDisplayed()
        player.performTouchInput { click(androidx.compose.ui.geometry.Offset(width * 0.9f, height * 0.5f)) }
        compose.waitForIdle()
        compose.onNodeWithText("+20 s").assertIsDisplayed()
    }

    @Test
    fun errorsSayWhyAndOfferTryAgainAndBack() {
        val fake = FakePlaybackController(playing { it.copy(phase = PlayerPhase.Error("The server couldn't be reached.", canRetry = true)) })
        show(fake)
        compose.onNodeWithText("Can't play this item").assertIsDisplayed()
        compose.onNodeWithText("The server couldn't be reached.").assertIsDisplayed()
        compose.onNodeWithText("Try again").performClick()
        assertEquals(1, fake.calls("retry").size)
        compose.onNodeWithText("Back").performClick()
        assertEquals(1, host.backs)
    }

    @Test
    fun theSpinnerSaysReconnectingWhileTheServerIsOutOfReach() {
        val fake = FakePlaybackController(playing { it.copy(phase = PlayerPhase.Buffering, reconnecting = true) })
        show(fake)
        // The spinner shows after 400 ms of waiting.
        compose.mainClock.advanceTimeBy(500)
        compose.waitForIdle()
        compose.onNodeWithText("Reconnecting…").assertIsDisplayed()
        fake.update { it.copy(phase = PlayerPhase.Playing, reconnecting = false) }
        compose.waitForIdle()
        assertTrue(compose.onAllNodesWithTextCount("Reconnecting…") == 0)
    }

    @Test
    fun theBackArrowAndTheTitleLeave() {
        val fake = FakePlaybackController(playing())
        show(fake)
        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithText("Fixture Show").performClick()
        assertEquals(2, host.backs)
    }

    @Test
    fun nothingRecomposesWhilePlayingWithTheControlsHidden() {
        val composed = mutableListOf<String>()
        PlayerProbe.composed = { synchronized(composed) { composed += it } }
        val fake = FakePlaybackController(playing())
        compose.mainClock.autoAdvance = false
        show(fake)
        // The controls hide.
        compose.mainClock.advanceTimeBy(4_000)
        val before = synchronized(composed) { composed.toList() }
        assertTrue(before.contains("screen"))

        // Twenty ticks of the playhead and the buffer, as the session sends them.
        repeat(20) { i ->
            fake.update { it.copy(positionMs = 30_000L + i * 500, bufferedMs = 60_000L + i * 500) }
            compose.mainClock.advanceTimeBy(500)
        }
        val after = synchronized(composed) { composed.toList() }
        assertEquals("compositions while playing hidden: ${after.drop(before.size)}", before.size, after.size)
    }

    @Test
    fun draggingTheSeekBarMovesTheKnobWithoutRecomposingTheControls() {
        val composed = mutableListOf<String>()
        PlayerProbe.composed = { synchronized(composed) { composed += it } }
        // Skip shows: it steps aside for the drag, once.
        val fake = FakePlaybackController(playing { it.copy(skipLabel = "Skip Intro") })
        show(fake)
        val bar = compose.onNodeWithContentDescription("Position")
        bar.performTouchInput { down(androidx.compose.ui.geometry.Offset(width * 0.2f, height / 2f)) }
        compose.waitForIdle()
        val before = synchronized(composed) { composed.size }

        // Twenty moves of the finger along the bar: only the knob, the preview and the times follow it.
        repeat(20) {
            bar.performTouchInput { moveBy(androidx.compose.ui.geometry.Offset(width * 0.02f, 0f)) }
            compose.waitForIdle()
        }
        val during = synchronized(composed) { composed.drop(before) }
        bar.performTouchInput { up() }
        compose.waitForIdle()

        val controls = setOf("seekBar", "centre", "skip", "top", "bottom", "screen")
        assertEquals("compositions while dragging: $during", emptyList<String>(), during.filter { it in controls })
        assertEquals(1, fake.calls("seekTo").size)
    }

    @Test
    fun previewsThatArriveDuringADragShowWithoutTheFingerMoving() {
        val asked = mutableListOf<Long>()
        val fake = FakePlaybackController(playing())
        fake.thumbnails = { at ->
            asked += at
            null
        }
        show(fake)
        val bar = compose.onNodeWithContentDescription("Position")
        bar.performTouchInput {
            down(androidx.compose.ui.geometry.Offset(width * 0.3f, height / 2f))
            moveBy(androidx.compose.ui.geometry.Offset(width * 0.02f, 0f))
        }
        compose.waitForIdle()
        assertEquals(emptyList<Long>(), asked)

        // The file's previews come while the finger rests on the bar: the one under it is asked for at once.
        fake.update { it.copy(hasThumbnails = true) }
        compose.waitForIdle()
        assertEquals(1, asked.size)
        bar.performTouchInput { up() }
    }

    @Test
    fun theBottomButtonsShowInTheirPlaceAsThePlayerOpens() {
        // The screen opens before the server has answered: nothing is known of the item yet.
        val fake = FakePlaybackController(PlayerUiState())
        show(fake)
        val seekBar = compose.onNodeWithContentDescription("Position").getBoundsInRoot()
        val locks = mutableListOf<Rect>()
        fun look() {
            compose.waitForIdle()
            assertEquals(seekBar, compose.onNodeWithContentDescription("Position").getBoundsInRoot())
            locks += compose.onAllNodes(hasText("Lock")).fetchSemanticsNodes().map { it.boundsInRoot }
        }
        look()

        // The item's details: its title, chapters, tracks and qualities.
        fake.update { playing { s -> s.copy(phase = PlayerPhase.Preparing, method = null) } }
        look()
        // The server's answer, then the first frame.
        fake.update { it.copy(method = "Direct play") }
        look()
        fake.update { it.copy(phase = PlayerPhase.Playing) }
        look()

        // Lock shows, and only ever where it ends up.
        assertTrue(locks.isNotEmpty())
        assertEquals("Lock was at $locks", 1, locks.distinct().size)
    }

    @Test
    fun theControlsStayPutAsTheSystemBarsHide() {
        val fake = FakePlaybackController(playing())
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            PhoneTheme {
                PhonePlayerScreen(fake, host, PictureState(), CaptionLook(), SubtitleChoice(), {}, inPip = false)
            }
        }
        compose.waitForIdle()
        val status = Insets.of(0, 24, 0, 0)
        val navigation = Insets.of(0, 0, 0, 48)
        fun bars(shown: Boolean) {
            val insets = WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.statusBars(), if (shown) status else Insets.NONE)
                .setInsetsIgnoringVisibility(WindowInsetsCompat.Type.statusBars(), status)
                .setVisible(WindowInsetsCompat.Type.statusBars(), shown)
                .setInsets(WindowInsetsCompat.Type.navigationBars(), if (shown) navigation else Insets.NONE)
                .setInsetsIgnoringVisibility(WindowInsetsCompat.Type.navigationBars(), navigation)
                .setVisible(WindowInsetsCompat.Type.navigationBars(), shown)
                .build()
            compose.runOnUiThread { ViewCompat.dispatchApplyWindowInsets(view, insets) }
            compose.waitForIdle()
        }
        fun bounds(node: SemanticsNodeInteraction) = node.fetchSemanticsNode().boundsInRoot
        fun controls() = listOf(
            bounds(compose.onNodeWithContentDescription("Back")),
            bounds(compose.onNodeWithContentDescription("Position")),
            bounds(compose.onNodeWithText("Lock")),
        )

        // Where the controls are on a screen without bars.
        val bare = controls()

        // The player's first frame, before the bars have gone: nothing is where the bars would push it.
        bars(shown = true)
        val first = controls()
        assertEquals(bare, first)

        // The bars go a moment later, and a swipe brings them back over the picture: nothing moves.
        bars(shown = false)
        assertEquals(first, controls())
        bars(shown = true)
        assertEquals(first, controls())
    }

    @Test
    fun aVolumeDragMovesItsBarWithoutRecomposingIt() {
        val composed = mutableListOf<String>()
        PlayerProbe.composed = { synchronized(composed) { composed += it } }
        val fake = FakePlaybackController(playing())
        show(fake)
        val player = compose.onNodeWithTag(TAG_PLAYER)
        // Up on the right half, past the touch slop: the volume shows.
        player.performTouchInput {
            down(androidx.compose.ui.geometry.Offset(width * 0.85f, height * 0.6f))
            moveBy(androidx.compose.ui.geometry.Offset(0f, -40f))
        }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Volume").assertIsDisplayed()
        val before = synchronized(composed) { composed.size }

        repeat(10) {
            player.performTouchInput { moveBy(androidx.compose.ui.geometry.Offset(0f, -8f)) }
            compose.waitForIdle()
        }
        val during = synchronized(composed) { composed.drop(before) }
        player.performTouchInput { up() }

        assertEquals("compositions while dragging: $during", emptyList<String>(), during.filter { it == "level" })
        assertTrue(host.level > 0.5f)
    }

    @Test
    fun onACarsScreenTheControlsAreLargerFewerAndSeekTenSecondsFromTheCentre() {
        val fake = FakePlaybackController(playing())
        compose.setContent {
            PhoneTheme {
                CarSized(car = true) {
                    PhonePlayerScreen(fake, host, PictureState(), CaptionLook(), SubtitleChoice(), {}, inPip = false)
                }
            }
        }
        compose.waitForIdle()
        // Google's car app quality criteria: touch targets of 64 dp at least, in the screen's own dp (the
        // nodes' bounds in dp are in the player's, a third larger).
        fun SemanticsNodeInteraction.screenDp() = with(compose.density) { fetchSemanticsNode().boundsInRoot.let { it.width.toDp() to it.height.toDp() } }
        for (button in listOf("Back", "Playback settings", "Back 10 seconds", "Forward 10 seconds")) {
            val (width, height) = compose.onNodeWithContentDescription(button).screenDp()
            assertTrue("$button: $width × $height", width >= 64.dp && height >= 64.dp)
        }
        val (_, subtitles) = compose.onNodeWithText("Subtitles").screenDp()
        assertTrue("Subtitles: $subtitles", subtitles >= 64.dp)
        // Quality is in Settings, the chapters show on the seek bar, and nothing in a car needs a lock.
        for (gone in listOf("Lock", "Quality", "Chapters", "Direct play")) assertEquals(gone, 0, compose.onAllNodesWithTextCount(gone))
        compose.onNodeWithContentDescription("Forward 10 seconds").performClick()
        compose.onNodeWithContentDescription("Back 10 seconds").performClick()
        // From the playhead, which the fake leaves at 0:30.
        assertEquals(listOf(listOf<Any?>(40_000L), listOf<Any?>(20_000L)), fake.calls("seekTo").map { it.args })
    }
}
