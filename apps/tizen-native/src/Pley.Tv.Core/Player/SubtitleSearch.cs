using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Ui;

namespace Pley.Tv.Core.Player;

/// <summary>A subtitle found online, as the search's panel lists it.</summary>
/// <param name="Id">What <see cref="PlayerModel.AddFoundSubtitle"/> takes.</param>
/// <param name="Label">The release it was made for.</param>
/// <param name="Hint">"English · Made for this file · 1,234 downloads".</param>
public sealed record FoundSubtitle(string Id, string Label, string? Hint);

/// <summary>
/// "Find subtitles…": where the search in <paramref name="Language"/> stands while its panel is
/// open (the Android app's SubtitleSearchUi, with a language to pick as the web TV app has).
/// </summary>
/// <param name="Language">The language searched in, as Settings' track languages name it: "eng".</param>
public sealed record SubtitleSearch(string Language)
{
    /// <summary>The server hasn't answered yet.</summary>
    public bool Searching { get; init; }

    /// <summary>Why this server can't search at all; nothing else shows then.</summary>
    public string? Unavailable { get; init; }

    /// <summary>What was found, best first.</summary>
    public IReadOnlyList<FoundSubtitle> Results { get; init; } = Array.Empty<FoundSubtitle>();

    /// <summary>Nothing was found, or the search failed: a sentence in the results' place.</summary>
    public string? Message { get; init; }

    /// <summary>The result being added, or the one that couldn't be (<see cref="AddFailed"/>): focus is on it.</summary>
    public string? Chosen { get; init; }

    /// <summary>
    /// Why <see cref="Chosen"/> couldn't be added. Its row says so: a note over a long list would
    /// be scrolled out of sight.
    /// </summary>
    public string? AddFailed { get; init; }

    /// <summary><see cref="Chosen"/> is being added.</summary>
    public bool Adding => Chosen != null && AddFailed == null;

    /// <summary>The line under a result: where adding it stands, else what it is.</summary>
    public string? LineOf(FoundSubtitle result) => result.Id != Chosen ? result.Hint : AddFailed ?? Strings.T("player.find.adding");

    /// <summary>The search's answer: <paramref name="found"/>, or that there was nothing.</summary>
    public SubtitleSearch Found(IReadOnlyList<SubtitleResult> found) => this with
    {
        Searching = false,
        Results = found.Select(Of).ToList(),
        Message = found.Count == 0 ? Strings.T("player.find.noResults", ("language", LanguageName)) : null,
    };

    /// <summary>
    /// The search failed with <paramref name="e"/>: a server that can't search says why (no search
    /// set up, or a server from before it); after anything else another try may do, as may another
    /// language.
    /// </summary>
    public SubtitleSearch Failed(Exception e) => e switch
    {
        ApiException { Status: 503, Body: { ValueKind: JsonValueKind.Object } body } when body.TryGetProperty("setup", out var setup) && setup.ValueKind == JsonValueKind.False =>
            this with { Searching = false, Unavailable = Strings.T("player.find.notSetUp") },
        ApiException { Status: 404 or 405 } => this with { Searching = false, Unavailable = Strings.T("player.find.needsUpdate") },
        _ => this with { Searching = false, Message = Strings.T("player.find.searchFailed", ("error", Errors.Message(e))) },
    };

    /// <summary>"English": the language searched in, in the language shown.</summary>
    public string LanguageName => TrackLanguages.NameOf(Language) ?? Language;

    /// <summary>"Find subtitles…": the Subtitles panel's row.</summary>
    public static string Row => Strings.T("player.subtitles.find");

    /// <summary>"Find subtitles": the panel the row opens.</summary>
    public static string Title => Strings.T("player.find.title");

    /// <summary>"Language": the panel's row that opens the languages.</summary>
    public static string LanguageRow => Strings.T("player.find.languageRow");

    /// <summary>"Subtitle language": the languages' panel.</summary>
    public static string LanguageTitle => Strings.T("player.find.language");

    public static string SearchingNote => Strings.T("player.find.searching");

    /// <summary>The track is added and shown.</summary>
    public static string Added => Strings.T("player.find.added");

    /// <summary>The result couldn't be added: "These subtitles couldn't be added. No answer in time."</summary>
    public static string NotAdded(Exception e) => Strings.T("player.find.addFailed", ("error", Errors.Message(e)));

    /// <summary>
    /// A result as the list shows it: the release, then its language (Portuguese and Chinese come
    /// in two), whether it was made for this very file, whom it is for, and how often it was downloaded.
    /// </summary>
    static FoundSubtitle Of(SubtitleResult r)
    {
        var language = ItemFormat.LanguageName(r.Language);
        var hint = string.Join(" · ", new[]
        {
            language,
            r.Matched == "hash" ? Strings.T("player.find.madeForFile") : null,
            r.HearingImpaired ? Strings.T("player.find.sdh") : null,
            r.Forced ? Strings.T("player.find.forced") : null,
            r.Downloads > 0 ? Strings.Count("player.find.downloads", r.Downloads) : null,
        }.Where(part => !string.IsNullOrEmpty(part)));
        return new FoundSubtitle(r.Id, string.IsNullOrWhiteSpace(r.Name) ? language ?? r.Id : r.Name.Trim(), hint.Length > 0 ? hint : null);
    }
}
