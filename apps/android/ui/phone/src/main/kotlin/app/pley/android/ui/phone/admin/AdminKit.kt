package app.pley.android.ui.phone.admin

import android.annotation.SuppressLint
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.pley.android.designsystem.PleyColors
import app.pley.android.designsystem.PleyShape
import app.pley.android.designsystem.icon.Icon
import app.pley.android.designsystem.icon.PleyIcons
import app.pley.android.screens.PleyKey
import app.pley.android.screens.admin.AdminDone
import app.pley.android.screens.admin.AdminLoad
import app.pley.android.screens.admin.AdminViewModel
import app.pley.android.ui.phone.R
import app.pley.android.ui.phone.kit.DelayedSpinner
import app.pley.android.ui.phone.kit.EmptyState
import app.pley.android.ui.phone.kit.ErrorState
import app.pley.android.ui.phone.kit.PleyAlertDialog
import app.pley.android.ui.phone.kit.PleyTopAppBar
import app.pley.android.ui.phone.kit.PrimaryButton
import app.pley.android.ui.phone.shell.LocalPhoneNavigator
import app.pley.android.ui.phone.shell.LocalPhoneShell
import app.pley.android.ui.phone.theme.LocalPhoneMetrics

/**
 * The pieces of managing the server on a phone (docs/ANDROID.md,
 * "Managing the server"), with the account kit's groups and rows
 * (SettingsGroup, SettingsRow, SwitchRow, ChoiceSheet) and the kit's
 * dialogs and sheets: a page that reads the server ([AdminPage]), what a
 * value is typed into ([TextEntryDialog]), what a choice may bring
 * ([Caution]), and the toasts of a page's changes ([AdminEvents]).
 */

/** How wide a page of managing the server's column grows, as Settings'. */
internal val ADMIN_MAX_WIDTH: Dp = 640.dp

/**
 * A page of managing the server: the top bar ([title], back, [actions]),
 * then what [load] read: a spinner while it reads, the error with Retry
 * when it couldn't, else [content] in a column as wide as Settings', its
 * groups 28 dp apart. What was shown stays shown when reading it again
 * fails (the toast says why). Once the phone can no longer manage the
 * server ([lost]), the page says so instead ([AdminLost]).
 */
@Composable
internal fun <T> AdminPage(
    title: String,
    load: AdminLoad<T>,
    onRetry: () -> Unit,
    tag: String,
    lost: Boolean,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {},
    content: LazyListScope.(T) -> Unit,
) {
    val navigator = LocalPhoneNavigator.current
    val list = rememberLazyListState()
    Column(modifier.fillMaxSize().testTag(tag)) {
        PleyTopAppBar(title = title, onBack = navigator::back, scrolled = { list.canScrollBackward }, actions = if (lost) ({}) else actions)
        val value = when (load) {
            is AdminLoad.Ready -> load.value
            is AdminLoad.Failed -> load.stale
            AdminLoad.Loading -> null
        }
        when {
            lost -> AdminLost()
            value != null -> AdminColumn(list) { content(value) }
            load is AdminLoad.Failed -> ErrorState(stringResource(R.string.admin_load_failed), load.error, onRetry)
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                DelayedSpinner(stringResource(R.string.admin_loading))
            }
        }
    }
}

/**
 * What a page of managing the server shows once the phone can no longer
 * manage it ([AdminViewModel.lost]): why, and a way back to Me, which
 * then says what would let it (an administrator's account, signing in
 * again), rather than a page that keeps failing.
 */
@Composable
internal fun AdminLost() {
    val navigator = LocalPhoneNavigator.current
    Box(Modifier.fillMaxSize().testTag(ADMIN_LOST), contentAlignment = Alignment.Center) {
        EmptyState(
            title = stringResource(R.string.admin_lost_title),
            body = stringResource(R.string.admin_lost_body),
            icon = PleyIcons.Lock,
            action = { PrimaryButton(stringResource(R.string.admin_lost_action), onClick = { navigator.open(PleyKey.Me) }) },
        )
    }
}

