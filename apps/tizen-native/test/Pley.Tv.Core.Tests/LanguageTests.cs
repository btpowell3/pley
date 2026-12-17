using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Auth;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>Which language the app shows: the web Samsung app's answers (packages/tv/test/fixtures/language.json).</summary>
public class LanguageFixtureTests
{
    public static IEnumerable<object[]> PickCases() =>
        Fixtures.Load("language").GetProperty("pickLanguage").EnumerateArray().Select(c => new object[] { c.GetRawText() });

    [Theory]
    [MemberData(nameof(PickCases))]
    public void Picks_the_language_as_the_web_Samsung_app_does(string json)
    {
        var c = JsonDocument.Parse(json).RootElement;
        string? Text(string name) => c.GetProperty(name).ValueKind == JsonValueKind.String ? c.GetProperty(name).GetString() : null;
        var device = c.GetProperty("device").EnumerateArray().Select(d => d.GetString()!).ToList();
        Assert.Equal(c.GetProperty("out").GetString(), Languages.Pick(Text("account"), Text("server"), device));
    }

    public static IEnumerable<object[]> ChoiceCases() =>
        Fixtures.Load("language").GetProperty("pickLanguageWithChoice").EnumerateArray().Select(c => new object[] { c.GetRawText() });

    [Theory]
    [MemberData(nameof(ChoiceCases))]
    public void The_one_picked_on_the_TV_comes_after_the_accounts_as_the_web_Samsung_app_has_it(string json)
    {
        var c = JsonDocument.Parse(json).RootElement;
        string? Text(string name) => c.GetProperty(name).ValueKind == JsonValueKind.String ? c.GetProperty(name).GetString() : null;
        var device = c.GetProperty("device").EnumerateArray().Select(d => d.GetString()!).ToList();
        Assert.Equal(c.GetProperty("out").GetString(), Languages.Pick(Text("account"), Text("server"), device, Text("choice")));
    }

    [Fact]
    public void Tags_match_by_their_language()
    {
        Assert.Equal("fr", Languages.Supported("fr-CA"));
        Assert.Equal("es", Languages.Supported("ES_mx"));
        Assert.Equal("en", Languages.Supported("en_US.UTF-8"));
        Assert.Equal("zh-CN", Languages.Supported("zh-CN"));
        Assert.Equal("zh-TW", Languages.Supported("zh_TW"));
        Assert.Equal("zh-CN", Languages.Supported("zh-Hans"));
        Assert.Equal("zh-TW", Languages.Supported("zh_Hant"));
        Assert.Equal("zh-TW", Languages.Supported("zh-HK"));
        Assert.Equal("zh-TW", Languages.Supported("zh_TW.UTF-8"));
        Assert.Equal("zh-CN", Languages.Supported("zh"));
        Assert.Equal("pl", Languages.Supported("pl"));
        Assert.Equal("pl", Languages.Supported("pl-PL"));
        Assert.Equal("pl", Languages.Supported("pl_PL.UTF-8"));
        Assert.Equal("de", Languages.Supported("de"));
        Assert.Equal("de", Languages.Supported("de-AT"));
        Assert.Equal("de", Languages.Supported("de_DE.UTF-8"));
        Assert.Equal("tr", Languages.Supported("tr"));
        Assert.Equal("tr", Languages.Supported("TR-tr"));
        Assert.Equal("tr", Languages.Supported("tr_TR.UTF-8"));
        Assert.Equal("ja", Languages.Supported("ja"));
        Assert.Equal("ja", Languages.Supported("JA-jp"));
        Assert.Equal("ja", Languages.Supported("ja_JP.UTF-8"));
        Assert.Equal("ko", Languages.Supported("ko"));
        Assert.Equal("ko", Languages.Supported("KO-kr"));
        Assert.Equal("ko", Languages.Supported("ko_KR.UTF-8"));
        Assert.Equal("ko", Languages.Supported("ko-Kore-KR"));
        Assert.Null(Languages.Supported("it-IT"));
        Assert.Null(Languages.Supported(""));
        Assert.Null(Languages.Supported(null));
    }
}

/// <summary>
/// The catalogs (Locales/&lt;language&gt;/&lt;area&gt;.json): each language has English's words, every
/// plural form it counts in and the same values, as the web app's i18n test asks of its own.
/// </summary>
public class CatalogTests
{
    static readonly Regex PluralSuffix = new Regex("_(zero|one|two|few|many|other)$", RegexOptions.CultureInvariant);
    static readonly Regex Value = new Regex(@"\{\{\s*([^,}\s]+)[^}]*\}\}", RegexOptions.CultureInvariant);

    static Dictionary<string, Dictionary<string, string>> Areas(string language) =>
        Strings.Sources(language).ToDictionary(s => s.Area, s => Strings.Flatten(s.Area, s.Json));

    /// <summary>The words' <c>{{values}}</c>, sorted; a form for one may leave the count out ("un film").</summary>
    static string Values(string key, string text) => string.Join(", ", Value.Matches(text).Cast<Match>().Select(m => m.Groups[1].Value)
        .Where(v => !(v == "count" && key.EndsWith("_one", StringComparison.Ordinal))).OrderBy(v => v, StringComparer.Ordinal));

    public static IEnumerable<object[]> Others() => Languages.All.Where(l => l != Languages.English).Select(l => new object[] { l });

    [Fact]
    public void Every_language_has_the_same_areas()
    {
        var english = Areas("en").Keys.OrderBy(a => a, StringComparer.Ordinal).ToList();
        Assert.Contains("common", english);
        Assert.Contains("signin", english);
        Assert.Contains("settings", english);
        // An area's name is the first part of its keys: a dot in it would split it.
        Assert.All(english, area => Assert.Matches("^[a-z][a-zA-Z0-9]*$", area));
        foreach (var language in Languages.All) Assert.Equal(english, Areas(language).Keys.OrderBy(a => a, StringComparer.Ordinal));
    }

    [Theory]
    [MemberData(nameof(Others))]
    public void A_language_has_Englishs_words_with_every_plural_form_and_the_same_values(string language)
    {
        var areas = Areas(language);
        foreach (var (area, english) in Areas("en"))
        {
            var words = areas[area];
            var expected = new SortedSet<string>(StringComparer.Ordinal);
            foreach (var key in english.Keys)
            {
                if (!PluralSuffix.IsMatch(key)) expected.Add(key);
                else foreach (var form in Strings.PluralForms(language)) expected.Add(PluralSuffix.Replace(key, "_" + form));
            }
            Assert.Equal(expected, words.Keys.OrderBy(k => k, StringComparer.Ordinal));
            foreach (var (key, text) in words)
            {
                Assert.False(string.IsNullOrWhiteSpace(text), $"{language}:{key} is empty");
                var source = english.TryGetValue(key, out var same) ? same : english[PluralSuffix.Replace(key, "_other")];
                Assert.Equal($"{key}: {Values(key, source)}", $"{key}: {Values(key, text)}");
            }
        }
    }

