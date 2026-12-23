using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Live;
using Pley.Tv.Core.Player;

namespace Pley.Tv.Core.Tests;

/// <summary>
/// A Live TV server in a test (the Android app's FakeLiveTv): a lineup it browses as the server
/// does (a category, a search by name, number or what's on, pages of 100, the page around a
/// channel), a guide, favorites, watching and recordings, with what it was asked.
/// </summary>
sealed class FakeLive : ILiveSource, ILiveServer
{
    public const string Server = "http://192.168.1.20:7539";

    readonly List<Action> listeners = new List<Action>();
    readonly List<Action> recordingListeners = new List<Action>();

    public FakeLive()
    {
        Lineup = new List<LiveChannel>
        {
            new LiveChannel { Id = 1, Name = "Pley News HD", Number = "101", Group = "News", HasGuide = true, Now = Program(1, 0, 4_000_000_000, "The Briefing") },
            new LiveChannel { Id = 2, Name = "Pley Sport", Number = "102", Group = "Sport", HasGuide = true },
            new LiveChannel { Id = 5, Name = "Weather Now", Number = "105", Group = "News" },
        };
        Lineup.AddRange(Enumerable.Range(1, 200).Select(i => new LiveChannel { Id = 1000 + i, Name = $"Filler {i}", Number = $"{1000 + i}", Group = "Filler" }));
    }

    public List<LiveChannel> Lineup { get; }
    public List<long> Recent { get; set; } = new List<long> { 2, 1 };
    public LiveSummary SummaryAnswer { get; set; } = new LiveSummary { Available = true, Allowed = true, Channels = 203 };
    public Dictionary<long, LiveGuide> Guides { get; } = new Dictionary<long, LiveGuide>();
    /// <summary>Guide chunks held until <see cref="AnswerGuides"/>.</summary>
    public bool HoldGuides { get; set; }
    readonly List<(long From, TaskCompletionSource<LiveGuide> Answer)> heldGuides = new List<(long, TaskCompletionSource<LiveGuide>)>();
    public Exception? FavoriteFailure { get; set; }
    public Exception? WatchFailure { get; set; }
    /// <summary>What watching answers as the playlist's address; a keyed one by default.</summary>
    public Func<long, string> WatchUrl { get; set; } = id => $"/api/live/media/pley_mk_{id}/index.m3u8";
    public Exception? PrefetchFailure { get; set; }
    /// <summary>What <see cref="WhyEnded"/> answers: null while sessions go on.</summary>
    public string? Ended { get; set; }
    public LiveTvView View { get; set; } = new LiveTvView();
    public List<string> Sent { get; } = new List<string>();
    public List<string> Left { get; } = new List<string>();
    int sessions;

    public static LiveProgram Program(long channel, long start, long stop, string title) =>
        new LiveProgram { ChannelId = channel, Start = start, Stop = stop, Title = title };

    public string Origin => Server;

    public string ClientId => "tizen-1";

    public string Url(string path) => Server + path;

    /// <summary>How many times the summary was asked for.</summary>
    public int Summaries { get; private set; }

    public Task<LiveSummary> Summary()
    {
        Summaries++;
        return Task.FromResult(SummaryAnswer);
    }

    /// <summary>The recordings the server lists, every state (<see cref="SampleRecordings"/> has some).</summary>
    public List<LiveRecording> RecordingList { get; set; } = new List<LiveRecording>();
    public Exception? RecordingsFailure { get; set; }

    public Task<IReadOnlyList<LiveRecording>> Recordings()
    {
        Sent.Add("recordings");
        if (RecordingsFailure != null) return Task.FromException<IReadOnlyList<LiveRecording>>(RecordingsFailure);
        return Task.FromResult<IReadOnlyList<LiveRecording>>(RecordingList.ToList());
    }

    public IDisposable OnRecordingsChange(Action changed)
    {
        recordingListeners.Add(changed);
        return new Unlisten(() => recordingListeners.Remove(changed));
    }

