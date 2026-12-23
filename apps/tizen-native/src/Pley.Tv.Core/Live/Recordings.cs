using System;
using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Ui;

namespace Pley.Tv.Core.Live;

/// <summary>A tab of the Live TV page: the guide, the channels' tiles, or the recordings.</summary>
public enum LiveTab
{
    Guide,
    Channels,
    Recordings,
}

/// <summary>A show of the Recordings view: what isn't a film, by its group.</summary>
/// <param name="Title">Its newest recording's title.</param>
/// <param name="Unwatched">Its episodes not watched.</param>
/// <param name="Latest">Its newest recording, whose picture it shows.</param>
/// <param name="Episodes">Every recording of it that plays, newest first.</param>
public sealed record RecordedShow(string Group, string Title, int Count, int Unwatched, LiveRecording Latest, IReadOnlyList<LiveRecording> Episodes)
{
    public bool Equals(RecordedShow? other) =>
        other != null && Group == other.Group && Title == other.Title && Count == other.Count && Unwatched == other.Unwatched
        && Latest == other.Latest && Episodes.SequenceEqual(other.Episodes);

    public override int GetHashCode() => (Group, Title, Count, Unwatched, Latest.Id).GetHashCode();
}

/// <summary>The Recordings view's rows: Recently recorded, Shows and Films; <see cref="Empty"/> when nothing plays.</summary>
public sealed record RecordingRows(IReadOnlyList<LiveRecording> Recent, IReadOnlyList<RecordedShow> Shows, IReadOnlyList<LiveRecording> Films)
{
    public static readonly RecordingRows None = new RecordingRows(Array.Empty<LiveRecording>(), Array.Empty<RecordedShow>(), Array.Empty<LiveRecording>());

    public bool Empty => Recent.Count == 0 && Shows.Count == 0 && Films.Count == 0;

    /// <summary>The show of <paramref name="group"/>; null once it has nothing that plays.</summary>
    public RecordedShow? Show(string group) => Shows.FirstOrDefault(s => s.Group == group);

    public bool Equals(RecordingRows? other) =>
        other != null && Recent.SequenceEqual(other.Recent) && Shows.SequenceEqual(other.Shows) && Films.SequenceEqual(other.Films);

    public override int GetHashCode() => (Recent.Count, Shows.Count, Films.Count).GetHashCode();
}

/// <summary>A recorded show's own page: its episodes, newest first. <paramref name="Title"/> heads it until they are in.</summary>
public sealed record RecordedShowPage(string Group, string Title) : PageKey;

/// <summary>
/// Live TV's Recordings view, the same in every app (packages/tv/test/fixtures/recordings.json):
/// which recordings it shows and in which rows, where each plays from, and when Live TV shows at all.
/// </summary>
public static class RecordingRules
{
    /// <summary>Recently recorded holds this many.</summary>
    public const int RecentLimit = 20;

    /// <summary>Only a recording done, with its item, plays.</summary>
    public static bool Plays(LiveRecording r) => r.State == "done" && r.ItemId != null;

    /// <summary>Where it plays from: where it was stopped, unless it was watched.</summary>
    public static long StartMs(LiveRecording r) => r.Watched ? 0 : Math.Max(0, r.PositionMs);

    /// <summary>Newest first by start, the later id first on the same start.</summary>
    static IEnumerable<LiveRecording> Newest(IEnumerable<LiveRecording> list) => list.OrderByDescending(r => r.Start).ThenByDescending(r => r.Id);

    /// <summary>
    /// The rows of what plays: the newest <see cref="RecentLimit"/>; the shows (what isn't a film,
    /// grouped), each titled as its newest recording and ordered by it; the films, newest first.
    /// </summary>
    public static RecordingRows Rows(IEnumerable<LiveRecording> recordings)
    {
        var plays = Newest(recordings.Where(Plays)).ToList();
        var shows = plays.Where(r => !r.Film)
            .GroupBy(r => r.Group)
            .Select(g =>
            {
                var episodes = g.ToList();
                return new RecordedShow(g.Key, episodes[0].Title, episodes.Count, episodes.Count(r => !r.Watched), episodes[0], episodes);
            })
            .ToList();
        // Grouping keeps the order each group first came in, which is its newest's.
        return new RecordingRows(plays.Take(RecentLimit).ToList(), shows, plays.Where(r => r.Film).ToList());
    }

    /// <summary>Live TV shows (in the rail) when it has channels or recordings to play.</summary>
    public static bool Shown(bool available, bool hasRecordings) => available || hasRecordings;