    [Fact]
    public void English_counts_with_one_and_other_together()
    {
        foreach (var english in Areas("en").Values)
            foreach (var key in english.Keys.Where(k => PluralSuffix.IsMatch(k)))
            {
                var stem = PluralSuffix.Replace(key, "");
                Assert.True(english.ContainsKey(stem + "_one") && english.ContainsKey(stem + "_other"), $"{stem} needs _one and _other");
            }
    }

    [Fact]
    public void Every_key_the_code_names_is_in_English()
    {
        // Strings.T("area.key"…) and Strings.Count("area.key", …), as written in Core's and the app's sources.
        var named = new Regex(@"Strings\.(T|Count)\(\s*""([^""]+)""", RegexOptions.CultureInvariant);
        var english = Strings.Of(Languages.English);
        var missing = new List<string>();
        var found = 0;
        foreach (var folder in new[] { "core", "app" })
            foreach (var file in System.IO.Directory.EnumerateFiles(System.IO.Path.Combine(AppContext.BaseDirectory, folder), "*.cs", System.IO.SearchOption.AllDirectories))
                foreach (Match m in named.Matches(System.IO.File.ReadAllText(file)))
                {
                    found++;
                    var key = m.Groups[2].Value;
                    var known = m.Groups[1].Value == "Count" ? english.ContainsKey(key + "_one") && english.ContainsKey(key + "_other") : english.ContainsKey(key);
                    if (!known) missing.Add($"{System.IO.Path.GetFileName(file)}: {key}");
                }
        Assert.True(found > 50, "the sources weren't found");
        Assert.Empty(missing);
    }

    [Fact]
    public void A_catalog_holds_words_only()
    {
        foreach (var language in Languages.All)
            foreach (var (area, json) in Strings.Sources(language))
            {
                void Check(JsonElement e, string at)
                {
                    if (e.ValueKind == JsonValueKind.Object)
                        foreach (var p in e.EnumerateObject()) Check(p.Value, at + "." + p.Name);
                    else Assert.True(e.ValueKind == JsonValueKind.String, $"{language}/{area}.json: {at} isn't words");
                }
                Check(JsonDocument.Parse(json).RootElement, area);
            }
    }

    [Fact]
    public void French_has_no_break_spaces_before_its_tall_marks_and_curly_apostrophes()
    {
        foreach (var (key, text) in Areas("fr").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains('\''), $"fr:{key} has a straight apostrophe (’): {text}");
            Assert.False(text.Contains("..."), $"fr:{key} has three dots (…): {text}");
            // A no-break space (U+00A0) before : ; ? ! » and after «, never an ordinary one or none.
            Assert.False(Regex.IsMatch(text, @" [:;?!»]|« "), $"fr:{key} has an ordinary space where a no-break one goes: {text}");
            Assert.False(Regex.IsMatch(text, @"[\w}][;?!»]|[\w}]:(\s|$)|«[\w{]"), $"fr:{key} needs a no-break space: {text}");
        }
    }

    [Fact]
    public void Spanish_opens_its_questions_and_exclamations_and_has_curly_apostrophes()
    {
        foreach (var (key, text) in Areas("es").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains('\''), $"es:{key} has a straight apostrophe (’): {text}");
            Assert.False(text.Contains("..."), $"es:{key} has three dots (…): {text}");
            Assert.True(text.Count(c => c == '?') <= text.Count(c => c == '¿'), $"es:{key} closes a question it doesn't open (¿…?): {text}");
            Assert.True(text.Count(c => c == '!') <= text.Count(c => c == '¡'), $"es:{key} closes an exclamation it doesn't open (¡…!): {text}");
        }
    }

    [Fact]
    public void Polish_quotes_low_then_high_and_puts_no_space_before_its_marks()
    {
        foreach (var (key, text) in Areas("pl").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains("..."), $"pl:{key} has three dots (…): {text}");
            Assert.False(text.IndexOfAny(new[] { '"', '“', '\'' }) >= 0, $"pl:{key} has an English quote or a straight apostrophe („…”): {text}");
            Assert.True(text.Count(c => c == '„') == text.Count(c => c == '”'), $"pl:{key} opens a quote it doesn't close („…”): {text}");
            Assert.False(Regex.IsMatch(text, @"\s[:;?!]"), $"pl:{key} has a space before a mark: {text}");
        }
    }

    [Fact]
    public void German_quotes_low_then_high_and_puts_no_space_before_its_marks()
    {
        foreach (var (key, text) in Areas("de").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains("..."), $"de:{key} has three dots (…): {text}");
            Assert.False(text.IndexOfAny(new[] { '"', '”' }) >= 0, $"de:{key} has an English or a Polish quote („…“): {text}");
            Assert.True(text.Count(c => c == '„') == text.Count(c => c == '“'), $"de:{key} opens a quote it doesn't close („…“): {text}");
            Assert.False(Regex.IsMatch(text, @"\s[:;?!]"), $"de:{key} has a space before a mark: {text}");
        }
    }

    [Fact]
    public void Korean_quotes_as_English_does_and_puts_no_particle_that_follows_a_values_sound_after_it()
    {
        foreach (var (key, text) in Areas("ko").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains("..."), $"ko:{key} has three dots (…): {text}");
            Assert.False(text.IndexOfAny(new[] { '"', '„' }) >= 0, $"ko:{key} has a straight or a low quote (“…”): {text}");
            Assert.True(text.Count(c => c == '“') == text.Count(c => c == '”'), $"ko:{key} opens a quote it doesn't close (“…”): {text}");
            // 은/는, 이/가, 을/를, 과/와 and (으)로 follow the sound a word ends in, which a value's can't tell, and so
            // does "to be" (이라는/라는, 이고, 이나, 이에요/예요). Every app's check has this pattern.
            Assert.False(Regex.IsMatch(text, @"\}\}[”’]?(?:이|라는|라고|예요|(?:은|는|가|을|를|과|와|으로|로)(?![가-힣]))"), $"ko:{key} puts a particle on a value: {text}");
        }
    }

    [Fact]
    public void Turkish_quotes_as_English_does_and_puts_no_ending_on_a_value()
    {
        foreach (var (key, text) in Areas("tr").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains("..."), $"tr:{key} has three dots (…): {text}");
            Assert.False(text.IndexOfAny(new[] { '"', '„' }) >= 0, $"tr:{key} has a straight or a low quote (“…”): {text}");
            Assert.True(text.Count(c => c == '“') == text.Count(c => c == '”'), $"tr:{key} opens a quote it doesn't close (“…”): {text}");
            Assert.False(Regex.IsMatch(text, @"\s[:;?!]"), $"tr:{key} has a space before a mark: {text}");
            // An ending follows the sounds of the word it is on, which a value's can't tell: "{{name}}'de" reads wrong for some names.
            Assert.False(Regex.IsMatch(text, @"\}\}['’]?\p{Ll}"), $"tr:{key} puts an ending on a value: {text}");
            // The percent sign comes before the number: "%50".
            Assert.False(Regex.IsMatch(text, @"\}\}\s*%"), $"tr:{key} puts the percent sign after the number: {text}");
        }
    }

    [Fact]
    public void Japanese_quotes_in_corner_brackets_and_stops_in_full_width()
    {
        foreach (var (key, text) in Areas("ja").SelectMany(a => a.Value))
        {
            Assert.False(text.Contains("..."), $"ja:{key} has three dots (…): {text}");
            Assert.False(text.IndexOfAny(new[] { '"', '“', '”' }) >= 0, $"ja:{key} has an English quote (「…」): {text}");
            Assert.True(text.Count(c => c == '「') == text.Count(c => c == '」'), $"ja:{key} opens a quote it doesn't close (「…」): {text}");
            // After Japanese writing a sentence ends in 。 and a question in ？.
            Assert.False(Regex.IsMatch(text, @"[\p{IsHiragana}\p{IsKatakana}\p{IsCJKUnifiedIdeographs}][.?](\s|$)"), $"ja:{key} has a Latin stop after Japanese (。？): {text}");
        }
    }
}

