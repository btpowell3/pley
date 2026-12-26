package app.pley.android.ui.phone.kit

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRowDefaults
import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyShape
import app.pley.android.ui.phone.theme.LocalPhoneMetrics

/**
 * A page's tabs (design spec §4.2): Material's primary tabs from the page's
 * margin, the current one ([selected], an index of [labels]) in
 * [fg][PleyColors.Fg] over a 3 dp accent indicator, the rest
 * [muted][PleyColors.Muted], over a hairline. A library's Recommended,
 * Library and Collections; Live TV's Guide, Channels and Recordings.
 */
@Composable
fun PageTabs(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier, tabModifier: (Int) -> Modifier = { Modifier }) {
    val metrics = LocalPhoneMetrics.current
    val index = selected.coerceIn(0, (labels.size - 1).coerceAtLeast(0))
    PrimaryScrollableTabRow(
        selectedTabIndex = index,
        modifier = modifier.fillMaxWidth(),
        containerColor = PleyColors.Bg,
        contentColor = PleyColors.Fg,
        edgePadding = (metrics.marginStart - 16.dp).coerceAtLeast(0.dp),
        minTabWidth = 0.dp,
        indicator = {
            TabRowDefaults.PrimaryIndicator(
                modifier = Modifier.tabIndicatorOffset(index, matchContentSize = true),
                width = Dp.Unspecified,
                height = 3.dp,
                color = PleyColors.Accent,
                shape = PleyShape.Control,
            )
        },
        divider = { HorizontalDivider(Modifier.padding(start = metrics.marginStart, end = metrics.marginEnd), thickness = 1.dp, color = PleyColors.Surface4) },
    ) {
        labels.forEachIndexed { at, label ->
            Tab(
                selected = at == index,
                onClick = { onSelect(at) },
                selectedContentColor = PleyColors.Fg,
                unselectedContentColor = PleyColors.Muted,
                text = { Text(label, style = MaterialTheme.typography.titleMedium, maxLines = 1) },
                modifier = tabModifier(at),
            )
        }
    }
}
