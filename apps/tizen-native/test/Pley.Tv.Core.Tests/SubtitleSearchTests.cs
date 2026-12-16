using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>
/// "Find subtitles…": where it is offered, what its panel shows as the server answers, and a
/// subtitle found added and shown (the Android app's PlayerExtrasTest; the language row is the
/// web TV app's, which Android doesn't have).
/// </summary>
[Collection(LanguageShown.Name)]
public sealed class SubtitleSearchTests : IDisposable
{
    readonly PlayerHarness h = new PlayerHarness();

    public void Dispose() => Strings.Reset();

    static readonly SubtitleResult Exact = new SubtitleResult { Id = "os-1", Language = "en", Name = "Heat.1995.1080p.BluRay", Matched = "hash", Downloads = 12_345 };
    static readonly SubtitleResult Other = new SubtitleResult { Id = "os-2", Language = "pt-BR", Name = " ", Matched = "title", HearingImpaired = true, Forced = true, Downloads = 1 };
    static readonly SubtitleTrack Track = new SubtitleTrack { Index = 100, Codec = "subrip", Language = "eng", Title = "OpenSubtitles", External = true, TextBased = true, Added = true };

    static Task<IReadOnlyList<SubtitleResult>> Found(params SubtitleResult[] results) => Task.FromResult<IReadOnlyList<SubtitleResult>>(results);

    static ItemDetail WithoutSubtitles(ItemDetail item) =>
        item with { Files = item.Files.Select(f => f with { Streams = f.Streams.Where(s => s.Kind != "subtitle").ToList() }).ToList() };

    /// <summary>Plays a film from a server whose answer says <paramref name="search"/> of its subtitle search.</summary>
    void Play(bool? search = true, bool subtitles = true)
    {
        h.Add(subtitles ? PlayerHarness.Movie() : WithoutSubtitles(PlayerHarness.Movie()));
        h.Source.Vtt[ItemKit.Origin + "/api/files/10/subtitles/100.vtt"] = new SubtitleText("WEBVTT\n", Complete: true);
        h.Source.Answer = body => FakePlayerSource.Direct((long)body["file_id"]!) with { SubtitleSearch = search };
        h.Start(new PlayRequest(1, 0, true));
    }

    PlayerPanel Panel(PlayerPanelKind kind = PlayerPanelKind.FindSubtitles) => h.Model.Panel(kind);

    static bool Finds(PlayerRow row) => row.Action is PlayerRowAction.Open { Kind: PlayerPanelKind.FindSubtitles };

    void Open() => Assert.True(h.Model.Choose(Panel(PlayerPanelKind.Subtitles).Rows.Single(Finds)));

    static ApiException Refused(int status, string body = "{}", string message = "OpenSubtitles can't be reached right now")
    {
        using var json = JsonDocument.Parse(body);
        return new ApiException(status, "unavailable", message, json.RootElement.Clone());
    }

    [Theory]
    [InlineData(true, true)]
    // A server from before the field: offered, and its own answer says whether it can.
    [InlineData(null, true)]
    [InlineData(false, false)]
    public void It_is_offered_unless_the_server_says_it_cant_search(bool? search, bool offered)
    {
        Play(search);
        Assert.Equal(offered, h.State.CanFindSubtitles);
        var rows = Panel(PlayerPanelKind.Subtitles).Rows;
        Assert.Equal(offered, rows.Any(Finds));
        // Last in the panel, with the search's icon.
        if (offered) Assert.Equal(("Find subtitles…", "search"), (rows.Last().Label, rows.Last().Icon));
        Assert.True(RowOptions.Of(h.State).Subtitles);
    }

    [Theory]
    [InlineData(true, true)]
    [InlineData(null, true)]
    [InlineData(false, false)]
    public void A_title_without_subtitles_has_the_button_only_where_it_is_offered(bool? search, bool button)
    {
        Play(search, subtitles: false);
        Assert.Equal(button, RowOptions.Of(h.State).Subtitles);
        if (!button) return;
        // The row is all there is, and has focus.
        var panel = Panel(PlayerPanelKind.Subtitles);
        Assert.True(Finds(Assert.Single(panel.Rows)));
        Assert.Equal(0, panel.Focus);
    }

    [Fact]
    public void A_file_on_a_drive_has_no_search()
    {
        h.Source.Local = true;
        Play();
        Assert.False(h.State.CanFindSubtitles);
        h.Model.SearchSubtitles();
        Assert.Empty(h.Source.Searches);
        Assert.Null(h.State.SubtitleSearch);
    }

