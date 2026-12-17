"""The add-on's languages: its strings.po files, which language it shows
(packages/tv/test/fixtures/language.json, as the Samsung apps do), its own
lookup of the words, and the profile's own language."""

import collections
import glob
import json
import os
import re
import shutil
import tempfile
import time
import unittest
from unittest import mock
import xml.etree.ElementTree as ET

import support
import xbmc
import xbmcaddon
import xbmcgui
from pley import api, i18n, kodi, language, livetv, profiles, requests, window, words
from pley import layout as L

HERE = os.path.dirname(os.path.abspath(__file__))
ADDON = os.path.join(HERE, "..", "plugin.video.pley")
FIXTURE = os.path.join(HERE, "..", "..", "..", "packages", "tv", "test", "fixtures", "language.json")
# A word's values: %s and %d (%% is a percent sign), and {names}.
VALUES = re.compile(r"%[sd]|\{[a-z]+\}")


def catalog(language_):
    with open(os.path.join(i18n.ROOT, i18n.FOLDERS[language_], "strings.po"), encoding="utf-8") as f:
        return i18n.parse(f.read(), english=language_ == i18n.ENGLISH)


class CatalogTest(unittest.TestCase):
    """Every language has every word, with the same values in it."""

    def test_every_language_has_every_word_with_the_same_values(self):
        english = catalog("en")
        self.assertGreater(len(english), 400)
        for language_ in ("fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"):
            found = catalog(language_)
            self.assertEqual(sorted(found), sorted(english), language_)
            for id_, text in found.items():
                self.assertTrue(text.strip(), "%s #%d is empty" % (language_, id_))
                self.assertEqual(
                    sorted(VALUES.findall(text)), sorted(VALUES.findall(english[id_])), "%s #%d: %s" % (language_, id_, text)
                )

    def test_the_files_keep_kodis_layout(self):
        # Kodi reads them too (the settings): the same entries, in the same
        # order, each msgid the English words.
        def entries(language_):
            with open(os.path.join(i18n.ROOT, i18n.FOLDERS[language_], "strings.po"), encoding="utf-8") as f:
                return re.findall(r'msgctxt "(#\d+)"\nmsgid "(.*)"', f.read())

        english = entries("en")
        for language_ in ("fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko"):
            self.assertEqual(entries(language_), english, language_)
        with open(os.path.join(i18n.ROOT, i18n.FOLDERS["en"], "strings.po"), encoding="utf-8") as f:
            self.assertNotRegex(f.read(), r'msgstr "[^"]', "English's words are its msgids")

    def test_every_name_the_code_has_is_a_word(self):
        english = catalog("en")
        for name, id_ in kodi.TEXT.items():
            self.assertIn(id_, english, name)
        self.assertEqual(len(set(kodi.TEXT.values())), len(kodi.TEXT))
        for name, first in kodi.COUNTS.items():
            for form in range(len(i18n.FORMS)):
                self.assertIn(first + form, english, "%s, %s" % (name, i18n.FORMS[form]))
                self.assertNotIn(first + form, kodi.TEXT.values(), name)
        for id_ in kodi.MONTHS + kodi.WEEKDAYS + kodi.BYTES + tuple(kodi.LANGUAGE_NAMES.values()) + L.WORDS:
            self.assertIn(id_, english)
        self.assertEqual(len(kodi.MONTHS), 12)
        self.assertEqual(len(kodi.WEEKDAYS), 7)

    def test_a_count_has_four_ids_and_a_language_writes_a_form_it_lacks_as_other(self):
        self.assertEqual(i18n.FORMS, ("one", "few", "many", "other"))
        firsts = sorted(kodi.COUNTS.values())
        self.assertEqual([b - a for a, b in zip(firsts, firsts[1:])], [len(i18n.FORMS)] * (len(firsts) - 1), "in a row")
        english = catalog("en")
        for name, first in kodi.COUNTS.items():
            one, few, many, other = (first + form for form in range(4))
            self.assertEqual(english[few], english[other], name)
            self.assertEqual(english[many], english[other], name)
            for language_ in ("fr", "es"):
                self.assertEqual(catalog(language_)[few], catalog(language_)[other], "%s: %s" % (language_, name))
            for language_ in ("de", "tr"):
                found = catalog(language_)
                self.assertEqual({found[few], found[many]}, {found[other]}, "%s: %s" % (language_, name))
            for language_ in ("zh-CN", "zh-TW", "ja", "ko"):
                found = catalog(language_)
                self.assertEqual({found[one], found[few], found[many]}, {found[other]}, "%s: %s" % (language_, name))

    def test_every_word_the_sources_name_is_there(self):
        # kodi.text("name"), T("name"), text("name"), and the counted ones.
        named = re.compile(r'\b(?:T|text|kodi\.text)\(\s*"([a-z0-9_]+)"(?=\s*[),])')
        counted = re.compile(r'\bkodi\.(?:count|counted)\(\s*"([a-z0-9_]+)"(?=\s*[),])')
        missing, found = [], 0
        for path in glob.glob(os.path.join(ADDON, "resources", "lib", "pley", "*.py")):
            with open(path, encoding="utf-8") as f:
                source = f.read()
            for name in named.findall(source):
                found += 1
                if name not in kodi.TEXT:
                    missing.append("%s: %s" % (os.path.basename(path), name))
            for name in counted.findall(source):
                found += 1
                if name not in kodi.COUNTS:
                    missing.append("%s: %s" % (os.path.basename(path), name))
        self.assertGreater(found, 300, "the sources weren't found")
        self.assertEqual(missing, [])

    def test_the_settings_labels_are_words(self):
        english = catalog("en")
        tree = ET.parse(os.path.join(ADDON, "resources", "settings.xml"))
        labels = [e.get("label") for e in tree.iter() if e.get("label")] + [e.text for e in tree.iter("heading")]
        self.assertGreater(len(labels), 20)
        for label in labels:
            self.assertIn(int(label), english, label)

    def test_the_windows_draw_their_words_from_the_language_shown(self):
        # Kodi's $ADDON[] would be in Kodi's language: each word is a Home
        # property the add-on fills (kodi.show_words).
        drawn = set()
        for path in glob.glob(os.path.join(ADDON, "resources", "skins", "default", "1080i", "*.xml")):
            with open(path, encoding="utf-8") as f:
                text = f.read()
            self.assertNotIn("$ADDON[", text, path)
            self.assertNotIn("$LOCALIZE[", text, path)
            drawn |= {int(n) for n in re.findall(r"Window\(Home\)\.Property\(pley\.word\.(\d+)\)", text)}
        self.assertEqual(drawn, set(L.WORDS))

    def test_french_has_no_break_spaces_before_its_tall_marks_and_curly_apostrophes(self):
        for id_, text in catalog("fr").items():
            self.assertNotIn("'", text, "fr #%d has a straight apostrophe (’): %s" % (id_, text))
            self.assertNotIn("...", text, "fr #%d has three dots (…): %s" % (id_, text))
            # A no-break space (U+00A0) before : ; ? ! » and after «, never an ordinary one or none.
            self.assertIsNone(re.search(r" [:;?!»]|« ", text), "fr #%d has an ordinary space: %s" % (id_, text))
            self.assertIsNone(re.search(r"[\w}][;?!»]|[\w}]:(\s|$)|«[\w{%]", text), "fr #%d needs a no-break space: %s" % (id_, text))

    def test_polish_quotes_and_punctuates_its_own_way(self):
        for id_, text in catalog("pl").items():
            self.assertNotIn("'", text, "pl #%d has a straight apostrophe: %s" % (id_, text))
            self.assertNotIn("...", text, "pl #%d has three dots (…): %s" % (id_, text))
            # „…”, never English's “…”.
            self.assertNotIn("“", text, "pl #%d opens a quote as English does („): %s" % (id_, text))
            self.assertEqual(text.count("„"), text.count("”"), "pl #%d: %s" % (id_, text))
            # No space before : ; ? ! as in French.
            self.assertIsNone(re.search(r"[ \u00a0][:;?!]", text), "pl #%d has a space before its mark: %s" % (id_, text))

    def test_german_quotes_and_punctuates_its_own_way(self):
        for id_, text in catalog("de").items():
            self.assertNotIn("'", text, "de #%d has a straight apostrophe: %s" % (id_, text))
            self.assertNotIn("...", text, "de #%d has three dots (…): %s" % (id_, text))
            # „…“, never English's "…" or Polish's „…”.
            self.assertNotIn("”", text, "de #%d closes a quote as Polish does (“): %s" % (id_, text))
            self.assertEqual(text.count("„"), text.count("“"), "de #%d: %s" % (id_, text))
            self.assertIsNone(re.search(r"[ \u00a0][:;?!]", text), "de #%d has a space before its mark: %s" % (id_, text))

    def test_turkish_quotes_and_punctuates_its_own_way(self):
        for id_, text in catalog("tr").items():
            self.assertNotIn("'", text, "tr #%d has a straight apostrophe (’): %s" % (id_, text))
            self.assertNotIn("...", text, "tr #%d has three dots (…): %s" % (id_, text))
            self.assertEqual(text.count("“"), text.count("”"), "tr #%d: %s" % (id_, text))
            self.assertIsNone(re.search(r"[ \u00a0][:;?!]", text), "tr #%d has a space before its mark: %s" % (id_, text))
            # A suffix follows a word's sounds, which a value's aren't known:
            # never one on a value ("%s’de"), the sentence says it another way.
            self.assertIsNone(re.search(r"(%[sd]|\})[’'-]?\w", text), "tr #%d has a suffix on a value: %s" % (id_, text))

    def test_japanese_quotes_and_punctuates_its_own_way(self):
        for id_, text in catalog("ja").items():
            # 「…」, never English's “…”; full-width marks after Japanese words.
            self.assertIsNone(re.search(r"[“”\"']", text), "ja #%d quotes as English does (「」): %s" % (id_, text))
            self.assertEqual(text.count("「"), text.count("」"), "ja #%d: %s" % (id_, text))
            self.assertNotIn("...", text, "ja #%d has three dots (…): %s" % (id_, text))
            self.assertIsNone(re.search(r"[^\x00-\x7f][.,:;?!]", text), "ja #%d has a half-width mark: %s" % (id_, text))
            self.assertIsNone(re.search(r"[ 　][、。：？]", text), "ja #%d has a space before its mark: %s" % (id_, text))

    def test_korean_quotes_and_punctuates_its_own_way(self):
        for id_, text in catalog("ko").items():
            self.assertNotIn("'", text, "ko #%d has a straight apostrophe: %s" % (id_, text))
            self.assertNotIn("...", text, "ko #%d has three dots (…): %s" % (id_, text))
            self.assertEqual(text.count("“"), text.count("”"), "ko #%d: %s" % (id_, text))
            self.assertIsNone(re.search(r"[ \u00a0][:;?!]", text), "ko #%d has a space before its mark: %s" % (id_, text))
            # A particle such as 은/는, 이/가 or 을/를 follows a word's last
            # sound, which a value's isn't known, and so does "to be"
            # (이라는/라는, 이고, 이나, 이에요/예요): never one right after a
            # value, the sentence says it another way ("%s 프로필을"). Every
            # app's check has this pattern, after its own values.
            particle = r"(%[sd]|\}|\[/B\])[”’]?(?:이|라는|라고|예요|(?:은|는|가|을|를|과|와|으로|로)(?![가-힣]))"
            self.assertIsNone(re.search(particle, text), "ko #%d has a particle on a value: %s" % (id_, text))

    def test_spanish_opens_its_questions_and_exclamations(self):
        for id_, text in catalog("es").items():
            self.assertNotIn("'", text, "es #%d has a straight apostrophe (’): %s" % (id_, text))
            self.assertNotIn("...", text, "es #%d has three dots (…): %s" % (id_, text))
            self.assertLessEqual(text.count("?"), text.count("¿"), "es #%d: %s" % (id_, text))
            self.assertLessEqual(text.count("!"), text.count("¡"), "es #%d: %s" % (id_, text))


