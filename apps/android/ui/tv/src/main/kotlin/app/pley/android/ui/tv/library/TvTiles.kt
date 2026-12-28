package app.pley.android.ui.tv.library

import android.content.Context
import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.pley.android.common.AppLanguage
import app.pley.android.common.formatWords
import app.pley.android.designsystem.PleyTv
import app.pley.android.designsystem.TvSafeArea
import app.pley.android.designsystem.image.ArtworkImage
import app.pley.android.designsystem.image.MarkGlyph
import app.pley.android.designsystem.tile.ArtworkTileModel
import app.pley.android.designsystem.tile.TileKind
import app.pley.android.model.CollectionSummary
import app.pley.android.model.ItemSummary
import app.pley.android.model.LibraryCategory
import app.pley.android.model.LibrarySort
import app.pley.android.model.format.mediaBadges
import app.pley.android.model.format.mediaLine
import app.pley.android.screens.LibraryTab
import app.pley.android.screens.library.TileFactory
import app.pley.android.screens.library.TileLook
import app.pley.android.ui.tv.R
import java.text.NumberFormat
import kotlin.math.floor
import kotlin.math.max

/**
 * The TV's tiles for library pages, made by the screens' ViewModels off
 * the main thread: the design system's models, the collection counts in
 * this app's words. A ViewModel outlives its screen, so the words are
 * looked up in the language shown each time, never in resources kept from
 * the screen that made it.
 */
internal class TvTiles(context: Context) : TileFactory<ArtworkTileModel> {
    private val app = context.applicationContext

    override fun item(item: ItemSummary, look: TileLook, origin: String): ArtworkTileModel {
        val words = formatWords(AppLanguage.resources(app))
        return when (look) {
            TileLook.Landscape -> ArtworkTileModel.of(item, TileKind.Landscape, origin, words)
            TileLook.Square -> ArtworkTileModel.of(item, TileKind.Square, origin, words)
            TileLook.Poster -> ArtworkTileModel.of(item, TileKind.LibraryGrid, origin, words)
            TileLook.Badged -> ArtworkTileModel.of(item, TileKind.LibraryGrid, origin, words).copy(badges = mediaBadges(item.media))
            TileLook.Bitrate -> ArtworkTileModel.of(item, TileKind.LibraryGrid, origin, words).let { model ->
                val line = mediaLine(item.media, words)
                model.copy(
                    subtitle = line.ifEmpty { model.subtitle },
                    badges = mediaBadges(item.media),
                    description = listOf(model.description, line).filter { it.isNotEmpty() }.joinToString(", "),
                )
            }
        }
    }

    override fun collection(collection: CollectionSummary, category: LibraryCategory?, origin: String): ArtworkTileModel {
        val count = tvCount(AppLanguage.resources(app), tvItemsPlural(category), collection.itemCount)
        return ArtworkTileModel(
            id = collection.id,
            title = collection.title,
            subtitle = count,
            image = ArtworkImage.of(collection.posterUrl, origin),
            description = "${collection.title}, $count",
            // Not a kind of library's: the logo's play.
            mark = MarkGlyph.Play,
        )
    }
}

/** "1,500 movies": [n] in the digits of [resources]' language, with its plural. */
internal fun tvCount(resources: Resources, @PluralsRes plural: Int, n: Int): String =
    resources.getQuantityString(plural, n, digits(resources).format(n))

/** "23 of 1,500 movies": [n] of [of] in the digits of [resources]' language, with the plural of [of]. */
internal fun tvCountOf(resources: Resources, @PluralsRes plural: Int, n: Int, of: Int): String {
    val digits = digits(resources)
    return resources.getQuantityString(plural, of, digits.format(n), digits.format(of))
}

private fun digits(resources: Resources): NumberFormat = NumberFormat.getIntegerInstance(resources.configuration.locales[0])

/** "1,500": [n] in the digits of [resources]' language, on its own (a badge). */
internal fun tvDigits(resources: Resources, n: Int): String = digits(resources).format(n)

/** The noun of a filtered listing of a library of [category]: "23 of 1,500 movies". */
@PluralsRes
internal fun tvItemsOfPlural(category: LibraryCategory?): Int = when (category) {
    LibraryCategory.Shows -> R.plurals.tv_library_count_of_shows
    LibraryCategory.Mixed -> R.plurals.tv_library_count_of_titles
    LibraryCategory.Music -> R.plurals.tv_library_count_of_artists
    LibraryCategory.Audiobooks -> R.plurals.tv_library_count_of_books
    else -> R.plurals.tv_library_count_of_movies
}

/** The noun for what a library of [category] lists, a collection of it included: "movies", "shows", "titles", "artists", "books". */
@PluralsRes
internal fun tvItemsPlural(category: LibraryCategory?): Int = when (category) {
    LibraryCategory.Shows -> R.plurals.tv_library_count_shows
    LibraryCategory.Mixed -> R.plurals.tv_library_count_titles
    LibraryCategory.Music -> R.plurals.tv_library_count_artists
    LibraryCategory.Audiobooks -> R.plurals.tv_library_count_books
    else -> R.plurals.tv_library_count_movies
}

internal fun tvSortLabel(sort: LibrarySort): Int = when (sort) {
    LibrarySort.Title -> R.string.tv_library_sort_title
    LibrarySort.Year -> R.string.tv_library_sort_year
    LibrarySort.Added -> R.string.tv_library_sort_added
    LibrarySort.Rating -> R.string.tv_library_sort_rating
    LibrarySort.UserRating -> R.string.tv_library_sort_user_rating
    LibrarySort.Release -> R.string.tv_library_sort_release
    LibrarySort.Duration -> R.string.tv_library_sort_duration
    LibrarySort.LastPlayed -> R.string.tv_library_sort_last_played
    LibrarySort.Bitrate -> R.string.tv_library_sort_bitrate
}

/** A tab's name in a library of [category]: a mixed one's Library tab is called Titles. */
internal fun tvTabLabel(tab: LibraryTab, category: LibraryCategory?): Int = when (tab) {
    LibraryTab.Recommended -> R.string.tv_library_tab_recommended
    LibraryTab.Library -> if (category == LibraryCategory.Mixed) R.string.tv_library_tab_titles else R.string.tv_library_tab_library
    LibraryTab.Collections -> R.string.tv_library_tab_collections
}

/**
 * The TV grid's columns (design spec §4.2): as many wells of [kind] as fit
 * between the gutter (x = 96) and [end], 14 dp apart: seven posters of 96,
 * from 96 to 858, which leaves the jump control its room at 872 to 912.
 */
internal fun tvGridColumns(kind: TileKind, end: Dp = GridEnd): Int {
    val width = end - PleyTv.Gutter
    return max(1, floor((width + PleyTv.TileGap) / (kind.tvWidth + PleyTv.TileGap)).toInt())
}

/** Where the grid's last column may end: left of the jump control, 16 dp clear of it. */
internal val GridEnd: Dp get() = PleyTv.CanvasWidth - TvSafeArea.Horizontal - JumpSize - PleyTv.TileGap

/** The jump control's circle. */
internal val JumpSize: Dp = 40.dp
