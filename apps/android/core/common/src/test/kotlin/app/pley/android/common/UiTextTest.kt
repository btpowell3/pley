package app.pley.android.common

import android.content.Context
import android.content.res.Configuration
import android.os.LocaleList
import androidx.test.core.app.ApplicationProvider
import java.io.IOException
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Words made where nothing is drawn, put in the language of where they show. */
@RunWith(RobolectricTestRunner::class)
class UiTextTest {
    private val english = ApplicationProvider.getApplicationContext<Context>()

    private fun inLanguage(tag: String): Context =
        english.createConfigurationContext(Configuration().apply { setLocales(LocaleList(Locale.forLanguageTag(tag))) })

    @Test
    fun wordsTakeTheLanguageOfWhereTheyShow() {
        val text = UiText.res(R.string.error_no_answer)
        assertEquals("no answer in time", text.resolve(english))
        assertEquals("aucune réponse à temps", text.resolve(inLanguage("fr-CA")))
        assertEquals("no hubo respuesta a tiempo", text.resolve(inLanguage("es")))
    }

    @Test
    fun argumentsThatAreWordsAreResolvedFirst() {
        val nested = UiText.Sentence(UiText.res(R.string.error_nothing_answers))
        assertEquals("Nothing answers there.", nested.resolve(english))
        assertEquals("Rien ne répond à cette adresse.", nested.resolve(inLanguage("fr")))
        // Korean has no capitals: the sentence only gains its full stop.
        assertEquals("응답이 없습니다.", nested.resolve(inLanguage("ko")))
        assertEquals("Português", UiText.raw("Português").resolve(inLanguage("fr")))
    }

    @Test
    fun aSentenceStartsWithTheCapitalOfTheLanguageShown() {
        // Turkish writes a capital dotted i, where every other language writes "I".
        val sentence = UiText.Sentence(UiText.raw("izin verilmedi"))
        assertEquals("İzin verilmedi.", sentence.resolve(inLanguage("tr")))
        assertEquals("Izin verilmedi.", sentence.resolve(english))
        assertEquals("Orada yanıt veren yok.", UiText.Sentence(UiText.res(R.string.error_nothing_answers)).resolve(inLanguage("tr")))
        assertEquals("İzin verilmedi.", asSentence("izin verilmedi", Locale.forLanguageTag("tr-TR")))
        assertEquals("Izin verilmedi.", asSentence("izin verilmedi"))
    }

    @Test
    fun aSentenceInJapaneseOrChineseEndsWithItsOwnFullStop() {
        val nothing = UiText.Sentence(UiText.res(R.string.error_nothing_answers))
        assertEquals("応答がありません。", nothing.resolve(inLanguage("ja")))
        assertEquals("没有响应。", nothing.resolve(inLanguage("zh-CN")))
        assertEquals("サーバーへの接続に失敗しました。", asSentence("サーバーへの接続に失敗しました", Locale.JAPAN))
        // One that has its full stop already keeps it.
        assertEquals("問題が発生しました。", asSentence("問題が発生しました。", Locale.JAPAN))
        assertEquals("Nothing answers there.", nothing.resolve(english))
        // The stop follows the words' own script: the server's English keeps its point, and Korean,
        // written with spaces, ends with one too.
        assertEquals("Item 42 not found.", asSentence("item 42 not found", Locale.JAPAN))
        assertEquals("항목을 찾을 수 없습니다.", asSentence("항목을 찾을 수 없습니다", Locale.KOREA))
    }

    @Test
    fun sentencesFollowAChineseOrJapaneseFullStopWithNoSpace() {
        assertEquals("サーバーに接続できません。表示中の情報は古い可能性があります。", joinSentences("サーバーに接続できません。", "表示中の情報は古い可能性があります。"))
        assertEquals("请求已关闭！稍后再试。", joinSentences("请求已关闭！", null, "", "稍后再试。"))
        assertEquals("No answer in time. What shows may be out of date.", joinSentences("No answer in time.", "What shows may be out of date."))
        // A server's English message keeps its space before Japanese words.
        assertEquals("Disk full. 後でもう一度お試しください。", joinSentences("Disk full.", "後でもう一度お試しください。"))
        assertEquals("", joinSentences(null, null))
    }

    @Test
    fun anErrorSaysTheAppsWordsOrTheServersAsTheyAre() {
        val written = object : IOException("you were signed out: sign in again"), UserFacing {}
        assertEquals(UiText.raw("you were signed out: sign in again"), errorText(written))
        val own = object : IOException(), UserFacing {
            override val text: UiText = UiText.res(R.string.error_not_pley)
        }
        assertEquals("Ce n’est pas un serveur Pley.", errorSentence(own).resolve(inLanguage("fr")))
    }

    @Test
    fun theLanguagesAreNamedInThemselves() {
        for (language in Language.entries) {
            assertEquals(language.name, language.autonym.let(english::getString), language.autonym.let(inLanguage("es")::getString))
        }
        assertEquals("Français", english.getString(Language.French.autonym))
    }
}