class ParseTest(unittest.TestCase):
    def test_a_po_file_as_kodi_reads_it(self):
        text = "\n".join([
            "# A comment",
            'msgid ""',
            'msgstr ""',
            '"Language: fr_FR\\n"',
            "",
            "#. one",
            'msgctxt "#30001"',
            'msgid "Sign in to %s"',
            'msgstr "Se connecter à %s"',
            "",
            'msgctxt "#30002"',
            'msgid ""',
            '"Two "',
            '"lines"',
            'msgstr ""',
            '"Deux "',
            '"lignes \\"citées\\""',
            "",
            'msgctxt "#30003"',
            'msgid "Not written yet"',
            'msgstr ""',
        ])
        self.assertEqual(i18n.parse(text), {30001: "Se connecter à %s", 30002: 'Deux lignes "citées"'})
        self.assertEqual(i18n.parse(text, english=True), {30001: "Sign in to %s", 30002: "Two lines", 30003: "Not written yet"})

    def test_a_word_a_language_lacks_is_in_english(self):
        root = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, root)
        for language_, body in (("en", 'msgid "Hello"\nmsgstr ""\n'), ("fr", 'msgid "Hello"\nmsgstr ""\n')):
            folder = os.path.join(root, i18n.FOLDERS[language_])
            os.makedirs(folder)
            with open(os.path.join(folder, "strings.po"), "w", encoding="utf-8") as f:
                f.write('msgctxt "#30001"\n' + body)
        found = i18n.Words("fr", root)
        self.assertEqual(found.text(30001), "Hello")
        self.assertEqual(found.text(39999), "")
        self.assertEqual(i18n.Words("it", root).language, "en")