    /// <summary>The server's <c>live_recordings_changed</c>.</summary>
    public void RecordingsChanged()
    {
        foreach (var l in recordingListeners.ToList()) l();
    }

    /// <summary>
    /// Recordings as the server lists them: two episodes of a show (the first watched, the second
    /// stopped 10 minutes in), a film, a news without numbers or subtitle, one under way and one failed.
    /// </summary>
    public static List<LiveRecording> SampleRecordings() => new List<LiveRecording>
    {
        Recording(1, 1001, "Quiz Night", 1_000, group: "quiznight", season: 1, episode: 1, subtitle: "Pilot", watched: true),
        Recording(2, 1002, "Quiz Night", 5_000, group: "quiznight", season: 1, episode: 2, positionMs: 600_000),
        Recording(3, 1003, "The Long Film", 3_000, group: "thelongfilm", film: true),
        Recording(4, 1004, "Evening News", 4_000, group: "eveningnews"),
        Recording(5, null, "Quiz Night", 9_000, group: "quiznight", season: 1, episode: 3, state: "recording"),
        Recording(6, null, "Old Film", 2_000, group: "oldfilm", film: true, state: "failed"),
    };

    public static LiveRecording Recording(long id, long? itemId, string title, long start, string group = "", int? season = null, int? episode = null,
        string? subtitle = null, bool film = false, long positionMs = 0, bool watched = false, string state = "done") => new LiveRecording
    {
        Id = id,
        State = state,
        ItemId = itemId,
        Title = title,
        Subtitle = subtitle,
        Season = season,
        Episode = episode,
        Start = start,
        ChannelName = "Pley News HD",
        Film = film,
        Group = group,
        PositionMs = positionMs,
        Watched = watched,
        DurationMs = state == "done" ? (long?)1_800_000 : null,
    };

    public Task<LiveGroups> Groups()
    {
        Sent.Add("groups");
        var groups = Lineup.GroupBy(c => c.Group).Select(g => new LiveGroup { Name = g.Key, Label = g.Key, Count = g.Count() }).ToList();
        groups.Add(new LiveGroup { Name = "UK| Sport", Region = "UK", Label = "Sport" });
        groups.Add(new LiveGroup { Name = "UK| News", Region = "UK", Label = "News" });
        return Task.FromResult(new LiveGroups { Total = Lineup.Count, Favorites = Lineup.Count(c => c.Favorite), Recent = Recent.Count, Groups = groups });
    }

    IReadOnlyList<LiveChannel> Of(LiveCategory category, string query)
    {
        IEnumerable<LiveChannel> list = category switch
        {
            LiveCategory.Favorites => Lineup.Where(c => c.Favorite),
            LiveCategory.Recent => Recent.Select(id => Lineup.First(c => c.Id == id)),
            LiveCategory.Group g => Lineup.Where(c => c.Group == g.Name),
            _ => Lineup,
        };
        var q = query.Trim();
        if (q.Length > 0)
            list = list.Where(c => c.Name.IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0 || (c.Number ?? "").StartsWith(q, StringComparison.Ordinal)
                || (c.Now?.Title ?? "").IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0);
        return list.ToList();
    }

    public Task<LiveChannelPage> Page(LiveCategory category, string query, int page)
    {
        Sent.Add($"page {category.Key} {query.Trim()} {page}");
        var all = Of(category, query);
        return Task.FromResult(new LiveChannelPage { Total = all.Count, Offset = page * LiveRules.Page, Channels = all.Skip(page * LiveRules.Page).Take(LiveRules.Page).ToList() });
    }

    /// <summary>The pages around a channel wait for <see cref="AnswerAround"/>: a channel step's neighbor found late.</summary>
    public bool HoldAround { get; set; }
    readonly List<(LiveChannelPage Page, TaskCompletionSource<LiveChannelPage> Answer)> heldAround = new List<(LiveChannelPage, TaskCompletionSource<LiveChannelPage>)>();