    /// <summary>Recordings without channels: the page opens on them alone, without the guide or the channels.</summary>
    public static bool RecordingsOnly(bool available, bool hasRecordings) => !available && hasRecordings;

    /// <summary>
    /// The page's tabs: Guide and Channels with channels, Recordings while there are some (recording
    /// is off until an administrator turns it on); none when Live TV doesn't show.
    /// </summary>
    public static IReadOnlyList<LiveTab> Tabs(bool available, bool hasRecordings)
    {
        if (!available) return hasRecordings ? new[] { LiveTab.Recordings } : Array.Empty<LiveTab>();
        return hasRecordings ? new[] { LiveTab.Guide, LiveTab.Channels, LiveTab.Recordings } : new[] { LiveTab.Guide, LiveTab.Channels };
    }

    /// <summary>The tab the page opens on: the view kept for the profile (Guide or Channels), Recordings without channels; null when Live TV doesn't show.</summary>
    public static LiveTab? Opens(bool available, bool hasRecordings, LiveView kept)
    {
        if (available) return kept == LiveView.Channels ? LiveTab.Channels : LiveTab.Guide;
        return hasRecordings ? (LiveTab?)LiveTab.Recordings : null;
    }

    /// <summary>The episode as Live TV writes it ("S1 E3", "E3"); null when the guide numbers none.</summary>
    static string? Episode(LiveRecording r) => new LiveProgram { Season = r.Season, Episode = r.Episode }.EpisodeLabel;

    static string? Subtitle(LiveRecording r) => string.IsNullOrWhiteSpace(r.Subtitle) ? null : r.Subtitle!.Trim();

    /// <summary>
    /// The line under a recording's title: an episode's number and its subtitle; else the subtitle;
    /// else the channel and when it aired, as Live TV's guide says days and times.
    /// </summary>
    public static string Line(LiveRecording r, long now, LiveClock clock)
    {
        var episode = Episode(r);
        var subtitle = Subtitle(r);
        if (episode != null) return subtitle != null ? $"{episode} · {subtitle}" : episode;
        if (subtitle != null) return subtitle;
        return Join(r.ChannelName, When(r, now, clock));
    }

    /// <summary>
    /// The day it aired, and the time with neither an episode's number nor a subtitle: a news
    /// program's two airings of one day would look the same.
    /// </summary>
    static string When(LiveRecording r, long now, LiveClock clock)
    {
        var day = clock.Day(r.Start, now);
        return Episode(r) == null && Subtitle(r) == null ? Join(day, clock.Time(r.Start)) : day;
    }

    static string Join(params string?[] parts) => string.Join(" · ", parts.Where(s => !string.IsNullOrEmpty(s)));

    /// <summary>The recording's picture: its item's thumbnail (the guide's picture, or a frame of it).</summary>
    public static IReadOnlyList<string> Picture(LiveRecording r, string origin) =>
        r.ItemId is { } id ? new[] { Artwork.Absolute($"/api/items/{id}/images/thumb", origin) } : Array.Empty<string>();

    /// <summary>Stopped part way, and not watched since: it resumes.</summary>
    static bool Resumes(LiveRecording r) => !r.Watched && r.PositionMs > 0;

    /// <summary>A recording's tile in the view: its title and its line, the resume line part way, the watched mark once watched.</summary>
    public static TileModel Tile(LiveRecording r, string origin, long now, LiveClock clock) => Model(r, origin, r.Title, Line(r, now, clock), When(r, now, clock));

    /// <summary>
    /// A recording's tile on its show's page, as an episode's: its episode and subtitle (else its
    /// title), then its channel, when it aired and how long it is (or is left). The length is last: a
    /// line too long for the tile is cut at its end, and the day says more.
    /// </summary>
    public static TileModel EpisodeTile(LiveRecording r, string origin, long now, LiveClock clock)
    {
        var title = Join(Episode(r), Subtitle(r));
        var length = Resumes(r) ? Format.TimeLeft(r.PositionMs, r.DurationMs) : Format.Runtime(r.DurationMs);
        var when = When(r, now, clock);
        return Model(r, origin, title.Length > 0 ? title : r.Title, Join(r.ChannelName, when, length), when);
    }

    /// <param name="when">When it aired: a line that says it after the channel's name keeps it whole, the name cut instead.</param>
    static TileModel Model(LiveRecording r, string origin, string title, string line, string when)
    {
        var state = Resumes(r) ? Format.SpokenTimeLeft(r.PositionMs, r.DurationMs) : r.Watched ? Strings.T("format.tile.watched") : "";
        return new TileModel(
            r.Id,
            title,
            line,
            Picture(r, origin),
            Resumes(r) ? Format.ProgressFraction(r.PositionMs, r.DurationMs) : 0f,
            r.Watched,
            0,
            Array.Empty<string>(),
            string.Join(", ", new[] { title, line, state }.Where(s => s.Length > 0)),
            r.Film ? "movie" : "episode",
            Kept: " · " + when);
    }