class PickTest(unittest.TestCase):
    """Which language the add-on shows: the account's, else the one chosen
    in its settings, else Kodi's, else the server's, else English, as the
    Samsung apps pick it (the shared fixture)."""

    @classmethod
    def setUpClass(cls):
        with open(FIXTURE, encoding="utf-8") as f:
            cls.fixture = json.load(f)

    def test_picks_the_language_as_the_samsung_apps_do(self):
        for case in self.fixture["pickLanguage"]:
            with self.subTest(case=case):
                self.assertEqual(i18n.pick(case["account"], case["server"], case["device"]), case["out"])

    def test_the_one_chosen_here_comes_after_the_accounts(self):
        for case in self.fixture["pickLanguageWithChoice"]:
            with self.subTest(case=case):
                self.assertEqual(i18n.pick(case["account"], case["server"], case["device"], case["choice"]), case["out"])

    def test_tags_match_by_their_language(self):
        self.assertEqual(i18n.supported("fr-CA"), "fr")
        self.assertEqual(i18n.supported("ES_mx"), "es")
        self.assertEqual(i18n.supported("en_US.UTF-8"), "en")
        self.assertEqual(i18n.supported("fr"), "fr")
        self.assertEqual(i18n.supported("zh-CN"), "zh-CN")
        self.assertEqual(i18n.supported("zh_TW"), "zh-TW")
        self.assertEqual(i18n.supported("zh-Hans"), "zh-CN")
        self.assertEqual(i18n.supported("zh_Hant"), "zh-TW")
        self.assertEqual(i18n.supported("zh-HK"), "zh-TW", "a region that writes traditional characters")
        self.assertEqual(i18n.supported("zh"), "zh-CN", "Chinese without a script or region")
        self.assertEqual(i18n.supported("pl"), "pl")
        self.assertEqual(i18n.supported("pl-PL"), "pl")
        self.assertEqual(i18n.supported("pl_PL"), "pl")
        self.assertEqual(i18n.supported("de"), "de")
        self.assertEqual(i18n.supported("de-AT"), "de")
        self.assertEqual(i18n.supported("de_CH"), "de")
        self.assertEqual(i18n.supported("tr"), "tr")
        self.assertEqual(i18n.supported("tr-TR"), "tr")
        self.assertEqual(i18n.supported("TR_cy"), "tr")
        self.assertEqual(i18n.supported("ja"), "ja")
        self.assertEqual(i18n.supported("ja-JP"), "ja")
        self.assertEqual(i18n.supported("JA_jp"), "ja")
        self.assertEqual(i18n.supported("ko"), "ko")
        self.assertEqual(i18n.supported("ko-KR"), "ko")
        self.assertEqual(i18n.supported("ko_KR.UTF-8"), "ko")
        self.assertEqual(i18n.supported("KO-kp"), "ko")
        self.assertIsNone(i18n.supported("it-IT"))
        self.assertIsNone(i18n.supported("auto"))
        self.assertIsNone(i18n.supported(""))
        self.assertIsNone(i18n.supported(None))