/** The column of a page's groups, centered and no wider than [ADMIN_MAX_WIDTH]. */
@Composable
internal fun AdminColumn(state: androidx.compose.foundation.lazy.LazyListState = rememberLazyListState(), content: LazyListScope.() -> Unit) {
    val metrics = LocalPhoneMetrics.current
    LazyColumn(
        state = state,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = metrics.marginStart, end = metrics.marginEnd, top = 8.dp, bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        content = content,
    )
}

/**
 * A [Modifier] that keeps a group of a page as wide as Settings' at most.
 * Lint doesn't see a property's getter use its receiver, which this one
 * does.
 */
@get:SuppressLint("ModifierFactoryUnreferencedReceiver")
internal val Modifier.adminWidth: Modifier get() = this.widthIn(max = ADMIN_MAX_WIDTH).fillMaxWidth()

/**
 * Runs [block] while the page is on screen (started), and stops it when it
 * isn't, as the web reads what changes only while it shows: a page above
 * it, the app in the background.
 */
@Composable
internal fun WhileShown(key: Any, block: suspend () -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(key, lifecycle) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { block() } }
}

/**
 * The toasts of [model]'s changes: the server's refusals as the shell says
 * them ([app.pley.android.ui.phone.shell.PhoneShellState.report]), and
 * the confirmations [said] has words for.
 */
@Composable
internal fun AdminEvents(model: AdminViewModel, said: (AdminDone) -> String? = { null }) {
    val shell = LocalPhoneShell.current
    LaunchedEffect(model) { model.errors.collect(shell::report) }
    LaunchedEffect(model) {
        model.confirmations.collect { done -> said(done)?.let { shell.toasts.show(it) } }
    }
}