    /// <summary>
    /// A show's tile: its newest recording's id and picture, its title, "N episodes", and how many
    /// aren't watched as the count badge (the watched mark once every one is). It is known by its
    /// group, so focus stays on it as its episodes come and go: "show/" before it, as a group can be
    /// a number ("24") and so a recording's id.
    /// </summary>
    public static TileModel Tile(RecordedShow show, string origin)
    {
        var count = LiveText.Episodes(show.Count);
        return new TileModel(
            show.Latest.Id,
            show.Title,
            count,
            Picture(show.Latest, origin),
            0f,
            show.Unwatched == 0,
            show.Unwatched,
            Array.Empty<string>(),
            $"{show.Title}, {count}",
            "show",
            "show/" + show.Group);
    }
}

/// <summary>What the Recordings view shows: loading, failed, or the rows (empty when nothing plays).</summary>
public abstract record RecordingsState
{
    public sealed record Loading : RecordingsState;

    public sealed record Failed(Exception Error) : RecordingsState;

    public sealed record Ready(RecordingRows Rows) : RecordingsState;
}

/// <summary>
/// Live TV's recordings (the Recordings view, and a show's page): asked for once, and again when
/// the server says they changed (<c>live_recordings_changed</c>) or the app refreshes (a playback
/// that ended moved where one resumes). While not <see cref="Showing"/>, a change is only noted and
/// asked for once it shows again. A recording plays its item from <see cref="RecordingRules.StartMs"/>,
/// never through the item's page, whose actions answer 404 for a recording.
/// </summary>
public sealed class RecordingsModel : IDisposable
{
    readonly ILiveSource source;
    readonly IScheduler scheduler;
    readonly List<IDisposable> watches = new List<IDisposable>();
    bool showing = true;
    bool stale;
    int asks;
    bool gone;

    public RecordingsModel(ILiveSource source, IScheduler scheduler)
    {
        this.source = source;
        this.scheduler = scheduler;
        watches.Add(source.OnRecordingsChange(Changed));
        watches.Add(source.OnChange(Changed));
        Load();
    }

    public Signal<RecordingsState> State { get; } = new Signal<RecordingsState>(new RecordingsState.Loading());

    /// <summary>The server's origin: the recordings' pictures are on it.</summary>
    public string Origin => source.Origin;

    /// <summary>Unix seconds now: the day a recording's line names.</summary>
    public long Now => scheduler.Now / 1000;

    /// <summary>A recording to play: the player opens on its item, from where it was stopped.</summary>
    public event Action<PlayRequest>? PlayRequested;

    /// <summary>A show to open: its page lists its episodes.</summary>
    public event Action<RecordedShowPage>? ShowRequested;

    /// <summary>Whether the view shows: a change while it doesn't is asked for once it does.</summary>
    public bool Showing
    {
        get => showing;
        set
        {
            showing = value;
            if (value && stale) Load();
        }
    }

    /// <summary>Asks again after a failure.</summary>
    public void Retry() => Load();

    /// <summary>Plays <paramref name="recording"/>'s item from where it was stopped, unless it was watched.</summary>
    public void Play(LiveRecording recording)
    {
        if (!RecordingRules.Plays(recording)) return;
        var start = RecordingRules.StartMs(recording);
        PlayRequested?.Invoke(new PlayRequest(recording.ItemId!.Value, start, FromStart: start == 0));
    }

    public void Open(RecordedShow show) => ShowRequested?.Invoke(new RecordedShowPage(show.Group, show.Title));

    public void Dispose()
    {
        gone = true;
        foreach (var w in watches) w.Dispose();
        watches.Clear();
    }

    void Changed()
    {
        if (gone) return;
        if (showing) Load();
        else stale = true;
    }

    void Load()
    {
        stale = false;
        var at = ++asks;
        // Asked again with rows shown, they stay until the answer; a failure then leaves them.
        if (State.Value is not RecordingsState.Ready) State.Value = new RecordingsState.Loading();
        Plays.When(scheduler, () => source.Recordings(), list =>
        {
            if (gone || at != asks) return;
            State.Value = new RecordingsState.Ready(RecordingRules.Rows(list));
        }, e =>
        {
            if (gone || at != asks) return;
            if (State.Value is not RecordingsState.Ready) State.Value = new RecordingsState.Failed(e);
        });
    }
}