    [Theory]
    [InlineData("fre", "fre")]
    // Neither a subtitle nor an audio language: English, the server's own rule.
    [InlineData(null, "eng")]
    public void It_searches_the_file_playing_in_the_profiles_language(string? profile, string asked)
    {
        h.Source.SubtitleLanguage = profile;
        Play();
        Open();
        Assert.Equal((1L, 10L, asked), Assert.Single(h.Source.Searches));
    }

    [Fact]
    public void The_panel_says_it_searches_then_lists_what_was_found_best_first()
    {
        var answer = new TaskCompletionSource<IReadOnlyList<SubtitleResult>>();
        h.Source.SearchAnswer = () => answer.Task;
        Play();
        Open();
        var searching = Panel();
        Assert.Equal("Find subtitles", searching.Title);
        Assert.Equal(new[]
        {
            new PlayerRow(PlayerRowKind.Open, "Language", Value: "English", Action: new PlayerRowAction.Open(PlayerPanelKind.SubtitleLanguage)),
            new PlayerRow(PlayerRowKind.Note, "Searching…"),
        }, searching.Rows);
        Assert.Equal(0, searching.Focus);

        answer.SetResult(new[] { Exact, Other });
        var found = Panel();
        Assert.Equal(new[]
        {
            new PlayerRow(PlayerRowKind.Choice, "Heat.1995.1080p.BluRay", Supporting: "English · Made for this file · 12,345 downloads", Action: new PlayerRowAction.FoundSubtitle("os-1")),
            // One without a name goes by its language.
            new PlayerRow(PlayerRowKind.Choice, "Portuguese (BR)", Supporting: "Portuguese (BR) · SDH · Forced · 1 download", Action: new PlayerRowAction.FoundSubtitle("os-2")),
        }, found.Rows.Skip(1));
        // Focus goes to the best one.
        Assert.Equal(1, found.Focus);
    }

    [Fact]
    public void Nothing_found_says_so_under_the_language_which_has_focus()
    {
        Play();
        Open();
        Assert.Equal(new[] { "Language", "No English subtitles found for this video." }, Panel().Rows.Select(r => r.Label));
        Assert.Equal(0, Panel().Focus);
    }

    [Fact]
    public void Another_language_is_searched_in_and_the_answer_for_the_one_before_is_dropped()
    {
        var english = new TaskCompletionSource<IReadOnlyList<SubtitleResult>>();
        h.Source.SearchAnswer = () => h.Source.Searches.Count == 1 ? english.Task : Found(Other);
        Play();
        Open();
        var languages = Panel(PlayerPanelKind.SubtitleLanguage);
        Assert.Equal("Subtitle language", languages.Title);
        // By name in the language shown, the one searched in ticked and focused.
        Assert.Equal(("Arabic", "English"), (languages.Rows[0].Label, languages.Rows[languages.Focus].Label));
        Assert.Equal("English", languages.Rows.Single(r => r.Checked).Label);

        Assert.True(h.Model.Choose(languages.Rows.Single(r => r.Label == "Portuguese")));
        Assert.Equal("por", h.Source.Searches.Last().Language);
        english.SetResult(new[] { Exact });
        Assert.Equal(("Portuguese", "Portuguese (BR)"), (Panel().Rows[0].Value, Panel().Rows[1].Label));
    }

    [Fact]
    public void A_server_that_cant_search_says_why_and_offers_nothing_else()
    {
        Play(search: null);
        h.Source.SearchAnswer = () => Task.FromException<IReadOnlyList<SubtitleResult>>(Refused(503, @"{""setup"":false}"));
        Open();
        Assert.Equal(new[] { new PlayerRow(PlayerRowKind.Note, "Subtitle search isn't set up on this server.") }, Panel().Rows);

        // One from before the search has no such route.
        foreach (var status in new[] { 404, 405 })
        {
            h.Source.SearchAnswer = () => Task.FromException<IReadOnlyList<SubtitleResult>>(Refused(status));
            Open();
            Assert.Equal("This server can't search for subtitles: it needs an update.", Assert.Single(Panel().Rows).Label);
        }
    }