    public Task<LiveChannelPage> Around(LiveCategory category, long channelId)
    {
        var all = Of(category, "");
        var at = all.Select((c, i) => (c, i)).FirstOrDefault(x => x.c.Id == channelId);
        var page = at.c == null ? 0 : at.i / LiveRules.Page;
        var answer = new LiveChannelPage { Total = all.Count, Offset = page * LiveRules.Page, Channels = all.Skip(page * LiveRules.Page).Take(LiveRules.Page).ToList() };
        if (!HoldAround) return Task.FromResult(answer);
        var held = new TaskCompletionSource<LiveChannelPage>();
        heldAround.Add((answer, held));
        return held.Task;
    }

    public void AnswerAround()
    {
        HoldAround = false;
        foreach (var (page, answer) in heldAround.ToList())
        {
            heldAround.Remove((page, answer));
            answer.SetResult(page);
        }
    }

    public Task<LiveChannel> Channel(long channelId) => Task.FromResult(Lineup.First(c => c.Id == channelId));

    public Task<LiveGuide> Guide(long from, IReadOnlyList<long> ids)
    {
        Sent.Add($"guide {from} {ids.Count}");
        if (HoldGuides)
        {
            var answer = new TaskCompletionSource<LiveGuide>();
            heldGuides.Add((from, answer));
            return answer.Task;
        }
        return Task.FromResult(Guides.TryGetValue(from, out var g) ? g : new LiveGuide { From = from, To = from + LiveRules.GuideChunkS });
    }

    public void AnswerGuides()
    {
        HoldGuides = false;
        foreach (var (from, answer) in heldGuides.ToList())
        {
            heldGuides.Remove((from, answer));
            answer.SetResult(Guides.TryGetValue(from, out var g) ? g : new LiveGuide { From = from, To = from + LiveRules.GuideChunkS });
        }
    }

    public Task<LiveChannel?> Numbered(string number) => Task.FromResult(Lineup.FirstOrDefault(c => c.Number == number));

    public Task SetFavorite(long channelId, bool favorite)
    {
        Sent.Add($"favorite {channelId} {favorite}");
        if (FavoriteFailure != null) return Task.FromException(FavoriteFailure);
        var i = Lineup.FindIndex(c => c.Id == channelId);
        Lineup[i] = Lineup[i] with { Favorite = favorite };
        return Task.CompletedTask;
    }

    public LiveTvView Kept() => View;

    public void Keep(string? category = null, string? view = null, long? channel = null) =>
        View = new LiveTvView(category ?? View.Category, view ?? View.View, channel ?? View.Channel);

    public IDisposable OnChange(Action changed)
    {
        listeners.Add(changed);
        return new Unlisten(() => listeners.Remove(changed));
    }

    public void Changed()
    {
        foreach (var l in listeners.ToList()) l();
    }

    /// <summary>What each watch said the player obeys from the remote, in order.</summary>
    public List<IReadOnlyList<string>> Controls { get; } = new List<IReadOnlyList<string>>();

    public Task<LiveWatching> Watch(long channelId, long? takeOver, IReadOnlyList<string> controls, CancellationToken cancel)
    {
        Controls.Add(controls);
        Sent.Add(takeOver == null ? $"watch {channelId} {ClientId}" : $"watch {channelId} {ClientId} take {takeOver}");
        if (WatchFailure != null) return Task.FromException<LiveWatching>(WatchFailure);
        return Task.FromResult(new LiveWatching { SessionId = $"s{++sessions}", Url = WatchUrl(channelId) });
    }

    public Task Prefetch(string url, int timeoutMs, CancellationToken cancel)
    {
        Sent.Add($"prefetch {url}");
        return PrefetchFailure != null ? Task.FromException(PrefetchFailure) : Task.CompletedTask;
    }

    public Task<string?> WhyEnded(string session) => Task.FromResult(Ended);

