package app.pley.android.ui.phone.library

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import app.pley.android.designsystem.icon.PleyIcons
import app.pley.android.designsystem.tile.ArtworkTileModel
import app.pley.android.designsystem.tile.rememberSkeleton
import app.pley.android.model.LibraryCategory
import app.pley.android.screens.LibraryTab
import app.pley.android.screens.PleyKey
import app.pley.android.screens.library.LibraryDeps
import app.pley.android.screens.library.LibraryUiState
import app.pley.android.screens.library.LibraryViewModel
import app.pley.android.screens.screensGraph
import app.pley.android.ui.phone.R
import app.pley.android.ui.phone.kit.EmptyState
import app.pley.android.ui.phone.kit.ErrorState
import app.pley.android.ui.phone.kit.PageTabs
import app.pley.android.ui.phone.kit.PleyIconButton
import app.pley.android.ui.phone.kit.PleyTopAppBar
import app.pley.android.ui.phone.shell.LocalPhoneNavigator
import app.pley.android.ui.phone.shell.ReportLoad
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

/**
 * A library's page on the phone (design spec §4.2, mockup phone-library):
 * the library's name and Search in the top bar, the Recommended, Library
 * and Collections tabs, then the tab's content. The tab, sort and
 * filters are kept with the page, so they come back after process death,
 * and on the device for each library and profile, so the library opens
 * again on the tab it was left on.
 */
@Composable
internal fun LibraryScreen(key: PleyKey.Library) {
    var saved by rememberSaveable { mutableStateOf<String?>(null) }
    val tiles = rememberPhoneTiles()
    val vm: LibraryViewModel<ArtworkTileModel> = viewModel {
        LibraryViewModel(key.libraryId, key.tab, saved, LibraryDeps.of(screensGraph()), tiles, key.view)
    }
    LaunchedEffect(vm) {
        vm.state.map { it.params.toQueryString() }.distinctUntilChanged().collect { saved = it }
    }
    val state by vm.state.collectAsStateWithLifecycle()
    LibraryPage(state, vm)
}

@Composable
private fun LibraryPage(state: LibraryUiState<ArtworkTileModel>, vm: LibraryViewModel<ArtworkTileModel>) {
    val navigator = LocalPhoneNavigator.current
    val skeleton = rememberSkeleton(animated = true)
    Column(Modifier.fillMaxSize()) {
        PleyTopAppBar(
            title = state.library?.name.orEmpty(),
            onBack = navigator::back,
            actions = {
                PleyIconButton(PleyIcons.Search, stringResource(R.string.library_search), onClick = { navigator.open(PleyKey.Search()) })
            },
        )
        when {
            state.missing -> EmptyState(
                title = stringResource(R.string.library_missing_title),
                body = stringResource(R.string.library_missing_body),
                icon = PleyIcons.FolderSearch,
            )
            state.libraryError != null -> ErrorState(stringResource(R.string.library_failed), state.libraryError!!, onRetry = vm::retry)
            // The tab the library was left on is read first: no other flashes before it.
            state.openedOn == null -> Unit
            else -> {
                // Saved tiles shown while the server is out of reach raise the offline banner.
                ReportLoad(
                    when (state.params.tab) {
                        LibraryTab.Recommended -> state.recommended
                        LibraryTab.Library -> state.grid.cells
                        LibraryTab.Collections -> state.collections
                    },
                )
                LibraryTabs(state.tabs, state.params.tab, state.category, onSelect = vm::select)
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when (state.params.tab) {
                        LibraryTab.Recommended -> RecommendedPane(state, vm, skeleton)
                        LibraryTab.Library -> LibraryPane(state, vm, skeleton)
                        LibraryTab.Collections -> CollectionsPane(
                            state.collections,
                            state.category,
                            onRetry = vm::retry,
                            skeleton = skeleton,
                            filters = remember(vm) { CollectionFilters(vm::collectionCategory, vm::clearCollectionFilters) },
                        )
                    }
                }
            }
        }
    }
}

/** The library's tabs ([PageTabs]). */
@Composable
private fun LibraryTabs(tabs: List<LibraryTab>, selected: LibraryTab, category: LibraryCategory?, onSelect: (LibraryTab) -> Unit) {
    PageTabs(
        labels = tabs.map { stringResource(tabLabel(it, category)) },
        selected = tabs.indexOf(selected).coerceAtLeast(0),
        onSelect = { onSelect(tabs[it]) },
    )
}

/** A tab's name in a library of [category]: a mixed one's Library tab is called Titles. */
internal fun tabLabel(tab: LibraryTab, category: LibraryCategory?): Int = when (tab) {
    LibraryTab.Recommended -> R.string.library_tab_recommended
    LibraryTab.Library -> if (category == LibraryCategory.Mixed) R.string.library_tab_titles else R.string.library_tab_library
    LibraryTab.Collections -> R.string.library_tab_collections
}