/// <summary>Looking words up: English where a language has none, values filled in, counts in each language's forms.</summary>
public class StringsTests
{
    static Catalog Words(string language, string json, string? english = null) =>
        new Catalog(language, Strings.Flatten("t", json), english == null ? null : Strings.Flatten("t", english), CultureInfo.GetCultureInfo(language));

    [Fact]
    public void Words_fall_back_to_English_then_to_their_key()
    {
        var fr = Words("fr", @"{""a"":""Bonjour""}", @"{""a"":""Hello"",""b"":""Only in English""}");
        Assert.Equal("Bonjour", fr.T("t.a"));
        Assert.Equal("Only in English", fr.T("t.b"));
        Assert.Equal("t.c", fr.T("t.c"));
        // The app's own catalogs, whichever language is shown.
        Assert.Equal("Choose your server", Strings.In("en").T("signin.servers.title"));
        Assert.Equal("Choisissez votre serveur", Strings.In("fr").T("signin.servers.title"));
        Assert.Equal("Elige tu servidor", Strings.In("es").T("signin.servers.title"));
        Assert.Equal("Choose your server", Strings.In("it").T("signin.servers.title"));
        Assert.Equal("Choose your server", Strings.T("signin.servers.title"));
    }

    [Fact]
    public void Values_fill_in_by_name_and_numbers_are_written_the_languages_way()
    {
        var en = Words("en", @"{""a"":""{{name}} has {{n}} of {{ total, number }}"",""b"":""{{missing}} stays""}");
        Assert.Equal("Ann has 1234 of 5,678", en.T("t.a", ("name", "Ann"), ("n", 1234), ("total", 5678)));
        Assert.Equal("{{missing}} stays", en.T("t.b", ("name", "Ann")));
        Assert.Equal("{{missing}} stays", en.T("t.b"));
        var fr = Words("fr", @"{""a"":""{{x}} et {{y, number}}""}");
        var numbers = fr.Culture.NumberFormat;
        Assert.Equal($"1{numbers.NumberDecimalSeparator}5 et 5{numbers.NumberGroupSeparator}678", fr.T("t.a", ("x", 1.5), ("y", 5678)));
    }

    [Theory]
    [InlineData("en", 0, "other")]
    [InlineData("en", 1, "one")]
    [InlineData("en", 2, "other")]
    [InlineData("en", 1_000_000, "other")]
    [InlineData("fr", 0, "one")]
    [InlineData("fr", 1, "one")]
    [InlineData("fr", 2, "other")]
    [InlineData("fr", 1_000_000, "many")]
    [InlineData("fr", 3_000_000, "many")]
    [InlineData("fr", 1_000_001, "other")]
    [InlineData("es", 0, "other")]
    [InlineData("es", 1, "one")]
    [InlineData("es", 1_000_000, "many")]
    [InlineData("es", 1_500_000, "other")]
    [InlineData("zh-CN", 0, "other")]
    [InlineData("zh-CN", 1, "other")]
    [InlineData("zh-CN", 1_000_000, "other")]
    [InlineData("zh-TW", 1, "other")]
    [InlineData("zh-TW", 2, "other")]
    [InlineData("pl", 0, "many")]
    [InlineData("pl", 1, "one")]
    [InlineData("pl", 2, "few")]
    [InlineData("pl", 4, "few")]
    [InlineData("pl", 5, "many")]
    [InlineData("pl", 12, "many")]
    [InlineData("pl", 14, "many")]
    [InlineData("pl", 21, "many")]
    [InlineData("pl", 22, "few")]
    [InlineData("pl", 25, "many")]
    [InlineData("pl", 102, "few")]
    [InlineData("pl", 112, "many")]
    [InlineData("pl", 1_000_000, "many")]
    [InlineData("de", 0, "other")]
    [InlineData("de", 1, "one")]
    [InlineData("de", 2, "other")]
    [InlineData("de", 1_000_000, "other")]
    [InlineData("tr", 0, "other")]
    [InlineData("tr", 1, "one")]
    [InlineData("tr", 2, "other")]
    [InlineData("tr", 1_000_000, "other")]
    [InlineData("ja", 0, "other")]
    [InlineData("ja", 1, "other")]
    [InlineData("ja", 2, "other")]
    [InlineData("ja", 1_000_000, "other")]
    [InlineData("ko", 0, "other")]
    [InlineData("ko", 1, "other")]
    [InlineData("ko", 2, "other")]
    [InlineData("ko", 1_000_000, "other")]
    public void A_count_takes_the_plural_form_CLDR_gives(string language, long count, string form) =>
        Assert.Equal(form, Strings.Plural(language, count));

