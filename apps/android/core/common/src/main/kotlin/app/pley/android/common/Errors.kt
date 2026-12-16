package app.pley.android.common

import java.util.Locale

/**
 * An error whose words are already written for people: one of the app's
 * ([text], in every language), or the server's own sentence (its message,
 * as it is). [errorText] shows it as it is.
 */
interface UserFacing {
    /** The app's words for it; `null` when its message is the words, as it is (the server's). */
    val text: UiText? get() = null
}

/**
 * What a stub of the native app answers: that part isn't built yet. It
 * says so in the app rather than failing quietly.
 */
class NotBuiltYet(what: String) : UnsupportedOperationException("$what isn't built yet"), UserFacing

/**
 * Why [error] happened, in a few words for people, to put in the language
 * shown where it shows: "no answer in time". Any other network failure is
 * one sentence: OkHttp's own words ("unexpected end of stream on
 * http://…") stay in the error, for its details.
 */
fun errorText(error: Throwable): UiText = when (error) {
    is java.net.ConnectException, is java.net.NoRouteToHostException -> UiText.res(R.string.error_nothing_answers)
    is java.net.SocketTimeoutException -> UiText.res(R.string.error_no_answer)
    is java.net.UnknownHostException -> UiText.res(R.string.error_unknown_host)
    is javax.net.ssl.SSLException -> UiText.res(R.string.error_secure_connection)
    is UserFacing -> error.text ?: UiText.raw(error.message ?: error.javaClass.simpleName)
    is org.json.JSONException -> UiText.res(R.string.error_not_pley)
    is java.io.IOException -> UiText.res(R.string.error_connection_failed)
    else -> UiText.raw(error.message ?: error.javaClass.simpleName)
}

/** Why [error] happened, as a sentence for people: "No answer in time." */
fun errorSentence(error: Throwable): UiText = UiText.Sentence(errorText(error))

/**
 * [text] as a sentence: a capital first, a full stop last (the app's own
 * texts come in lower case, without one). The capital is [locale]'s, the
 * language shown: Turkish writes "i" as "İ". Words ending in Japanese or
 * Chinese (kana, a CJK character or a full-width form) take their own full
 * stop, "。", as the other apps' do; the server's English and Korean take ".".
 */
fun asSentence(text: String, locale: Locale = Locale.ROOT): String {
    val capital = text.trim().replaceFirstChar { it.titlecase(locale) }
    return when {
        capital.isEmpty() || capital.last() in ".…!?。！？" -> capital
        wideScript(capital.last()) -> "$capital。"
        else -> "$capital."
    }
}

/**
 * Sentences one after another, the empty ones left out: a space between
 * them, but none after Chinese's or Japanese's "。", "！" or "？", which those
 * languages write with no space after them.
 */
fun joinSentences(vararg parts: String?): String = buildString {
    for (part in parts) {
        if (part.isNullOrEmpty()) continue
        if (isNotEmpty() && last() !in "。！？") append(' ')
        append(part)
    }
}

/** Whether [text] holds Japanese or Chinese writing, as [wideScript] reads it. */
fun writtenInCjk(text: String): Boolean = text.any(::wideScript)

/** Whether [c] is Japanese or Chinese writing: CJK punctuation, kana, a CJK character, or a full-width form. */
private fun wideScript(c: Char): Boolean = c in '\u3000'..'\u30ff' || c in '\u3400'..'\u9fff' || c in '\uff00'..'\uffef'