/** What to know of a choice made in a form before it is saved: [text], with [more] under it. */
@Composable
internal fun Caution(text: String, modifier: Modifier = Modifier, more: String? = null) {
    Row(
        modifier
            .fillMaxWidth()
            .clip(PleyShape.Card)
            .background(PleyColors.Warning.copy(alpha = 0.08f))
            .padding(16.dp),
    ) {
        Icon(PleyIcons.TriangleAlert, contentDescription = null, size = 18.dp, tint = PleyColors.Warning)
        Spacer(Modifier.width(12.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(text, style = MaterialTheme.typography.bodyMedium, color = PleyColors.Fg)
            if (more != null) Text(more, style = MaterialTheme.typography.bodySmall, color = PleyColors.Muted)
        }
    }
}

/** How a [TextEntryDialog] takes what is typed. */
internal enum class Entry {
    Text,

    /** Digits only (ports, counts, limits). */
    Number,

    /** Hidden as it is typed, with a button to show it (passwords, keys). */
    Secret,

    /** Digits, hidden as they are typed (a PIN). */
    Pin,

    /** An address (a URL, a host). */
    Address,
}

/**
 * A value typed into a dialog: [title], the field starting on [initial]
 * (its [label] above, [hint] under it), Save and Cancel. [check] answers
 * what's wrong with what is typed, which keeps Save from it and shows
 * under the field; `null` when it's fine. Save hands over what was typed,
 * trimmed but for a secret ([Entry.Secret], [Entry.Pin]); so does the
 * keyboard's Done, but for [multiLine]. [busy]: what
 * was saved is on its way, and Save waits (a dialog the server may refuse
 * stays open until it answers, so what was typed isn't lost).
 *
 * A secret typed is kept in memory only, never in the activity's saved
 * state: the dialog opens empty again after the app is recreated.
 */
@Composable
internal fun TextEntryDialog(
    title: String,
    initial: String,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
    label: String? = null,
    hint: String? = null,
    entry: Entry = Entry.Text,
    multiLine: Boolean = false,
    confirmLabel: String? = null,
    busy: Boolean = false,
    check: (String) -> String? = { null },
) {
    val secret = entry == Entry.Secret || entry == Entry.Pin
    val state = if (secret) remember { TextFieldState(initial) } else rememberTextFieldState(initial)
    val focus = remember { FocusRequester() }
    var tried by remember { mutableStateOf(false) }
    val typed = state.text.toString().let { if (secret) it else it.trim() }
    val problem = check(typed)
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    val colors = OutlinedTextFieldDefaults.colors(
        focusedBorderColor = PleyColors.AccentBright,
        unfocusedBorderColor = PleyColors.Control,
        focusedLabelColor = PleyColors.AccentBright,
        unfocusedLabelColor = PleyColors.Muted,
        cursorColor = PleyColors.AccentBright,
        focusedSupportingTextColor = PleyColors.Muted,
        unfocusedSupportingTextColor = PleyColors.Muted,
        errorSupportingTextColor = PleyColors.DangerText,
    )
    val showProblem = tried && problem != null
    val supporting: (@Composable () -> Unit)? = when {
        showProblem -> ({ Text(problem) })
        hint != null -> ({ Text(hint) })
        else -> null
    }
    val save = {
        tried = true
        if (problem == null && !busy) onSave(typed)
    }
    val keyboard = KeyboardOptions(
        keyboardType = when (entry) {
            Entry.Number -> KeyboardType.Number
            Entry.Secret -> KeyboardType.Password
            Entry.Pin -> KeyboardType.NumberPassword
            Entry.Address -> KeyboardType.Uri
            Entry.Text -> KeyboardType.Text
        },
        imeAction = if (multiLine) ImeAction.Default else ImeAction.Done,
    )
    // The keyboard's Done saves: in landscape, the keyboard covers the dialog's buttons.
    val done: KeyboardActionHandler? = if (multiLine) null else KeyboardActionHandler { save() }
    PleyAlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(
                onClick = save,
                enabled = !busy,
                colors = ButtonDefaults.textButtonColors(contentColor = PleyColors.AccentBright),
                modifier = Modifier.testTag(TEXT_ENTRY_SAVE),
            ) { Text(confirmLabel ?: stringResource(R.string.admin_save), style = MaterialTheme.typography.labelLarge) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, colors = ButtonDefaults.textButtonColors(contentColor = PleyColors.Fg)) {
                Text(stringResource(R.string.admin_cancel), style = MaterialTheme.typography.labelLarge)
            }
        },
        title = { Text(title, style = MaterialTheme.typography.headlineSmall) },
        text = {
            val field = Modifier.fillMaxWidth().focusRequester(focus).testTag(TEXT_ENTRY_FIELD)
            if (secret) {
                OutlinedSecureTextField(
                    state = state,
                    modifier = field,
                    label = label?.let { { Text(it) } },
                    supportingText = supporting,
                    isError = showProblem,
                    keyboardOptions = keyboard,
                    onKeyboardAction = done,
                    shape = PleyShape.Field,
                    colors = colors,
                )
            } else {
                OutlinedTextField(
                    state = state,
                    modifier = field,
                    label = label?.let { { Text(it) } },
                    supportingText = supporting,
                    isError = showProblem,
                    lineLimits = if (multiLine) TextFieldLineLimits.MultiLine(maxHeightInLines = 5) else TextFieldLineLimits.SingleLine,
                    keyboardOptions = keyboard,
                    onKeyboardAction = done,
                    shape = PleyShape.Field,
                    colors = colors,
                )
            }
        },
        shape = PleyShape.Dialog,
        containerColor = PleyColors.Surface2,
        titleContentColor = PleyColors.Fg,
        textContentColor = PleyColors.Muted,
        tonalElevation = 0.dp,
    )
}

/** What a number typed into a [TextEntryDialog] is, within [range]; `null` when it isn't one. */
internal fun numberIn(text: String, range: LongRange): Long? = text.toLongOrNull()?.takeIf { it in range }

/** The words for a [TextEntryDialog]'s number check: "From 1 to 1000". */
@Composable
internal fun numberProblem(range: LongRange): (String) -> String? {
    val words = LocalResources.current.getString(R.string.admin_number_range, range.first, range.last)
    return { text -> if (numberIn(text, range) == null) words else null }
}

internal const val ADMIN_LOST = "pley.admin.lost"
internal const val TEXT_ENTRY_FIELD = "pley.admin.entry.field"
internal const val TEXT_ENTRY_SAVE = "pley.admin.entry.save"