    [Fact]
    public void A_search_that_fails_says_why_and_leaves_the_language_to_try()
    {
        Play();
        // Set up, but out of reach: not the server's setup.
        h.Source.SearchAnswer = () => Task.FromException<IReadOnlyList<SubtitleResult>>(Refused(503, @"{""setup"":true}"));
        Open();
        Assert.Equal(new[] { "Language", "Couldn't search for subtitles. OpenSubtitles can't be reached right now." }, Panel().Rows.Select(r => r.Label));
        h.Source.SearchAnswer = () => Task.FromException<IReadOnlyList<SubtitleResult>>(new NetworkException(NetworkFailure.NoAnswerInTime));
        Open();
        Assert.Equal("Couldn't search for subtitles. No answer in time.", Panel().Rows[1].Label);
    }

    [Fact]
    public void The_one_chosen_is_added_shown_and_kept_for_the_title()
    {
        var added = new TaskCompletionSource<SubtitleTrack>();
        h.Source.SearchAnswer = () => Found(Other, Exact);
        h.Source.AddAnswer = () => added.Task;
        Play();
        Open();
        Assert.True(h.Model.Choose(Panel().Rows[2]));
        Assert.Equal((1L, 10L, "os-1"), Assert.Single(h.Source.Adds));
        // Its line says so, focus stays on it, and another OK does nothing.
        Assert.Equal(("Adding…", 2), (Panel().Rows[2].Supporting, Panel().Focus));
        Assert.Equal("Portuguese (BR) · SDH · Forced · 1 download", Panel().Rows[1].Supporting);
        Assert.True(h.Model.Choose(Panel().Rows[1]));
        Assert.Single(h.Source.Adds);

        added.SetResult(Track);
        // The search is over, which closes its panel; the track is listed, ticked, saved and drawn.
        Assert.Null(h.State.SubtitleSearch);
        Assert.Equal("Subtitles added", h.Toasts.Last().Text);
        Assert.Equal(100, h.State.Subtitles.Single(t => t.Selected).Index);
        Assert.Equal((1L, 10L, (int?)null, (int?)100), h.Source.Streams.Last());
        Assert.True(h.State.SubtitleStyled);
        Assert.Single(h.Engine.Prepared);
        var panel = Panel(PlayerPanelKind.Subtitles);
        Assert.True(panel.Rows[panel.Focus].Checked);
        Assert.True(Finds(panel.Rows.Last()));
    }

    [Fact]
    public void A_title_without_subtitles_gets_its_first()
    {
        h.Source.SearchAnswer = () => Found(Exact);
        h.Source.AddAnswer = () => Task.FromResult(Track);
        Play(subtitles: false);
        Open();
        h.Model.Choose(Panel().Rows[1]);
        Assert.Equal(new int?[] { null, 100 }, h.State.Subtitles.Select(t => t.Index));
        Assert.Equal(100, h.State.Subtitles.Single(t => t.Selected).Index);
    }

    [Fact]
    public void One_that_cant_be_added_says_why_in_its_row()
    {
        h.Source.SearchAnswer = () => Found(Exact, Other);
        h.Source.AddAnswer = () => Task.FromException<SubtitleTrack>(Refused(429, message: "today's downloads are used up"));
        Play();
        Open();
        h.Model.Choose(Panel().Rows[2]);
        var panel = Panel();
        Assert.Equal(new[] { "Language", "Heat.1995.1080p.BluRay", "Portuguese (BR)" }, panel.Rows.Select(r => r.Label));
        Assert.Equal("These subtitles couldn't be added. Today's downloads are used up.", panel.Rows[2].Supporting);
        // Focus stays on it, to try again, or another.
        Assert.Equal(2, panel.Focus);
        Assert.DoesNotContain(h.State.Subtitles, t => t.Selected && t.Index != null);
        h.Source.AddAnswer = () => Task.FromResult(Track);
        h.Model.Choose(panel.Rows[2]);
        Assert.Equal(100, h.State.Subtitles.Single(t => t.Selected).Index);
    }

