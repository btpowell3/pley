package app.pley.android.ui.phone.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyShape
import app.pley.android.designsystem.icon.Icon
import app.pley.android.designsystem.icon.PleyIcon
import app.pley.android.designsystem.icon.PleyIcons

/**
 * A filter or sort chip (design spec §3.4): a 32 dp pill in
 * [surface3][PleyColors.Surface3] with a 48 dp touch target. Selected, it
 * turns [primaryContainer][PleyColors.PrimaryContainer] with
 * [accentBright][PleyColors.AccentBright] text and a check. [icon] leads an
 * unselected chip (the sort's arrows); [dropdown] adds a chevron for
 * chips that open a menu or sheet (Genre, Year).
 */
@Composable
fun PleyChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: PleyIcon? = null,
    dropdown: Boolean = false,
    enabled: Boolean = true,
) {
    val content = if (selected) PleyColors.AccentBright else PleyColors.Fg
    FilterChip(
        selected = selected,
        onClick = onClick,
        modifier = modifier.height(32.dp),
        enabled = enabled,
        shape = PleyShape.Control,
        label = { Text(label, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        leadingIcon = when {
            selected -> ({ Icon(PleyIcons.Check, contentDescription = null, size = 18.dp, tint = content) })
            icon != null -> ({ Icon(icon, contentDescription = null, size = 18.dp, tint = content) })
            else -> null
        },
        trailingIcon = if (dropdown) ({ Icon(PleyIcons.ChevronDown, contentDescription = null, size = 18.dp, tint = content) }) else null,
        border = null,
        colors = FilterChipDefaults.filterChipColors(
            containerColor = PleyColors.Surface3,
            labelColor = PleyColors.Fg,
            iconColor = PleyColors.Fg,
            selectedContainerColor = PleyColors.PrimaryContainer,
            selectedLabelColor = PleyColors.AccentBright,
            selectedLeadingIconColor = PleyColors.AccentBright,
            selectedTrailingIconColor = PleyColors.AccentBright,
        ),
    )
}

/**
 * A choice of a few (design spec §3.4): its options side by side in a
 * 40 dp tray of the page's color with a hairline edge and 48 dp touch
 * targets, the chosen one a pill in [primaryContainer][PleyColors.PrimaryContainer]
 * with [accentBright][PleyColors.AccentBright]. Screen readers hear a
 * radio group. [fonts] draws each option in its own font; without
 * [checks] the chosen one shows by its pill alone, which leaves narrow
 * segments their room. Long words get wider segments ([segmentShares]).
 */
@Composable
fun SegmentedControl(
    options: List<String>,
    selected: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
    fonts: List<FontFamily?>? = null,
    checks: Boolean = true,
) {
    val style = MaterialTheme.typography.labelLarge
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(modifier) {
        val beside = with(LocalDensity.current) { (SegmentPadding * 2 + if (checks) CheckSize + CheckGap else 0.dp).toPx() }
        val shares = remember(options, fonts, style, measurer, beside, constraints.maxWidth) {
            val words = options.mapIndexed { i, option ->
                measurer.measure(option, style.copy(fontFamily = fonts?.getOrNull(i) ?: style.fontFamily), maxLines = 1).size.width.toFloat()
            }
            segmentShares(words, beside, constraints.maxWidth.toFloat())
        }
        Box(
            Modifier
                .matchParentSize()
                .padding(vertical = 4.dp)
                .background(PleyColors.Bg, PleyShape.Control)
                .border(1.dp, PleyColors.Border, PleyShape.Control),
        )
        Row(Modifier.fillMaxWidth().selectableGroup()) {
            options.forEachIndexed { index, option ->
                val chosen = index == selected
                val content = if (chosen) PleyColors.AccentBright else PleyColors.Fg
                val interactions = remember { MutableInteractionSource() }
                Box(
                    Modifier
                        .weight(shares.widths[index])
                        .heightIn(min = 48.dp)
                        .selectable(chosen, interactions, indication = null, role = Role.RadioButton, onClick = { onSelect(index) }),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        Modifier
                            .matchParentSize()
                            .padding(horizontal = 3.dp, vertical = 7.dp)
                            .clip(PleyShape.Field)
                            .background(if (chosen) PleyColors.PrimaryContainer else Color.Transparent)
                            .indication(interactions, ripple()),
                    )
                    Row(Modifier.padding(horizontal = SegmentPadding), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(CheckGap)) {
                        if (checks && chosen) Icon(PleyIcons.Check, contentDescription = null, size = CheckSize, tint = content)
                        Text(
                            option,
                            style = if (shares.scale == 1f) style else style.copy(fontSize = style.fontSize * shares.scale),
                            color = content,
                            fontFamily = fonts?.getOrNull(index),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

/** The room beside a segment's words, and the check before the chosen one's. */
private val SegmentPadding = 8.dp
private val CheckSize = 18.dp
private val CheckGap = 8.dp

/** How segments share their row: the [widths] they take of it, and the [scale] their words are written at. */
internal class SegmentShares(val widths: List<Float>, val scale: Float)

/**
 * Shares [room] between segments whose words are [words] wide, each with
 * [beside] more: alike where every word fits, else each as wide as its
 * word and an even part of what is left. Where the words together don't
 * fit, all are written smaller, down to [MIN_SCALE].
 */
internal fun segmentShares(words: List<Float>, beside: Float, room: Float): SegmentShares {
    val count = words.size
    if (words.all { it + beside <= room / count }) return SegmentShares(List(count) { room / count }, 1f)
    val left = room - words.sum() - beside * count
    if (left >= 0) return SegmentShares(words.map { it + beside + left / count }, 1f)
    // A hair under, as a smaller font's widths are rounded.
    val scale = ((room - beside * count) / words.sum() * 0.98f).coerceAtLeast(MIN_SCALE)
    return SegmentShares(words.map { it * scale + beside }, scale)
}

/** Words get no smaller than this, 10.5 of 14 sp: longer ones end in "…". */
private const val MIN_SCALE = 0.75f