class FormsTest(unittest.TestCase):
    def test_plural_forms_as_cldr_has_them(self):
        self.assertEqual([i18n.plural_form("en", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other", "one", "other", "other", "other"])
        self.assertEqual([i18n.plural_form("fr", n) for n in (0, 1, 1.5, 2, 1_000_000, 2_000_000, 1_000_001)],
                         ["one", "one", "one", "other", "many", "many", "other"])
        self.assertEqual([i18n.plural_form("es", n) for n in (0, 1, 1.5, 2, 1_000_000, 1_000_001)],
                         ["other", "one", "other", "other", "many", "other"])
        self.assertEqual([i18n.plural_form("zh-CN", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other"] * 5)
        self.assertEqual([i18n.plural_form("zh-TW", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other"] * 5)
        self.assertEqual([i18n.plural_form("ja", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other"] * 5)
        self.assertEqual([i18n.plural_form("ko", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other"] * 5)
        self.assertEqual(
            [i18n.plural_form("pl", n) for n in (1, 2, 5, 12, 22, 25, 1.5)],
            ["one", "few", "many", "many", "few", "many", "other"],
        )
        self.assertEqual([i18n.plural_form("pl", n) for n in (0, 4, 14, 104, 112, 1_000_000)], ["many", "few", "many", "few", "many", "many"])
        self.assertEqual(i18n.plural_form("pl", 3.0), "few", "a whole number, though a float")
        self.assertEqual([i18n.plural_form("de", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other", "one", "other", "other", "other"])
        self.assertEqual([i18n.plural_form("tr", n) for n in (0, 1, 1.5, 2, 1_000_000)], ["other", "one", "other", "other", "other"])

    def test_numbers_as_each_language_writes_them(self):
        self.assertEqual(i18n.number(12345, "en"), "12,345")
        self.assertEqual(i18n.number(12345, "fr"), "12 345")
        self.assertEqual(i18n.number(1234, "fr"), "1 234")
        self.assertEqual(i18n.number(12345, "es"), "12.345")
        self.assertEqual(i18n.number(1234, "es"), "1234", "Spanish groups from five digits")
        self.assertEqual(i18n.decimal(7.43, 1, "en"), "7.4")
        self.assertEqual(i18n.decimal(7.43, 1, "fr"), "7,4")
        self.assertEqual(i18n.decimal(7.43, 1, "es"), "7,4")
        self.assertEqual(i18n.number(12345, "zh-CN"), "12,345", "Chinese groups with a comma")
        self.assertEqual(i18n.number(12345, "zh-TW"), "12,345")
        self.assertEqual(i18n.decimal(7.43, 1, "zh-CN"), "7.4", "Chinese writes a decimal point")
        self.assertEqual(i18n.decimal(7.43, 1, "zh-TW"), "7.4")
        self.assertEqual(i18n.number(1234, "pl"), "1234", "Polish groups from five digits")
        self.assertEqual(i18n.number(12345, "pl"), "12\u00a0345", "with a no-break space")
        self.assertEqual(i18n.number(1234567, "pl"), "1\u00a0234\u00a0567")
        self.assertEqual(i18n.decimal(7.43, 1, "pl"), "7,4")
        self.assertEqual(i18n.number(1234, "de"), "1.234", "German groups from four digits")
        self.assertEqual(i18n.number(1234567, "de"), "1.234.567")
        self.assertEqual(i18n.decimal(7.43, 1, "de"), "7,4")
        self.assertEqual(i18n.number(1234, "tr"), "1.234", "Turkish groups from four digits")
        self.assertEqual(i18n.number(1234567, "tr"), "1.234.567")
        self.assertEqual(i18n.decimal(7.43, 1, "tr"), "7,4")
        self.assertEqual(i18n.number(1234, "ja"), "1,234", "Japanese groups with a comma")
        self.assertEqual(i18n.number(1234567, "ja"), "1,234,567")
        self.assertEqual(i18n.decimal(7.43, 1, "ja"), "7.4", "and writes a decimal point")
        self.assertEqual(i18n.number(1234, "ko"), "1,234", "Korean groups with a comma from four digits")
        self.assertEqual(i18n.number(1234567, "ko"), "1,234,567")
        self.assertEqual(i18n.decimal(7.43, 1, "ko"), "7.4", "Korean writes a decimal point")

    def test_capitals_as_each_language_writes_them(self):
        self.assertEqual(i18n.upper("Yeni: Filmler", "tr"), "YENİ: FİLMLER", "Turkish's dotted İ")
        self.assertEqual(i18n.upper("En yüksek puanlı", "tr"), "EN YÜKSEK PUANLI", "and its dotless I")
        self.assertEqual(i18n.upper("New in Films", "en"), "NEW IN FILMS")
        self.assertEqual(i18n.upper("Neu in Filme", "de"), "NEU IN FILME")
        self.assertEqual(i18n.upper("Moviesの新着", "ja"), "MOVIESの新着", "Japanese has no capitals, a name may")


class Shown(unittest.TestCase):
    """The add-on in a language: Kodi's, the setting, the account's and the
    server's as the test sets them; English again after."""

    def setUp(self):
        self.profile = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.profile)
        xbmcaddon.settings["_profile"] = self.profile
        self.addCleanup(xbmcaddon.settings.pop, "_profile", None)
        self.addCleanup(xbmcaddon.settings.pop, "language", None)
        self.addCleanup(setattr, xbmc, "language", xbmc.language)
        self.addCleanup(setattr, xbmc, "region_code", xbmc.region_code)
        self.addCleanup(kodi.begin)
        kodi.begin()

    def show(self, account=None, choice=None, kodi_language="en", region="", server=None):
        kodi.heard_account({"language": account})
        kodi.heard_server({"language": server})
        xbmcaddon.settings["language"] = choice or "auto"
        xbmc.language = kodi_language
        xbmc.region_code = region
        kodi.forget_language()
        return kodi.language()


class LanguageTest(Shown):
    def test_the_order_the_add_on_follows(self):
        self.assertEqual(self.show(), "en")
        self.assertEqual(self.show(kodi_language="fr"), "fr", "Kodi's own")
        self.assertEqual(self.show(kodi_language="it", server="es"), "es", "Kodi in a language Pley doesn't have: the server's")
        self.assertEqual(self.show(kodi_language="it"), "en")
        self.assertEqual(self.show(choice="es", kodi_language="fr"), "es", "the setting before Kodi's")
        self.assertEqual(self.show(account="fr", choice="es"), "fr", "the account's before all")
        self.assertEqual(self.show(account="it", choice="es"), "es", "an account's Pley isn't in counts as none")
        self.assertEqual(kodi.remembered(kodi.ACCOUNT_LANGUAGE), "")

    def test_kodis_region_tells_the_two_chineses_apart(self):
        self.assertEqual(self.show(kodi_language="zh", region="CN"), "zh-CN", "Kodi's region")
        self.assertEqual(self.show(kodi_language="zh", region="TW"), "zh-TW", "Traditional by its region")
        self.assertEqual(self.show(kodi_language="zh", region="HK"), "zh-TW")
        self.assertEqual(self.show(kodi_language="zh"), "zh-CN", "without a region: Simplified")
        self.assertEqual(self.show(kodi_language="fr", region="CA"), "fr", "a region doesn't split French")

    def test_forgotten_on_another_thread_as_it_is_found(self):
        class Forgetful(dict):
            # Another thread's forget_language() right after each lookup keeps
            # what it found.
            def __setitem__(self, key, value):
                dict.__setitem__(self, key, value)
                self.pop(key, None)

        self.show(account="fr")
        with mock.patch.object(kodi, "_call", Forgetful()):
            self.assertEqual(kodi.language(), "fr")
            self.assertEqual(kodi.text("search"), kodi.text("search"))
            self.assertIsNotNone(kodi.addon())

    def test_signed_out_the_device_chooses(self):
        self.show(account="fr")
        kodi.heard_account(None)
        kodi.forget_language()
        self.assertEqual(kodi.language(), "en")

    def test_words_counts_and_numbers_in_the_language_shown(self):
        self.show(account="fr")
        self.assertEqual(kodi.text("sign_out"), "Se déconnecter")
        self.assertEqual(kodi.count("movies", 1), "1 film")
        self.assertEqual(kodi.count("movies", 0), "0 film", "French counts 0 as one")
        self.assertEqual(kodi.count("movies", 12345), "12 345 films")
        self.assertEqual(kodi.count("movies", 2_000_000), "2 000 000 de films")
        self.assertEqual(words.runtime(112 * 60_000), "1 h 52 min")
        self.assertEqual(words.time_left(30 * 60_000, 56 * 60_000), "Reste 26 min")
        self.assertEqual(words.date("2024-03-05"), "5 mars 2024")
        self.assertEqual(words.rating(7.43), "7,4")
        self.assertEqual(words.size(24_000_000_000), "22,4 Go")
        self.assertEqual(words.stars(3), "1½ étoile")
        self.assertEqual(words.episode_label(1, 3), "S1 · É3")
        self.assertEqual(words.seasons_label([0, 1, 2]), "Saisons 1–2 et épisodes spéciaux")
        self.show(account="es")
        self.assertEqual(kodi.count("movies", 0), "0 películas")
        self.assertEqual(kodi.count("movies", 1), "1 película")
        self.assertEqual(words.episode_label(1, 3), "T1 · E3")
        self.assertEqual(words.date("2024-03-05"), "5 mar 2024")
        self.show()
        self.assertEqual(kodi.count("movies", 0), "0 movies")
        self.assertEqual(words.date("2024-03-05"), "Mar 5, 2024")
        # A metadata source's nonsense is shown as it came, not raised.
        self.assertEqual(words.date("99999999999-01-01"), "99999999999-01-01")
        self.assertEqual(words.stars(1), "½ star")

    def test_polish_counts_with_its_four_forms(self):
        self.show(account="pl")
        self.assertEqual(kodi.text("sign_out"), "Wyloguj się")
        self.assertEqual(
            [kodi.count("movies", n) for n in (1, 2, 5, 12, 22, 25)],
            ["1 film", "2 filmy", "5 filmów", "12 filmów", "22 filmy", "25 filmów"],
        )
        self.assertEqual(kodi.count("movies", 12345), "12\u00a0345 filmów")
        self.assertEqual(kodi.count("artists", 3), "3 wykonawców", "people take the genitive with few too")
        self.assertEqual(kodi.counted("count_of_movies", 25) % ("12", "25"), "12 z 25 filmów")
        self.assertEqual([words.stars(v) for v in (1, 2, 3, 4, 10)], ["½ gwiazdki", "1 gwiazdka", "1½ gwiazdki", "2 gwiazdki", "5 gwiazdek"])
        self.assertEqual(words.date("2026-05-13"), "13 maja 2026")
        self.assertEqual(words.day("2026-10-30", 0), "30 października 2026")
        self.assertEqual(words.runtime(112 * 60_000), "1 h 52 min")
        self.assertEqual(words.time_left(30 * 60_000, 56 * 60_000), "Zostało 26 min")
        self.assertEqual(words.rating(7.43), "7,4")
        self.assertEqual(words.size(24_000_000_000), "22,4 GB")
        self.assertEqual(words.episode_label(1, 3), "S1 · O3")
        self.assertEqual(words.seasons_label([0, 1, 2]), "Sezony 1–2 i odcinki specjalne")
        now = 1_800_000_000
        self.assertEqual([words.relative(now + h * 3600, now) for h in (1, 2, 5)], ["za 1 godzinę", "za 2 godziny", "za 5 godzin"])
        self.assertEqual(words.relative(now - 3 * words.DAY, now), "3 dni temu")

    def test_german_counts_as_english_does_and_writes_its_own_dates_and_numbers(self):
        self.show(account="de")
        self.assertEqual(kodi.text("sign_out"), "Abmelden")
        self.assertEqual([kodi.count("movies", n) for n in (0, 1, 2)], ["0 Filme", "1 Film", "2 Filme"])
        self.assertEqual(kodi.count("movies", 12345), "12.345 Filme")
        self.assertEqual([words.stars(v) for v in (1, 2, 3, 10)], ["½ Stern", "1 Stern", "1½ Sterne", "5 Sterne"])
        self.assertEqual(words.date("2026-05-13"), "13. Mai 2026")
        self.assertEqual(words.rating(7.43), "7,4")
        self.assertEqual(words.size(24_000_000_000), "22,4 GB")
        self.assertEqual(words.episode_label(1, 3), "S1 · F3")
        self.assertEqual(words.runtime(112 * 60_000), "1 Std. 52 Min.")

    def test_turkish_counts_as_english_does_and_writes_its_own_dates_and_numbers(self):
        self.show(account="tr")
        self.assertEqual(kodi.text("sign_out"), "Oturumu kapat")
        # A noun after a number stays singular: one and other are the same.
        self.assertEqual([kodi.count("movies", n) for n in (0, 1, 2)], ["0 film", "1 film", "2 film"])
        self.assertEqual(kodi.count("movies", 12345), "12.345 film")
        self.assertEqual(kodi.counted("count_of_movies", 25) % ("12", "25"), "12/25 film")
        self.assertEqual([words.stars(v) for v in (1, 2, 3, 10)], ["½ yıldız", "1 yıldız", "1½ yıldız", "5 yıldız"])
        self.assertEqual(words.date("2026-05-13"), "13 May 2026")
        self.assertEqual(words.date("2026-08-30"), "30 Ağu 2026")
        self.assertEqual(words.rating(7.43), "7,4")
        self.assertEqual(words.size(24_000_000_000), "22,4 GB")
        self.assertEqual(words.episode_label(1, 3), "S1 · B3")
        self.assertEqual(words.runtime(112 * 60_000), "1 sa 52 dk")
        self.assertEqual(words.seasons_label([0, 1, 2]), "Sezon 1–2 ve özel bölümler")
        now = 1_800_000_000
        self.assertEqual([words.relative(now + h * 3600, now) for h in (1, 5)], ["1 saat sonra", "5 saat sonra"])
        self.assertEqual(words.relative(now - 3 * words.DAY, now), "3 gün önce")

    def test_japanese_has_one_form_and_writes_its_own_dates_and_numbers(self):
        self.show(account="ja")
        self.assertEqual(kodi.text("sign_out"), "サインアウト")
        # One form: a counter follows the number, whatever it is.
        self.assertEqual([kodi.count("movies", n) for n in (0, 1, 2)], ["0本の映画", "1本の映画", "2本の映画"])
        self.assertEqual(kodi.count("episodes", 1), "1話")
        self.assertEqual(kodi.count("movies", 12345), "12,345本の映画")
        self.assertEqual(kodi.counted("count_of_movies", 25) % ("12", "25"), "12/25本")
        self.assertEqual([words.stars(v) for v in (1, 2, 3, 10)], ["星½", "星1", "星1½", "星5"])
        self.assertEqual(words.date("2026-05-13"), "2026年5月13日")
        self.assertEqual(words.rating(7.43), "7.4")
        self.assertEqual(words.size(24_000_000_000), "22.4 GB")
        self.assertEqual(words.episode_label(1, 3), "S1 · E3")
        self.assertEqual(words.runtime(112 * 60_000), "1時間52分")
        self.assertEqual(words.runtime(45 * 60_000), "45分")
        self.assertEqual(words.time_left(30 * 60_000, 56 * 60_000), "残り26分")
        self.assertEqual(words.seasons_label([0, 1, 2]), "シーズン1–2と特別編")
        now = 1_800_000_000
        self.assertEqual([words.relative(now + h * 3600, now) for h in (1, 5)], ["1時間後", "5時間後"])
        self.assertEqual(words.relative(now - 3 * words.DAY, now), "3日前")
        label = window.featured_label({"item": {"library_id": 1}}, [{"id": 1, "name": "映画"}])
        self.assertEqual(kodi.upper(label), "映画の新着")

    def test_korean_counts_with_one_form_and_writes_its_own_dates_and_numbers(self):
        self.show(account="ko")
        self.assertEqual(kodi.text("sign_out"), "로그아웃")
        # One form: the counter follows the number, whatever it is.
        self.assertEqual([kodi.count("movies", n) for n in (0, 1, 2)], ["영화 0편", "영화 1편", "영화 2편"])
        self.assertEqual(kodi.count("movies", 12345), "영화 12,345편")
        self.assertEqual(kodi.count("tracks", 3), "3곡")
        self.assertEqual(kodi.counted("count_of_movies", 25) % ("12", "25"), "영화 12/25편")
        self.assertEqual([words.stars(v) for v in (1, 2, 3, 10)], ["별 ½개", "별 1개", "별 1½개", "별 5개"])
        self.assertEqual(words.date("2026-05-13"), "2026년 5월 13일")
        self.assertEqual(words.rating(7.43), "7.4")
        self.assertEqual(words.size(24_000_000_000), "22.4 GB")
        self.assertEqual(words.episode_label(1, 3), "S1 · E3")
        self.assertEqual(words.runtime(112 * 60_000), "1시간 52분")
        self.assertEqual(words.time_left(30 * 60_000, 56 * 60_000), "26분 남음")
        self.assertEqual(words.seasons_label([0, 1, 2]), "시즌 1–2 및 스페셜")
        now = 1_800_000_000
        self.assertEqual([words.relative(now + h * 3600, now) for h in (1, 5)], ["1시간 후", "5시간 후"])
        self.assertEqual(words.relative(now - 3 * words.DAY, now), "3일 전")

    def test_seasons_ready_keep_the_title_in_its_quotes(self):
        # The seasons are filled in first, then the title: a language can't
        # swap them, so the title's quotes always hold the second value.
        for id_ in (30513, 30514):
            for language_ in i18n.FOLDERS:
                text = catalog(language_).get(id_)
                if text:
                    self.assertRegex(text, r"^[^%]*%s.*[“„«「]\s?%s\s?[”“»」]", "%s #%d: %s" % (language_, id_, text))
        event = {"title": "Driftline", "kind": "show", "seasons": [2], "complete": False}
        for account, said in [
            ("zh-CN", "第 2 季可以观看了：“Driftline”。"),
            ("zh-TW", "第 2 季可以觀看了：「Driftline」。"),
            ("ko", "시즌 2 시청 가능: “Driftline”"),
        ]:
            self.show(account=account)
            self.assertEqual(requests.ready(event, kodi.text), said)

    def test_turkish_capitals_keep_the_dotted_i(self):
        self.show(account="tr")
        label = window.featured_label({"item": {"library_id": 1}}, [{"id": 1, "name": "Filmler"}])
        self.assertEqual(kodi.upper(label), "YENİ: FİLMLER")
        self.assertEqual(profiles.sentence("istek bulunamadı"), "İstek bulunamadı.")
        self.show(account="en")
        self.assertEqual(kodi.upper("New in films"), "NEW IN FILMS")
        self.assertEqual(profiles.sentence("item not found"), "Item not found.")

    def test_a_sentence_ends_with_the_full_stop_of_its_script(self):
        self.assertEqual(profiles.sentence("作品が見つかりません"), "作品が見つかりません。")
        self.assertEqual(profiles.sentence("找不到项目"), "找不到项目。")
        self.assertEqual(profiles.sentence("作品が見つかりません。"), "作品が見つかりません。")
        # Korean ends with a dot, as English does.
        self.assertEqual(profiles.sentence("항목을 찾을 수 없습니다"), "항목을 찾을 수 없습니다.")

    def test_sentences_follow_chinese_and_japanese_full_stops_with_no_space(self):
        self.assertEqual(
            profiles.sentences("リクエストは拒否されました。", "12日後にもう一度リクエストできます。"),
            "リクエストは拒否されました。12日後にもう一度リクエストできます。",
        )
        self.assertEqual(profiles.sentences("请求已关闭！", None, "", "稍后再试。"), "请求已关闭！稍后再试。")
        self.assertEqual(profiles.sentences("Declined.", "You can ask again in 12 days."), "Declined. You can ask again in 12 days.")
        # A server's English message keeps its space before Japanese words.
        self.assertEqual(profiles.sentences("Disk full.", "後でもう一度お試しください。"), "Disk full. 後でもう一度お試しください。")
        self.assertEqual(profiles.sentences(), "")

    def test_the_windows_words_change_with_it(self):
        self.addCleanup(xbmcgui.Window.properties.clear)
        xbmcgui.Window.properties.clear()
        self.show()
        told = "NotifyAll(%s,%s)" % (kodi.ADDON_ID, kodi.LANGUAGE_CHANGED)
        before = len(xbmc.builtins)
        self.assertTrue(kodi.follow_language())
        self.assertEqual(xbmcgui.Window.properties["pley.word.30003"], "Search")
        self.assertEqual(xbmcgui.Window.properties[kodi.SHOWN_LANGUAGE], "en")
        self.assertEqual(set(k for k in xbmcgui.Window.properties if k.startswith("pley.word.")), {"pley.word.%d" % i for i in L.WORDS})
        # The first time says nothing: no part of the add-on drew words yet.
        self.assertNotIn(told, xbmc.builtins[before:])
        self.assertFalse(kodi.follow_language(), "the same language")
        kodi.heard_account({"language": "es"})
        self.assertTrue(kodi.follow_language())
        self.assertEqual(xbmcgui.Window.properties["pley.word.30003"], "Buscar")
        self.assertIn(told, xbmc.builtins[before:])

    def test_the_service_draws_the_windows_words_again_as_it_starts(self):
        # Kodi still running, the add-on updated: Home's properties hold the
        # version before's words, in the language shown now.
        self.addCleanup(xbmcgui.Window.properties.clear)
        xbmcgui.Window.properties.clear()
        self.show()
        xbmcgui.Window.properties[kodi.SHOWN_LANGUAGE] = "en"
        xbmcgui.Window.properties["pley.word.30003"] = "Look for"
        kodi.show_language_at_start()
        self.assertEqual(xbmcgui.Window.properties["pley.word.30003"], "Search")
        self.assertEqual(set(k for k in xbmcgui.Window.properties if k.startswith("pley.word.")), {"pley.word.%d" % i for i in L.WORDS})

    def test_requests_say_the_language_shown(self):
        self.show(account="fr")
        server = support.FakeServer(lambda request: support.answer(200, {}))
        self.addCleanup(server.close)
        api.Client(server.url, "pleyKodi/test").get("/api/hubs/home")
        self.assertEqual(server.requests[0].headers.get("accept-language"), "fr")

    def test_times_and_dates_follow_kodis_region_in_every_language(self):
        self.addCleanup(xbmc.region.update, dict(xbmc.region))
        self.addCleanup(xbmc.region.clear)
        at = time.mktime((2026, 12, 5, 21, 5, 0, 0, 0, -1))
        xbmc.region.update({"time": "%I:%M:%S %p", "meridiem": "AM/PM"})
        for language in ("en", "fr", "zh-CN", "pl", "tr", "ja", "ko"):
            self.show(kodi_language="en", choice=language)
            self.assertEqual(livetv.clock(at), "9:05 PM", language)
        xbmc.region["time"] = "%H:%M:%S"
        self.show(kodi_language="de", choice="en")
        self.assertEqual(livetv.clock(at), "21:05", "Kodi in German, the add-on in English: Kodi's clock")
        xbmc.region.update({"dateshort": "%d.%m.%Y", "datelong": "%A, %d. %B %Y"})
        self.show(choice="en")
        self.assertEqual(words.date("2026-12-05"), "5 Dec 2026", "English in the long date's order, never numbers")
        self.assertEqual(words.day("2026-12-05", at), "5 Dec")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "Wed 9 Dec")
        xbmc.region.update({"dateshort": "%m/%d/%Y", "datelong": "%A, %B %d, %Y"})
        self.assertEqual(words.date("2026-12-05"), "Dec 5, 2026")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "Wed, Dec 9")
        self.show(choice="fr")
        self.assertEqual(words.date("2026-12-05"), "5 déc. 2026", "French's own way, whatever the region")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "mer. 9 déc.")
        self.show(choice="pl")
        self.assertEqual(words.date("2026-12-05"), "5 grudnia 2026")
        self.show(choice="de")
        self.assertEqual(words.date("2026-12-05"), "5. Dez. 2026", "German's own way, in a region that puts the month first")
        self.assertEqual(words.day("2026-12-05", at), "5. Dez.")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "Mi., 9. Dez.")
        self.show(choice="tr")
        self.assertEqual(words.date("2026-12-05"), "5 Ara 2026", "Turkish's own way, in a region that puts the month first")
        self.assertEqual(words.day("2026-12-05", at), "5 Ara")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "9 Ara Çar")
        self.show(choice="ja")
        self.assertEqual(words.date("2026-12-05"), "2026年12月5日", "Japanese's own way: year, month, day")
        self.assertEqual(words.day("2026-12-05", at), "12月5日")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "12月9日(水)")
        self.show(choice="ko")
        self.assertEqual(words.date("2026-12-05"), "2026년 12월 5일", "Korean's own way, year first, whatever the region")
        self.assertEqual(words.day("2026-12-05", at), "12월 5일")
        self.assertEqual(livetv.day(time.mktime((2026, 12, 9, 12, 0, 0, 0, 0, -1)), at), "12월 9일 (수)")
        xbmc.region["time"] = "%H:%M:%S"
        self.assertEqual(livetv.clock(at), "21:05")


class ProfileLanguageTest(Shown):
    """Profile language: the profile's own, on all its devices."""

    class Client:
        def __init__(self, error=None):
            self.puts = []
            self.error = error

        def put(self, path, body):
            self.puts.append((path, body))
            if self.error:
                raise self.error
            return {"id": 1, "name": "Ann", "language": body["language"]}

    def choose(self, client, picked, me=None):
        asked, said = [], []

        def select(heading, labels, preselect):
            asked.append((heading, labels, preselect))
            return picked

        found = language.choose(client, me or {"id": 1, "language": None}, select, lambda words_, error: said.append((words_, error)))
        return found, asked, said

    def test_automatic_says_what_it_is_here_then_each_language_in_itself(self):
        self.show(kodi_language="fr")
        self.assertEqual(
            [label for _, label in language.choices()],
            ["Automatique (Français)", "English", "Français", "Español", "Deutsch", "Polski", "Türkçe", "简体中文", "繁體中文",
             "日本語", "한국어"],
        )

    def test_a_choice_is_saved_and_shown(self):
        self.show()
        xbmcgui.Window.properties[kodi.SHOWN_LANGUAGE] = "en"
        self.addCleanup(xbmcgui.Window.properties.clear)
        client = self.Client()
        found, asked, _ = self.choose(client, 2)
        self.assertEqual(asked[0][0], "Profile language")
        self.assertEqual(asked[0][2], 0, "Automatic is the profile's now")
        self.assertEqual(client.puts, [("/api/me/language", {"language": "fr"})])
        self.assertEqual(found["language"], "fr")
        self.assertEqual(kodi.language(), "fr")
        self.assertEqual(kodi.text("settings"), "Paramètres")
        # Automatic again: null, the server's.
        found, asked, _ = self.choose(client, 0, me=found)
        self.assertEqual(asked[0][2], 2)
        self.assertEqual(client.puts[-1], ("/api/me/language", {"language": None}))
        self.assertEqual(kodi.language(), "en")

    def test_the_chinese_choices_can_be_picked(self):
        self.show()
        self.assertEqual([value for value, _ in language.choices()][7:9], ["zh-CN", "zh-TW"])
        client = self.Client()
        found, asked, _ = self.choose(client, 8)
        self.assertEqual(asked[0][2], 0)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "zh-TW"})])
        self.assertEqual(found["language"], "zh-TW")
        self.assertEqual(kodi.language(), "zh-TW")

    def test_german_and_polish_come_after_spanish_and_can_be_picked(self):
        self.show()
        self.assertEqual(language.choices()[4:6], [("de", "Deutsch"), ("pl", "Polski")])
        client = self.Client()
        found, _, _ = self.choose(client, 5)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "pl"})])
        self.assertEqual(found["language"], "pl")
        self.assertEqual(kodi.language(), "pl")
        self.assertEqual(kodi.text("settings"), "Ustawienia")
        self.assertEqual(self.show(kodi_language="pl", region="PL"), "pl", "Kodi in Polish")
        client = self.Client()
        found, _, _ = self.choose(client, 4)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "de"})])
        self.assertEqual(kodi.language(), "de")
        self.assertEqual(self.show(kodi_language="de", region="AT"), "de", "Kodi in German")

    def test_turkish_comes_after_polish_and_can_be_picked(self):
        self.show()
        self.assertEqual(language.choices()[6], ("tr", "Türkçe"))
        client = self.Client()
        found, _, _ = self.choose(client, 6)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "tr"})])
        self.assertEqual(found["language"], "tr")
        self.assertEqual(kodi.language(), "tr")
        self.assertEqual(kodi.text("settings"), "Ayarlar")
        self.assertEqual(self.show(kodi_language="tr", region="TR"), "tr", "Kodi in Turkish")

    def test_japanese_comes_after_chinese_and_can_be_picked(self):
        self.show()
        self.assertEqual(language.choices()[9], ("ja", "日本語"))
        client = self.Client()
        found, _, _ = self.choose(client, 9)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "ja"})])
        self.assertEqual(found["language"], "ja")
        self.assertEqual(kodi.language(), "ja")
        self.assertEqual(kodi.text("settings"), "設定")
        self.assertEqual(self.show(kodi_language="ja", region="JP"), "ja", "Kodi in Japanese")

    def test_korean_comes_after_japanese_and_can_be_picked(self):
        self.show()
        self.assertEqual(language.choices()[-1], ("ko", "한국어"))
        self.assertEqual(language.choices()[10], ("ko", "한국어"))
        self.assertEqual(len(language.choices()), 11, "the last")
        client = self.Client()
        found, _, _ = self.choose(client, 10)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "ko"})])
        self.assertEqual(found["language"], "ko")
        self.assertEqual(kodi.language(), "ko")
        self.assertEqual(kodi.text("settings"), "설정")
        self.assertEqual(self.show(kodi_language="ko", region="KR"), "ko", "Kodi in Korean")
        self.assertEqual(self.show(kodi_language="ko"), "ko", "Kodi in Korean, no region")

    def test_the_one_in_force_changes_nothing(self):
        client = self.Client()
        self.assertIsNone(self.choose(client, 1, me={"language": "en"})[0])
        self.assertIsNone(self.choose(client, -1)[0])
        self.assertEqual(client.puts, [])

    def test_on_a_pley_from_before_languages_the_choice_is_this_devices(self):
        # Its GET /api/server names no language, and it keeps no account's.
        self.show(kodi_language="fr")
        kodi.heard_server({"id": "s", "name": "Old"})
        self.assertFalse(kodi.keeps_account_language())
        client = self.Client(api.ApiError(404, "not_found", "no"))
        self.assertEqual([label for _, label in language.choices(on_device=True)][0], "Automatique (Français)")
        found, asked, said = self.choose(client, 3)
        self.assertEqual(asked[0][2], 0, "this device's Automatic")
        self.assertEqual(client.puts, [], "nothing asked of the server")
        self.assertEqual(said, [])
        self.assertIsNotNone(found)
        self.assertEqual(xbmcaddon.settings["language"], "es", "kept on this device")
        self.assertEqual(kodi.language(), "es", "shown at once")
        # The one kept is the one in force; Automatic forgets it.
        _, asked, _ = self.choose(client, 0)
        self.assertEqual(asked[0][2], 3)
        self.assertEqual(xbmcaddon.settings["language"], "auto")
        self.assertEqual(kodi.language(), "fr")
        # A server with languages again: the account's.
        kodi.heard_server({"id": "s", "language": "en"})
        self.assertTrue(kodi.keeps_account_language())

    def test_a_choice_answered_404_is_this_devices(self):
        # The server named a language, yet keeps no account's.
        self.show()
        client = self.Client(api.ApiError(404, "not_found", "no"))
        found, _, said = self.choose(client, 2)
        self.assertEqual(client.puts, [("/api/me/language", {"language": "fr"})])
        self.assertEqual(said, [], "no error: the choice holds")
        self.assertIsNotNone(found)
        self.assertEqual(xbmcaddon.settings["language"], "fr")
        self.assertEqual(kodi.language(), "fr")
        self.assertFalse(kodi.keeps_account_language())
        # The next choice stays on this device.
        self.choose(client, 3)
        self.assertEqual(len(client.puts), 1)
        self.assertEqual(kodi.language(), "es")

    def test_a_404_holds_until_another_server_answers(self):
        # The stream opening again asks GET /api/server again: the same
        # server still keeps no account's language, and Automatic forgets
        # this device's choice.
        self.show()
        kodi.heard_server({"id": "s", "version": "0.2.0", "language": "en"})
        client = self.Client(api.ApiError(404, "not_found", "no"))
        self.choose(client, 2)
        self.assertEqual(kodi.language(), "fr")
        kodi.heard_server({"id": "s", "version": "0.2.0", "language": "en"})
        self.assertFalse(kodi.keeps_account_language())
        _, asked, _ = self.choose(client, 0)
        self.assertEqual(asked[0][2], 2, "this device's choice, checked")
        self.assertEqual(len(client.puts), 1, "nothing asked of the server")
        self.assertEqual(xbmcaddon.settings["language"], "auto")
        self.assertEqual(kodi.language(), "en")
        # The server updated, or another one: it is asked again.
        kodi.heard_server({"id": "s", "version": "0.3.0", "language": "en"})
        self.assertTrue(kodi.keeps_account_language())

    def test_a_later_pley_in_a_language_the_add_on_hasnt_keeps_the_accounts(self):
        self.show()
        kodi.heard_server({"id": "s", "version": "0.4.0", "language": "it"})
        self.assertTrue(kodi.keeps_account_language())
        kodi.heard_server({"id": "s", "version": "0.4.0"})
        self.assertFalse(kodi.keeps_account_language(), "one that names none")

    def test_a_choice_answered_405_is_this_devices_too(self):
        self.show()
        client = self.Client(api.ApiError(405, "method_not_allowed", "no"))
        found, _, said = self.choose(client, 2)
        self.assertEqual(said, [], "no error: the choice holds")
        self.assertIsNotNone(found)
        self.assertEqual(xbmcaddon.settings["language"], "fr")
        self.assertEqual(kodi.language(), "fr")
        self.assertFalse(kodi.keeps_account_language())

    def test_a_403_is_said_and_isnt_an_older_server(self):
        self.show()
        found, _, said = self.choose(self.Client(api.ApiError(403, "forbidden", "not allowed")), 2)
        self.assertIsNone(found)
        self.assertEqual(said, [(kodi.text("server_error") % "not allowed", True)])
        self.assertEqual(kodi.language(), "en")
        self.assertTrue(kodi.keeps_account_language())

    def test_another_refusal_is_said_and_changes_nothing(self):
        self.show()
        found, _, said = self.choose(self.Client(api.ApiError(500, "internal", "it broke")), 2)
        self.assertIsNone(found)
        self.assertEqual(said, [(kodi.text("server_error") % "it broke", True)])
        self.assertEqual(kodi.language(), "en")
        self.assertTrue(kodi.keeps_account_language())

    def test_the_service_hears_the_accounts_and_the_servers(self):
        answers = {"/api/auth/me": {"id": 1, "language": None}, "/api/server": {"id": "s", "language": "es"}}

        class Response:
            def __init__(self, body):
                self.status, self.body = 200, body

            def json(self):
                return self.body

        self.show(kodi_language="it")
        language.hear(lambda method, path: Response(answers[path]))
        self.assertEqual(kodi.language(), "es", "Kodi in Italian: the server's")
        answers["/api/auth/me"]["language"] = "fr"
        language.hear(lambda method, path: Response(answers[path]))
        self.assertEqual(kodi.language(), "fr")
        # Out of reach: what was heard stays.
        language.hear(lambda method, path: None)
        self.assertEqual(kodi.language(), "fr")


if __name__ == "__main__":
    unittest.main()