    [Fact]
    public void A_count_picks_its_form_and_falls_back_to_other_then_to_English()
    {
        const string English = @"{""files_one"":""{{count}} file"",""files_other"":""{{count}} files"",""left_one"":""one left"",""left_other"":""{{count}} left""}";
        var en = Words("en", English);
        Assert.Equal("1 file", en.Count("t.files", 1));
        Assert.Equal("0 files", en.Count("t.files", 0));
        Assert.Equal("1234 files", en.Count("t.files", 1234));
        Assert.Equal("one left", en.Count("t.left", 1));
        var fr = Words("fr", @"{""files_one"":""{{count}} fichier"",""files_many"":""{{count, number}} de fichiers"",""files_other"":""{{count}} fichiers""}", English);
        var group = fr.Culture.NumberFormat.NumberGroupSeparator;
        Assert.Equal("0 fichier", fr.Count("t.files", 0));
        Assert.Equal("2 fichiers", fr.Count("t.files", 2));
        Assert.Equal($"1{group}000{group}000 de fichiers", fr.Count("t.files", 1_000_000));
        // A form the language lacks is its "other"; a key it lacks, English's.
        var es = Words("es", @"{""files_one"":""{{count}} archivo"",""files_other"":""{{count}} archivos""}", English);
        Assert.Equal("1000000 archivos", es.Count("t.files", 1_000_000));
        Assert.Equal("3 left", es.Count("t.left", 3));
        Assert.Equal("t.gone", es.Count("t.gone", 3));
    }

    [Fact]
    public void Dates_and_numbers_follow_the_language_with_the_TVs_region_when_it_is_in_it()
    {
        Assert.Equal("en-GB", Languages.CultureOf("en", new[] { "en_GB.UTF-8" }).Name);
        Assert.Equal("fr-CA", Languages.CultureOf("fr", new[] { "en-GB", "fr_CA" }).Name);
        Assert.Equal("es", Languages.CultureOf("es", new[] { "en-US" }).Name);
        Assert.Equal("fr", Strings.In("fr").Culture.Name);
        Assert.Equal("pl-PL", Languages.CultureOf("pl", new[] { "en-US", "pl_PL.UTF-8" }).Name);
        Assert.Equal("de-AT", Languages.CultureOf("de", new[] { "en-US", "de_AT.UTF-8" }).Name);
        Assert.Equal("de", Languages.CultureOf("de", new[] { "en-US" }).Name);
        Assert.Equal("tr-TR", Languages.CultureOf("tr", new[] { "en-US", "tr_TR.UTF-8" }).Name);
        Assert.Equal("tr", Languages.CultureOf("tr", new[] { "en-US" }).Name);
        Assert.Equal("ja-JP", Languages.CultureOf("ja", new[] { "en-US", "ja_JP.UTF-8" }).Name);
        Assert.Equal("ja", Languages.CultureOf("ja", new[] { "en-US" }).Name);
        Assert.Equal("ko-KR", Languages.CultureOf("ko", new[] { "en-US", "ko_KR.UTF-8" }).Name);
        Assert.Equal("ko", Languages.CultureOf("ko", new[] { "en-US" }).Name);
    }
}

/// <summary>The language the app shows, as the server and the account say (docs/API.md, "Language").</summary>
public class AppLanguageTests
{
    const string Home = "https://pley.example.com";

    static AppState State(MemoryKeyValue store, FakeServer server, FakeScheduler scheduler, params string[] tv) =>
        new AppState(new AppPlatform("tizen", "client", store) { Languages = tv }, server.Transport, (_, _, _, _, _) => Task.FromResult(new EventEnd(0, false)), scheduler);

    static void SignIn(AppState state, FakeScheduler scheduler) =>
        state.TokenStore!.Install(new StoredTokens(Home, "pley_at_0", "pley_rt_0", scheduler.Now + 3_600_000, "library play", Home + "/t", Home + "/r"), "library play").Wait();

