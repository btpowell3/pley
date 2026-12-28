package app.pley.android.ui.phone.admin.libraries

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.pley.android.data.Session
import app.pley.android.model.Me
import app.pley.android.screens.Navigator
import app.pley.android.screens.PleyKey
import app.pley.android.testing.data.FakeServerAdmin
import app.pley.android.ui.phone.account.AccountTestApplication
import app.pley.android.ui.phone.account.AccountTestGraph
import app.pley.android.ui.phone.kit.LocalOffline
import app.pley.android.ui.phone.shell.LocalPhoneNavigator
import app.pley.android.ui.phone.shell.LocalPhoneShell
import app.pley.android.ui.phone.shell.PhoneShellState
import app.pley.android.ui.phone.shell.rememberPhoneNavigation
import app.pley.android.ui.phone.theme.PhoneTheme
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A library's page says what a mixed library brings before it is saved as one. The screen is tall, so all of it is drawn. */
@RunWith(RobolectricTestRunner::class)
@Config(qualifiers = "w412dp-h3000dp-xxhdpi", application = AccountTestApplication::class)
class LibraryAdminScreenUiTest {
    @get:Rule
    val compose = createComposeRule()

    private val graph = AccountTestGraph()
    private val server = FakeServerAdmin().apply {
        for ((id, mixed) in listOf(3 to false, 4 to true)) {
            answer(
                "GET /api/libraries/$id",
                """{"id":$id,"name":"Films","kind":"movies","paths":["/m/a"],"mixed":$mixed,"folder_kinds":["movies"],"item_count":2,"created_at":1,"scanned_at":5,"scanning":false}""",
            )
        }
        answer("GET /api/activity", """{"scans":[]}""")
    }

    private val navigator = object : Navigator {
        override fun open(key: PleyKey) = Unit
        override fun back() = Unit
        override fun restart(key: PleyKey) = Unit
    }

    @Before
    fun graph() {
        graph.admin = server
        graph.sessionFlow.value = Session(AccountTestGraph.SERVER, Me(id = 1, username = "ann", name = "Ann", accountAdmin = true), setOf("server"))
        AccountTestApplication.graph = graph
    }

    private fun show(id: String) {
        compose.setContent {
            PhoneTheme {
                val navigation = rememberPhoneNavigation(PleyKey.Home) {}
                val resources = LocalResources.current
                val shell = remember { PhoneShellState(navigation, resources, AccountTestGraph.SERVER) }
                CompositionLocalProvider(
                    LocalPhoneNavigator provides navigator,
                    LocalPhoneShell provides shell,
                    LocalOffline provides shell.offlineState,
                ) { LibraryAdminScreen(id) }
            }
        }
        compose.waitUntil(5_000) { compose.onAllNodesWithTag(LIBRARY_SAVE).fetchSemanticsNodes().isNotEmpty() }
    }

    private val warning get() = compose.onNodeWithText("Mixed libraries may cause issues with detection and metadata matching.")
    private val forGood get() = compose.onNodeWithText("Once saved, this can't be undone.")

    @Test
    fun aNewLibrarysTypesAreInOrderAndMixedWarns() {
        show(PleyKey.Manage.NEW)
        warning.assertDoesNotExist()
        compose.onNodeWithTag(LIBRARY_KIND).performClick()
        val types = listOf("Movies", "TV Shows", "Mixed", "Music")
        val tops = types.map { compose.onNode(hasText(it) and isSelectable()).getUnclippedBoundsInRoot().top }
        assertEquals(tops.sorted(), tops)
        compose.onNode(hasText("Mixed") and isSelectable()).performClick()
        warning.assertExists()
        // Not made yet, it can still be of another type.
        forGood.assertDoesNotExist()
    }

    @Test
    fun makingALibraryAMixedOneWarnsAndSaysThatItIsForGood() {
        show("3")
        compose.onNodeWithText("Keeps movies and TV shows together in one library.").assertExists()
        warning.assertDoesNotExist()
        forGood.assertDoesNotExist()
        compose.onNodeWithTag(LIBRARY_MIXED).performClick()
        warning.assertExists()
        forGood.assertExists()
        // Turned off again before it is saved, there is nothing to undo.
        compose.onNodeWithTag(LIBRARY_MIXED).performClick()
        warning.assertDoesNotExist()
        forGood.assertDoesNotExist()
    }

    @Test
    fun aLibrarySavedAsAMixedOneSaysNothingOfIt() {
        show("4")
        compose.onNodeWithTag(LIBRARY_MIXED).assertDoesNotExist()
        warning.assertDoesNotExist()
        forGood.assertDoesNotExist()
    }
}