    /// <summary>Where the channel's stream.ts is handed on; null (none, HLS only) by default.</summary>
    public Func<long, string?> StreamAt { get; set; } = _ => null;

    /// <summary>What <see cref="Plan"/> answers; held until <see cref="AnswerPlan"/> while <see cref="HoldPlan"/>.</summary>
    public LivePlan? PlanAnswer { get; set; }
    public bool HoldPlan { get; set; }
    TaskCompletionSource<LivePlan?>? heldPlan;

    public string? Stream(long channelId, string clientId)
    {
        var url = StreamAt(channelId);
        if (url != null) Sent.Add($"stream {channelId} {clientId}");
        return url;
    }

    public void EndStream() => Sent.Add("end stream");

    public Task<LivePlan?> Plan(string session)
    {
        Sent.Add($"plan {session}");
        if (!HoldPlan) return Task.FromResult(PlanAnswer);
        heldPlan = new TaskCompletionSource<LivePlan?>();
        return heldPlan.Task;
    }

    public void AnswerPlan(LivePlan? plan) => heldPlan!.SetResult(plan);

    public void Leave(string session) => Left.Add(session);

    readonly List<Action<ServerEvent>> hearers = new List<Action<ServerEvent>>();

    public IDisposable OnEvent(Action<ServerEvent> listener)
    {
        hearers.Add(listener);
        return new Unlisten(() => hearers.Remove(listener));
    }

    /// <summary>One of the server's events, to every player listening.</summary>
    public void Emit(ServerEvent e)
    {
        foreach (var h in hearers.ToList()) h(e);
    }

    /// <summary>The server's <c>live_taken_over</c>: someone took over <paramref name="channelId"/>'s connection.</summary>
    public void TakeOver(long channelId, string? message) => Emit(new ServerEvent { Type = "live_taken_over", ChannelId = channelId, Message = message });

    /// <summary>The players listening for the server's events (a take-over among them).</summary>
    public int TakeOverListeners => hearers.Count;

    public string LastWatch => Sent.Last(s => s.StartsWith("watch", StringComparison.Ordinal));

    sealed class Unlisten : IDisposable
    {
        readonly Action undo;

        public Unlisten(Action undo) => this.undo = undo;

        public void Dispose() => undo();
    }
}

/// <summary>The TV's player in a test: what it was asked, and the events a test makes it send.</summary>
sealed class FakeEngine : IMediaEngine
{
    public event Action<EngineStatus>? StatusChanged;
    public event Action? Started;
    public event Action<bool>? PlayingChanged;
    public event Action<EngineError>? Failed;

    public List<string> Calls { get; } = new List<string>();
    public EngineSource? Source { get; private set; }
    public bool Released { get; private set; }
    public long PositionMs { get; set; }
    public long DurationMs { get; set; }
    public long BufferedMs { get; set; }
    public bool Playing { get; private set; }
    public bool? HasVideo { get; set; } = true;

    public void Prepare(EngineSource source, bool play)
    {
        Source = source;
        PositionMs = source.StartMs;
        Calls.Add($"prepare {source.Url} {(play ? "play" : "paused")}");
    }

    public void Play()
    {
        Calls.Add("play");
        SetPlaying(true);
    }

    public void Pause()
    {
        Calls.Add("pause");
        SetPlaying(false);
    }

    public void SeekTo(long ms)
    {
        Calls.Add($"seek {ms}");
        PositionMs = ms;
    }

    public void Stop()
    {
        Calls.Add("stop");
        Playing = false;
    }

    public void Release()
    {
        Calls.Add("release");
        Released = true;
    }

    public void SetPlaying(bool playing)
    {
        if (Playing == playing) return;
        Playing = playing;
        PlayingChanged?.Invoke(playing);
    }

    public void Status(EngineStatus status) => StatusChanged?.Invoke(status);

    public void Start()
    {
        Started?.Invoke();
        SetPlaying(true);
    }

    public void Fail(EngineError error) => Failed?.Invoke(error);
}