    static string ServerJson(string? language) => $@"{{""name"":""Home"",""version"":""0.1.0"",""language"":{(language == null ? "null" : $@"""{language}""")}}}";

    [Fact]
    public void Starts_in_the_last_language_shown_else_the_TVs()
    {
        var store = new MemoryKeyValue();
        Assert.Equal("es", State(store, new FakeServer(), new FakeScheduler(), "it-IT", "es-MX").Language.Value);
        Assert.Equal("en", State(store, new FakeServer(), new FakeScheduler(), "it-IT").Language.Value);
        // Starting writes nothing: the TV's language is the TV's.
        Assert.Empty(store.Values);
        store.Set("pley.language", "fr");
        Assert.Equal("fr", State(store, new FakeServer(), new FakeScheduler(), "es-MX").Language.Value);
    }

    [Fact]
    public async Task Signing_in_goes_by_the_accounts_language_then_the_TVs_then_the_servers()
    {
        var store = new MemoryKeyValue();
        var scheduler = new FakeScheduler();
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, ServerJson("fr"));
        // A TV in a language Pley doesn't have: the server's decides.
        var state = State(store, server, scheduler, "it-IT");
        state.Use(Home);
        // Until the server says, the language shown stays.
        Assert.Equal("en", state.Language.Value);
        await state.LoadServer();
        Assert.Equal(("fr", "fr"), (state.Language.Value, state.ServerLanguage));
        Assert.Equal("fr", store.Get("pley.language"));

        // Signed in, who is watching is waited for: the server's language stays meanwhile.
        SignIn(state, scheduler);
        state.HeardServer(Home, null);
        Assert.Equal("fr", state.Language.Value);
        server.On("GET", Home + "/api/auth/me", 200, @"{""id"":1,""username"":""a"",""name"":""A"",""language"":""es""}");
        server.On("GET", Home + "/api/libraries", 200, "[]");
        await state.LoadAccount();
        Assert.Equal("es", state.Language.Value);
        // The account's own comes first; without one, the TV's; without either, the server's.
        state.HeardServer(Home, "fr");
        Assert.Equal("es", state.Language.Value);
        state.Me.Value = state.Me.Value! with { Language = null };
        Assert.Equal("fr", state.Language.Value);
        state.HeardServer(Home, "it");
        Assert.Equal("en", state.Language.Value);
        state.TvLanguagesChanged(new[] { "es-ES" });
        Assert.Equal("es", state.Language.Value);
        state.HeardServer(Home, "fr");
        Assert.Equal("es", state.Language.Value);
        // The next start shows the last language before anyone answers.
        Assert.Equal("es", State(store, new FakeServer(), scheduler, "en-US").Language.Value);
    }

    [Fact]
    public async Task Signed_out_the_servers_language_shows_for_signing_in_again()
    {
        var scheduler = new FakeScheduler();
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, ServerJson("es"));
        server.On("GET", Home + "/api/auth/me", 200, @"{""id"":1,""username"":""a"",""name"":""A"",""language"":""fr""}");
        server.On("GET", Home + "/api/libraries", 200, "[]");
        var state = State(new MemoryKeyValue(), server, scheduler);
        state.Use(Home);
        SignIn(state, scheduler);
        await state.LoadServer();
        await state.LoadAccount();
        Assert.Equal("fr", state.Language.Value);
        await state.SignOutNow();
        Assert.Equal("es", state.Language.Value);
    }

    [Fact]
    public void The_globes_choice_shows_at_once_is_kept_on_the_TV_and_Automatic_forgets_it()
    {
        var store = new MemoryKeyValue();
        var state = State(store, new FakeServer(), new FakeScheduler(), "fr-FR");
        var globe = new LanguageGlobe(state);
        Assert.Equal("FR", globe.Label);
        Assert.Equal(new[] { "Automatic (Français)", "English", "Français", "Español", "Deutsch", "Polski", "Türkçe", "简体中文", "繁體中文", "日本語", "한국어" }, globe.Choices.Select(c => c.Label));
        Assert.Equal(new[] { true, false, false, false, false, false, false, false, false, false, false }, globe.Choices.Select(c => c.Checked));
        Assert.Equal(0, globe.Focus);

        globe.Choose(3);
        Assert.Equal(("es", "es", "es"), (state.Language.Value, state.DeviceLanguage, store.Get("pley.deviceLanguage")));
        Assert.Equal("ES", globe.Label);
        Assert.Equal(3, globe.Focus);
        Assert.Equal(new[] { false, false, false, true, false, false, false, false, false, false, false }, globe.Choices.Select(c => c.Checked));
        // The screen drawn again in Spanish gives the globe focus, once.
        Assert.True(globe.TakeFocus());
        Assert.False(globe.TakeFocus());
        // The next start shows it, before the TV's.
        store.Remove("pley.language");
        Assert.Equal("es", State(store, new FakeServer(), new FakeScheduler(), "fr-FR").Language.Value);

        globe.Choose(0);
        Assert.Equal("fr", state.Language.Value);
        Assert.Null(state.DeviceLanguage);
        Assert.Null(store.Get("pley.deviceLanguage"));
        // Choosing what shows already draws nothing again.
        globe.Choose(2);
        Assert.False(globe.TakeFocus());
    }

    [Fact]
    public void Automatic_on_the_globe_is_the_servers_on_a_TV_in_a_language_Pley_doesnt_have_else_English()
    {
        var state = State(new MemoryKeyValue(), new FakeServer(), new FakeScheduler(), "it-IT");
        var globe = new LanguageGlobe(state);
        globe.Choose(2);
        Assert.Equal("fr", state.Language.Value);
        // No server says yet: Automatic is English, and shows at once.
        Assert.Equal("Automatic (English)", globe.Choices[0].Label);
        globe.Choose(0);
        Assert.Equal("en", state.Language.Value);
        state.Use(Home);
        state.HeardServer(Home, "es");
        Assert.Equal("es", state.Language.Value);
        Assert.Equal("Automatic (Español)", new LanguageGlobe(state).Choices[0].Label);
    }

    [Fact]
    public async Task Signed_in_the_one_picked_on_the_TV_comes_after_the_accounts_and_before_the_TVs()
    {
        var store = new MemoryKeyValue();
        store.Set("pley.deviceLanguage", "es");
        var scheduler = new FakeScheduler();
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, ServerJson("fr"));
        server.On("GET", Home + "/api/auth/me", 200, @"{""id"":1,""username"":""a"",""name"":""A"",""language"":null}");
        server.On("GET", Home + "/api/libraries", 200, "[]");
        var state = State(store, server, scheduler, "en-US");
        Assert.Equal(("es", "es"), (state.Language.Value, state.DeviceLanguage));
        state.Use(Home);
        SignIn(state, scheduler);
        await state.LoadServer();
        await state.LoadAccount();
        Assert.Equal("es", state.Language.Value);
        state.Me.Value = state.Me.Value! with { Language = "fr" };
        Assert.Equal("fr", state.Language.Value);
        state.Me.Value = state.Me.Value! with { Language = null };
        state.ChooseDeviceLanguage(null);
        Assert.Equal("en", state.Language.Value);
    }

    [Fact]
    public async Task A_server_from_before_languages_keeps_no_accounts_language_and_the_TVs_choice_shows_at_once()
    {
        var store = new MemoryKeyValue();
        var scheduler = new FakeScheduler();
        var server = new FakeServer();
        // A Pley from before languages names none in GET /api/server, and its accounts have none.
        server.On("GET", Home + "/api/server", 200, @"{""name"":""Home"",""version"":""0.1.0""}");
        server.On("GET", Home + "/api/auth/me", 200, @"{""id"":1,""username"":""a"",""name"":""A""}");
        server.On("GET", Home + "/api/libraries", 200, "[]");
        var state = State(store, server, scheduler, "en-US");
        state.Use(Home);
        // Until it has said, a server keeps the account's.
        Assert.True(state.KeepsLanguage);
        SignIn(state, scheduler);
        await state.LoadServer();
        await state.LoadAccount();
        Assert.False(state.KeepsLanguage);
        Assert.Equal("en", state.Language.Value);
        state.ChooseDeviceLanguage("fr");
        Assert.Equal(("fr", "fr"), (state.Language.Value, store.Get("pley.deviceLanguage")));
        state.ChooseDeviceLanguage(null);
        Assert.Equal("en", state.Language.Value);
        Assert.Null(store.Get("pley.deviceLanguage"));
        // A current server names its language: it keeps the account's.
        state.HeardServer(Home, "fr");
        Assert.True(state.KeepsLanguage);
        // A later one may name a language this app doesn't have: it keeps the account's all the same.
        state.HeardServer(Home, "it");
        Assert.True(state.KeepsLanguage);
        Assert.Null(state.ServerLanguage);
    }

    public static IEnumerable<object[]> KeepsCases() =>
        Fixtures.Load("language").GetProperty("keepsLanguage").EnumerateArray().Select(c => new object[] { c.GetRawText() });

    [Theory]
    [MemberData(nameof(KeepsCases))]
    public async Task A_server_that_names_a_language_keeps_an_accounts_as_the_web_Samsung_app_has_it(string json)
    {
        var c = JsonDocument.Parse(json).RootElement;
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, c.GetProperty("server").GetRawText());
        // Pley's answer, which the app takes as the server having said.
        Assert.NotNull(await Servers.Probe(server.Transport, Home));
        var state = State(new MemoryKeyValue(), server, new FakeScheduler(), "en-US");
        state.Use(Home);
        await state.LoadServer();
        Assert.Equal(c.GetProperty("out").GetBoolean(), state.KeepsLanguage);
    }

    [Fact]
    public void A_server_without_the_route_keeps_no_accounts_language_but_another_may()
    {
        var state = State(new MemoryKeyValue(), new FakeServer(), new FakeScheduler(), "en-US");
        state.Use(Home);
        state.HeardServer(Home, "en");
        Assert.True(state.KeepsLanguage);
        state.LanguageRouteMissing();
        Assert.False(state.KeepsLanguage);
        state.Use("https://other.example.com");
        Assert.True(state.KeepsLanguage);
    }

    [Fact]
    public async Task Keeps_the_servers_date_and_time_formats_for_the_next_start_each_servers_own()
    {
        const string other = "https://other.example.com";
        var store = new MemoryKeyValue();
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, @"{""name"":""Home"",""version"":""0.1.0"",""date_format"":""dmy-dots"",""time_format"":""24""}");
        var state = State(store, server, new FakeScheduler(), "en-US");
        var heard = new List<ServerFormats>();
        state.ServerDefaults.Changed += heard.Add;
        state.Use(Home);
        // Until the server says, Automatic is the TV's own.
        Assert.Equal(ServerFormats.None, state.ServerDefaults.Value);
        await state.LoadServer();
        Assert.Equal(new ServerFormats("dmy-dots", "24"), state.ServerDefaults.Value);
        Assert.Equal(new[] { new ServerFormats("dmy-dots", "24") }, heard);

        // The next start, before the server answers or without it.
        var next = State(store, new FakeServer(), new FakeScheduler(), "en-US");
        Assert.Equal(new ServerFormats("dmy-dots", "24"), next.ServerDefaults.Value);
        await next.LoadServer();
        Assert.Equal(new ServerFormats("dmy-dots", "24"), next.ServerDefaults.Value);

        // A server being looked at isn't the one in use until it is chosen; then its own formats, as heard.
        next.HeardServer(new ServerInfo(other, "Other", "0.1.0", DateFormat: "ymd"));
        Assert.Equal(new ServerFormats("dmy-dots", "24"), next.ServerDefaults.Value);
        next.Use(other);
        Assert.Equal(new ServerFormats("ymd", "auto"), next.ServerDefaults.Value);
        // No server: the TV's own again. The first one's are still its own.
        next.ForgetServer();
        Assert.Equal(ServerFormats.None, next.ServerDefaults.Value);
        next.Use(Home);
        Assert.Equal(new ServerFormats("dmy-dots", "24"), next.ServerDefaults.Value);

        // The administrator took them back, or the server is one from before them: nothing is kept.
        next.HeardServer(new ServerInfo(Home, "Home", "0.1.0"));
        Assert.Equal(ServerFormats.None, next.ServerDefaults.Value);
        Assert.DoesNotContain(store.Values.Keys, k => k.StartsWith("pley.serverDateFormat." + Home) || k.StartsWith("pley.serverTimeFormat." + Home));
        // A server forgotten takes its formats with it.
        await next.Forget(other);
        Assert.DoesNotContain(store.Values.Keys, k => k.StartsWith("pley.serverDateFormat") || k.StartsWith("pley.serverTimeFormat"));
    }

    [Fact]
    public async Task Requests_ask_for_answers_in_the_language_shown()
    {
        var server = new FakeServer();
        server.On("GET", Home + "/api/server", 200, ServerJson("es"));
        // A TV in a language Pley doesn't have: English, then the server's once it has said.
        var state = State(new MemoryKeyValue(), server, new FakeScheduler(), "it-IT");
        state.Use(Home);
        await state.LoadServer();
        await state.LoadServer();
        Assert.Equal(new[] { "en", "es" }, server.Requests.Select(r => r.Headers!["Accept-Language"]));
    }
}

/// <summary>Tests that show another language than English: alone, as every other test reads English.</summary>
[CollectionDefinition(Name, DisableParallelization = true)]
public sealed class LanguageShown
{
    public const string Name = "the language shown";
}

/// <summary>
/// The app in Turkish sets the thread's culture to Turkish's (App.UseCulture), where "I" lowercases
/// to "ı" and "i" uppercases to "İ": codes, codecs, addresses and extensions read the same as in
/// any other language, and words people read take Turkish's capitals.
/// </summary>
[Collection(LanguageShown.Name)]
public sealed class TurkishCultureTests : IDisposable
{
    readonly CultureInfo culture = CultureInfo.CurrentCulture, uiCulture = CultureInfo.CurrentUICulture;

    public TurkishCultureTests()
    {
        Strings.Use("tr", new[] { "tr_TR.UTF-8" });
        CultureInfo.CurrentCulture = Strings.Culture;
        CultureInfo.CurrentUICulture = Strings.Culture;
    }

    public void Dispose()
    {
        CultureInfo.CurrentCulture = culture;
        CultureInfo.CurrentUICulture = uiCulture;
        Strings.Reset();
    }

    [Fact]
    public void The_culture_is_Turkish_with_its_dotted_and_dotless_i()
    {
        // What the other tests here guard against: the culture's own casing changes ids.
        Assert.Equal("ıtem", "ITEM".ToLower(CultureInfo.CurrentCulture).Substring(0, 4));
        Assert.Equal("İ", "i".ToUpper(CultureInfo.CurrentCulture));
    }

    [Fact]
    public void Codes_codecs_and_containers_read_as_in_any_language()
    {
        Assert.Equal("en", Languages.Supported("EN-IN"));
        Assert.Equal("zh-TW", Languages.Supported("ZH-HANT"));
        Assert.Null(Languages.Supported("IT-IT"));
        Assert.Equal("video/x-msvideo", Player.PlaybackPlan.MimeTypeOf("AVI"));
        Assert.Equal("Vorbis", ItemFormat.CodecLabel("VORBIS"));
        Assert.Equal("SRT", ItemFormat.CodecLabel("SUBRIP"));
        Assert.True(ItemFormat.IsForced(new MediaStream { Index = 3, Kind = "subtitle", Codec = "subrip", Title = "English SIGNS" }));
        Assert.Equal("TR", DateFormats.RegionOf("tr_TR.UTF-8"));
        Assert.Equal("mdy", DateFormats.EnglishOrder("vi"));
    }

    [Fact]
    public void Addresses_read_as_in_any_language()
    {
        Assert.Equal("http://mini.local", Addresses.NormalizeServer("HTTP://MINI.LOCAL"));
        Assert.True(Addresses.IsLocalHost("PLEY-MINI"));
        foreach (var c in Fixtures.Cases("addresses", "normalizeServer"))
            Assert.Equal(Fixtures.Normalize((string)c[1]), Fixtures.Json(Addresses.NormalizeServer((string)c[0])));
        foreach (var c in Fixtures.Cases("addresses", "isLocalHost"))
            Assert.Equal(Fixtures.Normalize((string)c[1]), Fixtures.Json(Addresses.IsLocalHost((string)c[0])));
    }

    [Fact]
    public void Words_in_capitals_take_Turkish_capitals()
    {
        Assert.Equal("DİĞER GRUPLAR", Strings.Capitals(Live.LiveText.MoreGroups));
        Assert.Equal("CANLI", Strings.Capitals(Live.LiveText.Live));
        Assert.Equal("YENİ", Strings.Capitals(Strings.T("home.featured.new")));
        Assert.Equal("İptal edildi.", Errors.AsSentence("iptal edildi"));
        // Any other language keeps the invariant capitals.
        Strings.Use("en");
        Assert.Equal("NEW IN MOVIES", Strings.Capitals("New in Movies"));
    }
}

/// <summary>Choosing a server and signing in, with their messages, in French and Spanish; English is the other tests'.</summary>
[Collection(LanguageShown.Name)]
public sealed class SignInWordsTests : IDisposable
{
    public void Dispose() => Strings.Reset();

    [Fact]
    public void Choosing_a_server_and_signing_in_read_in_French()
    {
        Strings.Use("fr");
        Assert.Equal("fr", Strings.Language);
        Assert.Equal("Choisissez votre serveur", Strings.T("signin.servers.title"));
        Assert.Equal("Oublier Salon ?", Strings.T("signin.servers.forgetTitle", ("name", "Salon")));
        Assert.Equal("Quelque chose répond à nas:7539, mais ce n’est pas Pley.", new ConnectProblem.NotPley("nas:7539").Text);
        Assert.Equal("Impossible de joindre nas:7539 : rien ne répond à cette adresse",
            new ConnectProblem.Unreachable("nas:7539", Transports.Reason(NetworkFailure.NothingAnswers)).Text);
        Assert.Equal("Saisissez une adresse comme nas, 192.168.1.20 ou pley.example.com.", new ConnectProblem.BadAddress().Text);
        Assert.Equal("Ce serveur exige la connexion en deux étapes : votre téléphone la configure si ce n’est pas déjà fait.", LinkText.TwoStepRequired);
        Assert.Equal("Ce serveur est trop ancien pour cette application.", Errors.Message(new AuthException(Metadata.TooOld)));
        Assert.Equal("Le serveur a refusé (HTTP 429).", Errors.Message(new TokenException(429, null)));
        Assert.Equal("Pas de réponse à temps.", Errors.Message(new NetworkException(NetworkFailure.NoAnswerInTime)));
        Assert.Equal("Impossible de joindre votre serveur", Errors.OfflineTitle);
    }

    [Fact]
    public void Choosing_a_server_and_signing_in_read_in_Spanish()
    {
        Strings.Use("es");
        Assert.Equal("Elige tu servidor", Strings.T("signin.servers.title"));
        Assert.Equal("¿Olvidar Salón?", Strings.T("signin.servers.forgetTitle", ("name", "Salón")));
        Assert.Equal("No se pudo conectar con nas:7539: no hubo respuesta a tiempo",
            new ConnectProblem.Unreachable("nas:7539", Transports.Reason(NetworkFailure.NoAnswerInTime)).Text);
        Assert.Equal("Sesión iniciada como Ana", Strings.T("signin.link.signedInAs", ("name", "Ana")));
        Assert.Equal("Este código ya no funciona: obtén uno nuevo.", Errors.AsSentence(Strings.T("signin.errors.codeSpent")));
        Assert.Equal("Este servidor es demasiado antiguo para esta aplicación.", Errors.Message(new AuthException(Metadata.TooOld)));
    }

    [Fact]
    public void A_network_failure_reads_in_the_language_shown_whichever_it_failed_in()
    {
        var failure = new NetworkException(NetworkFailure.NothingAnswers);
        Strings.Use("es");
        Assert.Equal("Nada responde en esa dirección.", Errors.Message(failure));
        Assert.Equal("Nada responde en esa dirección. Comprueba que el servidor esté encendido y que este dispositivo esté en su red.", Errors.OfflineBody(failure));
    }

    [Fact]
    public void The_settings_language_row_reads_in_the_language_shown()
    {
        Strings.Use("fr", new[] { "en-GB" });
        Assert.Equal("fr", Strings.Culture.Name);
        Assert.Equal("Automatique (English)", SettingsText.Automatic(Languages.NameOf("en")));
        Strings.Use("en", new[] { "en-GB" });
        Assert.Equal("en-GB", Strings.Culture.Name);
        // A language Pley hasn't is English.
        Strings.Use("it");
        Assert.Equal("en", Strings.Language);
    }

    [Fact]
    public void Polish_shows_for_a_TV_in_Polish_and_counts_in_four_forms()
    {
        Strings.Use("pl-PL", new[] { "pl_PL.UTF-8" });
        Assert.Equal("pl", Strings.Language);
        Assert.Equal("pl-PL", Strings.Culture.Name);
        Assert.Equal("Polski", Languages.NameOf(Strings.Language));
        Assert.Equal(new[] { "one", "few", "many", "other" }, Strings.PluralForms(Strings.Language));
        Assert.Equal(new[] { "1 film", "2 filmy", "5 filmów", "12 filmów", "22 filmy", "25 filmów" },
            new long[] { 1, 2, 5, 12, 22, 25 }.Select(n => Strings.Count("library.count.movies", n)));
        Assert.Equal($"12{Strings.Culture.NumberFormat.NumberGroupSeparator}345 filmów", Strings.Count("library.count.movies", 12_345));
        Assert.Equal("Wybierz serwer", Strings.T("signin.servers.title"));
        Assert.Equal("Zapomnieć serwer Salon?", Strings.T("signin.servers.forgetTitle", ("name", "Salon")));
        Assert.Equal("Ten kod już nie działa: pobierz nowy.", Errors.AsSentence(Strings.T("signin.errors.codeSpent")));
        Assert.Equal("Automatycznie (English)", SettingsText.Automatic(Languages.NameOf("en")));
    }

    [Fact]
    public void Turkish_shows_for_a_TV_in_Turkish_and_counts_in_two_forms()
    {
        Strings.Use("tr-TR", new[] { "tr_TR.UTF-8" });
        Assert.Equal("tr", Strings.Language);
        Assert.Equal("tr-TR", Strings.Culture.Name);
        Assert.Equal("Türkçe", Languages.NameOf(Strings.Language));
        Assert.Equal(new[] { "one", "other" }, Strings.PluralForms(Strings.Language));
        Assert.Equal(new[] { "1 film", "2 film", "5 film" }, new long[] { 1, 2, 5 }.Select(n => Strings.Count("library.count.movies", n)));
        Assert.Equal("12.345 film", Strings.Count("library.count.movies", 12_345));
        Assert.Equal("Sunucunuzu seçin", Strings.T("signin.servers.title"));
        Assert.Equal("Salon unutulsun mu?", Strings.T("signin.servers.forgetTitle", ("name", "Salon")));
        Assert.Equal("nas:7539 adresine ulaşılamadı: orada yanıt veren yok",
            new ConnectProblem.Unreachable("nas:7539", Transports.Reason(NetworkFailure.NothingAnswers)).Text);
        Assert.Equal("Bu kod artık çalışmıyor: yeni bir kod alın.", Errors.AsSentence(Strings.T("signin.errors.codeSpent")));
        Assert.Equal("Otomatik (English)", SettingsText.Automatic(Languages.NameOf("en")));
        // A capital in Turkish's own letters: "iptal" starts "İptal".
        Assert.Equal("İptal edildi.", Errors.AsSentence(Strings.T("common.network.cancelled")));
    }

    [Fact]
    public void Korean_shows_for_a_TV_in_Korean_and_counts_in_one_form()
    {
        Strings.Use("ko-KR", new[] { "ko_KR.UTF-8" });
        Assert.Equal("ko", Strings.Language);
        Assert.Equal("ko-KR", Strings.Culture.Name);
        Assert.Equal("한국어", Languages.NameOf(Strings.Language));
        Assert.Equal(new[] { "other" }, Strings.PluralForms(Strings.Language));
        Assert.Equal(new[] { "영화 1편", "영화 2편", "영화 5편" }, new long[] { 1, 2, 5 }.Select(n => Strings.Count("library.count.movies", n)));
        Assert.Equal("영화 12,345편", Strings.Count("library.count.movies", 12_345));
        Assert.Equal("서버 선택", Strings.T("signin.servers.title"));
        Assert.Equal("거실 서버를 삭제할까요?", Strings.T("signin.servers.forgetTitle", ("name", "거실")));
        Assert.Equal("nas:7539에 연결할 수 없습니다: 그 주소에서 응답이 없습니다",
            new ConnectProblem.Unreachable("nas:7539", Transports.Reason(NetworkFailure.NothingAnswers)).Text);
        Assert.Equal("이 코드는 더 이상 사용할 수 없습니다. 새 코드를 받으세요.", Errors.AsSentence(Strings.T("signin.errors.codeSpent")));
        Assert.Equal("자동(English)", SettingsText.Automatic(Languages.NameOf("en")));
        // No letter case: a message is as written, with its period.
        Assert.Equal("취소되었습니다.", Errors.AsSentence(Strings.T("common.network.cancelled")));
    }

    [Fact]
    public void Chinese_is_shown_under_its_whole_code_with_only_one_plural_form()
    {
        Strings.Use("zh-Hant");
        Assert.Equal("zh-TW", Strings.Language);
        Assert.Equal(new[] { "other" }, Strings.PluralForms(Strings.Language));
        Assert.Equal("other", Strings.Plural(Strings.Language, 1));
        Assert.Equal("繁體中文", Languages.NameOf(Strings.Language));
        Strings.Use("zh-CN");
        Assert.Equal("zh-CN", Strings.Language);
        Assert.Equal("简体中文", Languages.NameOf(Strings.Language));
    }

    [Fact]
    public void Japanese_shows_for_a_TV_in_Japanese_and_counts_in_one_form()
    {
        Strings.Use("ja-JP", new[] { "ja_JP.UTF-8" });
        Assert.Equal("ja", Strings.Language);
        Assert.Equal("ja-JP", Strings.Culture.Name);
        Assert.Equal("日本語", Languages.NameOf(Strings.Language));
        Assert.Equal(new[] { "other" }, Strings.PluralForms(Strings.Language));
        Assert.Equal(new[] { "1本の映画", "2本の映画", "5本の映画" }, new long[] { 1, 2, 5 }.Select(n => Strings.Count("library.count.movies", n)));
        Assert.Equal("12,345本の映画", Strings.Count("library.count.movies", 12_345));
        Assert.Equal("1話", Strings.Count("format.count.episodes", 1));
        Assert.Equal("サーバーを選択", Strings.T("signin.servers.title"));
        Assert.Equal("「リビング」を削除しますか？", Strings.T("signin.servers.forgetTitle", ("name", "リビング")));
        Assert.Equal("nas:7539に接続できませんでした：応答がありません",
            new ConnectProblem.Unreachable("nas:7539", Transports.Reason(NetworkFailure.NothingAnswers)).Text);
        // A sentence made of Japanese words ends in 。, not ".".
        Assert.Equal("このコードはもう使えません。新しいコードを取得してください。", Errors.AsSentence(Strings.T("signin.errors.codeSpent")));
        Assert.Equal("キャンセルされました。", Errors.AsSentence(Strings.T("common.network.cancelled")));
        Assert.Equal("自動（English）", SettingsText.Automatic(Languages.NameOf("en")));
    }

    [Fact]
    public void A_sentence_ends_in_the_stop_its_writing_takes()
    {
        Assert.Equal("No answer in time.", Errors.AsSentence("no answer in time"));
        Assert.Equal("応答がありません。", Errors.AsSentence("応答がありません"));
        Assert.Equal("无法连接服务器。", Errors.AsSentence("无法连接服务器"));
        Assert.Equal("保存しました。", Errors.AsSentence("保存しました。"));
        Assert.Equal("再試行しますか？", Errors.AsSentence("再試行しますか？"));
        Assert.Equal("Loading…", Errors.AsSentence("loading…"));
    }
}