    [Fact]
    public void Leaving_the_panel_drops_a_search_but_not_a_subtitle_being_added()
    {
        var search = new TaskCompletionSource<IReadOnlyList<SubtitleResult>>();
        var added = new TaskCompletionSource<SubtitleTrack>();
        h.Source.SearchAnswer = () => search.Task;
        h.Source.AddAnswer = () => added.Task;
        Play();
        Open();
        h.Model.CloseSubtitleSearch();
        search.SetResult(new[] { Exact });
        Assert.Null(h.State.SubtitleSearch);

        h.Source.SearchAnswer = () => Found(Exact);
        Open();
        h.Model.Choose(Panel().Rows[1]);
        h.Model.CloseSubtitleSearch();
        added.SetResult(Track);
        Assert.Equal("Subtitles added", h.Toasts.Last().Text);
        Assert.Equal(100, h.State.Subtitles.Single(t => t.Selected).Index);

        // Nor is a failure lost: it is said over the video.
        added = new TaskCompletionSource<SubtitleTrack>();
        h.Source.AddAnswer = () => added.Task;
        Open();
        h.Model.Choose(Panel().Rows[1]);
        h.Model.CloseSubtitleSearch();
        added.SetException(new NetworkException(NetworkFailure.NoAnswerInTime));
        Assert.Equal("These subtitles couldn't be added. No answer in time.", h.Toasts.Last().Text);
    }

    [Fact]
    public void One_added_after_the_title_moved_on_leaves_the_new_title_alone()
    {
        var added = new TaskCompletionSource<SubtitleTrack>();
        h.Source.SearchAnswer = () => Found(Exact);
        h.Source.AddAnswer = () => added.Task;
        h.Add(WithoutSubtitles(PlayerHarness.Episode(2, 2)));
        h.Source.NextOf[1] = new ItemSummary { Id = 2, LibraryId = 1, Kind = "episode", Title = "Episode 2" };
        h.Add(PlayerHarness.Episode(1, 1));
        h.Source.Answer = body => FakePlayerSource.Direct((long)body["file_id"]!) with { SubtitleSearch = (long)body["item_id"]! == 1 };
        h.Start(new PlayRequest(1, 0, true));
        Open();
        h.Model.Choose(Panel().Rows[1]);
        h.Model.Next(1_000);
        Assert.Equal(2, h.State.ItemId);
        // The search was the other title's, and so was the offer.
        Assert.Null(h.State.SubtitleSearch);
        Assert.False(h.State.SubtitleMenu);
        added.SetResult(Track);
        Assert.Empty(h.State.Subtitles);
    }

    [Fact]
    public async Task The_calls_name_the_file_the_language_and_the_result()
    {
        var (api, server) = PlayerApiTests.SignedIn();
        const string home = PlayerApiTests.Home;
        server.On("GET", home + "/api/items/1/subtitles/search?file_id=10&language=eng", 200, @"{""results"":[{""id"":""os-1"",""provider"":""opensubtitles"",""language"":""en"",
            ""name"":""Heat.1995"",""format"":""srt"",""hearing_impaired"":true,""forced"":false,""downloads"":12,""matched"":""hash""}]}");
        Assert.Equal(new SubtitleResult { Id = "os-1", Language = "en", Name = "Heat.1995", HearingImpaired = true, Downloads = 12, Matched = "hash" }, Assert.Single(await api.SearchSubtitles(1, 10, "eng")));
        // OpenSubtitles may take longer than the server's own answers do.
        Assert.Equal(45_000, server.Requests.Last().TimeoutMs);

        server.On("POST", home + "/api/items/1/subtitles", 201, @"{""index"":100,""codec"":""subrip"",""language"":""eng"",""title"":null,""default"":false,""forced"":false,
            ""external"":true,""text_based"":true,""added"":true,""url"":""/api/files/10/subtitles/100.vtt""}");
        Assert.Equal(100, (await api.AddSubtitle(1, 10, "os-1")).Index);
        using var sent = JsonDocument.Parse(server.Requests.Last().Body!);
        Assert.Equal(("os-1", 10), (sent.RootElement.GetProperty("result").GetString(), sent.RootElement.GetProperty("file_id").GetInt32()));
    }

    [Fact]
    public void Counts_and_languages_read_in_the_language_shown()
    {
        h.Source.SearchAnswer = () => Found(Exact);
        Play();
        Strings.Use("fr");
        Open();
        Assert.Equal("Trouver des sous-titres", Panel().Title);
        Assert.Equal("Anglais", Panel().Rows[0].Value);
        Assert.Equal("Anglais · Conçus pour ce fichier · 12 345 téléchargements", string.Join(" ", Panel().Rows[1].Supporting!.Split(' ', ' ', ' ')));
        Strings.Use("ja");
        Open();
        Assert.Equal("英語 · このファイル用 · 12,345回ダウンロード", Panel().Rows[1].Supporting);
    }
}
