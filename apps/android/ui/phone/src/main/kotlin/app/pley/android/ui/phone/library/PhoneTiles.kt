package app.pley.android.ui.phone.library

import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.pley.android.common.AppLanguage
import app.pley.android.common.UiText
import app.pley.android.common.formatWords
import app.pley.android.common.resolve
import app.pley.android.data.GridDensity
import app.pley.android.designsystem.PleyPhone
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
import app.pley.android.screens.library.TileFactory
import app.pley.android.screens.library.TileLook
import app.pley.android.ui.phone.R
import java.text.NumberFormat
import kotlin.math.floor
import kotlin.math.max

/**
 * The phone's tiles for library pages, made by the screens' ViewModels off
 * the main thread: the design system's models, the collection counts in
 * this app's words, in the language of [resources] as each tile is made
 * (the ViewModels outlive a change of language).
 */
internal class PhoneTiles(private val resources: () -> Resources) : TileFactory<ArtworkTileModel> {
    override fun item(item: ItemSummary, look: TileLook, origin: String): ArtworkTileModel {
        val words = formatWords(resources())
        return when (look) {
            TileLook.Landscape -> ArtworkTileModel.of(item, TileKind.Landscape, origin, words)
            TileLook.Square -> ArtworkTileModel.of(item, TileKind.Square, origin, words)
            TileLook.Poster -> ArtworkTileModel.of(item, TileKind.Poster, origin, words)
            TileLook.Badged -> ArtworkTileModel.of(item, TileKind.Poster, origin, words).copy(badges = mediaBadges(item.media))
            TileLook.Bitrate -> ArtworkTileModel.of(item, TileKind.Poster, origin, words).let { model ->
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
        val count = count(resources(), itemsPlural(category), collection.itemCount)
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

/**
 * The phone's tiles for a screen's ViewModel, in the language shown each
 * time it makes one: the app's resources (AppLanguage.resources), never a
 * screen's, which the ViewModel would keep after the screen is gone.
 */
@Composable
internal fun rememberPhoneTiles(): PhoneTiles {
    val app = LocalContext.current.applicationContext
    return remember(app) { PhoneTiles { AppLanguage.resources(app) } }
}

/** "1,500": [n] in the digits of [resources]' language, on its own (a badge, a heading's count). */
internal fun digits(resources: Resources, n: Int): String = NumberFormat.getIntegerInstance(resources.configuration.locales[0]).format(n)

/** "1,500 movies": [n] in the digits of [resources]' language, with its plural. */
internal fun count(resources: Resources, @PluralsRes plural: Int, n: Int): String =
    resources.getQuantityString(plural, n, NumberFormat.getIntegerInstance(resources.configuration.locales[0]).format(n))

/** "23 of 1,500 movies": [n] of [of] in the digits of [resources]' language, with the plural of [of]. */
internal fun countOf(resources: Resources, @PluralsRes plural: Int, n: Int, of: Int): String {
    val digits = NumberFormat.getIntegerInstance(resources.configuration.locales[0])
    return resources.getQuantityString(plural, of, digits.format(n), digits.format(of))
}

/** These words one after the other, in the language of [resources]: "4 albums · 40 tracks". */
internal fun List<UiText>.joined(resources: Resources, separator: String = " · "): String =
    joinToString(separator) { it.resolve(resources) }

/** The noun of a filtered listing of a library of [category]: "23 of 1,500 movies". */
@PluralsRes
internal fun itemsOfPlural(category: LibraryCategory?): Int = when (category) {
    LibraryCategory.Shows -> R.plurals.library_count_of_shows
    LibraryCategory.Mixed -> R.plurals.library_count_of_titles
    LibraryCategory.Music -> R.plurals.library_count_of_artists
    LibraryCategory.Audiobooks -> R.plurals.library_count_of_books
    else -> R.plurals.library_count_of_movies
}

/** The noun for what a library of [category] lists, a collection of it included: "movies", "shows", "titles", "artists", "books". */
@PluralsRes
internal fun itemsPlural(category: LibraryCategory?): Int = when (category) {
    LibraryCategory.Shows -> R.plurals.library_count_shows
    LibraryCategory.Mixed -> R.plurals.library_count_titles
    LibraryCategory.Music -> R.plurals.library_count_artists
    LibraryCategory.Audiobooks -> R.plurals.library_count_books
    else -> R.plurals.library_count_movies
}

/** A sort's name, as the web's select shows it. */
internal fun sortLabel(sort: LibrarySort): Int = when (sort) {
    LibrarySort.Title -> R.string.library_sort_title
    LibrarySort.Year -> R.string.library_sort_year
    LibrarySort.Added -> R.string.library_sort_added
    LibrarySort.Rating -> R.string.library_sort_rating
    LibrarySort.UserRating -> R.string.library_sort_user_rating
    LibrarySort.Release -> R.string.library_sort_release
    LibrarySort.Duration -> R.string.library_sort_duration
    LibrarySort.LastPlayed -> R.string.library_sort_last_played
    LibrarySort.Bitrate -> R.string.library_sort_bitrate
}

/**
 * The narrowest a grid's card gets at each [GridDensity]: Small fits four
 * across a 412 dp phone, Medium (the design's 118 dp poster) three, Large
 * two.
 */
internal fun densityMinWidth(density: GridDensity, kind: TileKind): Dp {
    val medium = kind.phoneMinWidth
    return when (density) {
        GridDensity.Small -> medium * 0.8f
        GridDensity.Medium -> medium
        GridDensity.Large -> medium * 1.3f
    }
}

/**
 * The columns of a library grid [available] wide at [density] (design
 * spec §3.2): as many cards of the density's minimum width as fit, each
 * giving up at most 15 % of it, never fewer than 2.
 */
internal fun libraryColumns(density: GridDensity, kind: TileKind, available: Dp, gap: Dp = PleyPhone.TileGap): Int =
    max(2, floor((available + gap) / (densityMinWidth(density, kind) * (1f - SLACK) + gap)).toInt())

/** The width of each of [columns] cards across [available]. */
internal fun cellWidth(columns: Int, available: Dp, gap: Dp = PleyPhone.TileGap): Dp =
    ((available - gap * (columns - 1)) / columns).coerceAtLeast(1.dp)

private const val SLACK = 0.15f

/**
 * [columns] cells of one width, so every card's art is the same height
 * (fixed cells hand the odd pixels to the first columns, which makes their
 * posters a pixel taller); the pixels left over go to the end margin.
 */
internal class EqualCells(private val columns: Int) : GridCells {
    override fun Density.calculateCrossAxisCellSizes(availableSize: Int, spacing: Int): List<Int> {
        val each = ((availableSize - spacing * (columns - 1)) / columns).coerceAtLeast(1)
        return List(columns) { each }
    }

    override fun equals(other: Any?): Boolean = other is EqualCells && other.columns == columns

    override fun hashCode(): Int = columns
}
