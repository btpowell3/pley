using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Live;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>Live TV's Recordings view: the rules every app shares (packages/tv/test/fixtures/recordings.json).</summary>
public class RecordingRulesTests
{
    static readonly JsonElement Fixture = Fixtures.Load("recordings");

    public static IEnumerable<object[]> Cases() =>
        Fixture.GetProperty("cases").EnumerateArray().Select(c => new object[] { c.GetProperty("name").GetString()!, c.GetRawText() });

    public static IEnumerable<object[]> LiveCases() =>
        Fixture.GetProperty("live").EnumerateArray().Select(c => new object[] { c.GetProperty("name").GetString()!, c.GetRawText() });

    /// <summary>A list of ids as one string, to compare with the case named.</summary>
    static string Ids(JsonElement list) => Line(list.EnumerateArray().Select(e => e.GetInt64()));

    static string Line<T>(IEnumerable<T> values) => string.Join(", ", values);

    [Fact]
    public void Recently_recorded_holds_as_many_as_every_app_has()
    {
        Assert.Equal(RecordingRules.RecentLimit, Fixture.GetProperty("recent_limit").GetInt32());
    }

    [Theory]
    [MemberData(nameof(Cases))]
    public void The_rows_and_where_each_plays_from_are_the_fixtures(string name, string json)
    {
        var c = JsonDocument.Parse(json).RootElement;
        var recordings = JsonSerializer.Deserialize<List<LiveRecording>>(c.GetProperty("recordings").GetRawText(), ApiJson.Options)!;
        var expected = c.GetProperty("out");
        var rows = RecordingRules.Rows(recordings);

        Assert.Equal((name, "recent", Ids(expected.GetProperty("recent"))), (name, "recent", Line(rows.Recent.Select(r => r.Id))));
        Assert.Equal((name, "films", Ids(expected.GetProperty("films"))), (name, "films", Line(rows.Films.Select(r => r.Id))));
        var shows = expected.GetProperty("shows").EnumerateArray().Select(s =>
            $"{s.GetProperty("group").GetString()} “{s.GetProperty("title").GetString()}” {s.GetProperty("count").GetInt32()} {s.GetProperty("unwatched").GetInt32()} "
            + $"{s.GetProperty("latest").GetInt64()} [{Ids(s.GetProperty("episodes"))}]");
        Assert.Equal((name, "shows", Line(shows)),
            (name, "shows", Line(rows.Shows.Select(s => $"{s.Group} “{s.Title}” {s.Count} {s.Unwatched} {s.Latest.Id} [{Line(s.Episodes.Select(r => r.Id))}]"))));
        var starts = expected.GetProperty("start_ms").EnumerateObject().Select(p => (Id: long.Parse(p.Name, CultureInfo.InvariantCulture), Ms: p.Value.GetInt64()));
        Assert.Equal((name, "start_ms", Line(starts.OrderBy(p => p.Id))),
            (name, "start_ms", Line(recordings.Where(RecordingRules.Plays).Select(r => (Id: r.Id, Ms: RecordingRules.StartMs(r))).OrderBy(p => p.Id))));
        Assert.Equal((name, "empty", expected.GetProperty("empty").GetBoolean()), (name, "empty", rows.Empty));
    }

    [Theory]
    [MemberData(nameof(LiveCases))]
    public void When_Live_TV_shows_and_which_view_it_opens_on_are_the_fixtures(string name, string json)
    {
        var c = JsonDocument.Parse(json).RootElement;
        var available = c.GetProperty("available").GetBoolean();
        var hasRecordings = c.GetProperty("has_recordings").GetBoolean();
        var expected = c.GetProperty("out");
        Assert.Equal((name, expected.GetProperty("shown").GetBoolean()), (name, RecordingRules.Shown(available, hasRecordings)));
        Assert.Equal((name, Line(expected.GetProperty("views").EnumerateArray().Select(v => v.GetString()))),
            (name, Line(RecordingRules.Tabs(available, hasRecordings).Select(t => t.ToString().ToLowerInvariant()))));
        foreach (var kept in new[] { LiveView.Guide, LiveView.Channels })
        {
            var opens = expected.GetProperty("opens");
            LiveTab? wanted = opens.ValueKind == JsonValueKind.Null ? null
                : opens.GetString() == "kept" ? kept == LiveView.Channels ? LiveTab.Channels : LiveTab.Guide
                : LiveTab.Recordings;
            Assert.Equal((name, kept, wanted), (name, kept, RecordingRules.Opens(available, hasRecordings, kept)));
        }
    }

    [Fact]
    public void The_summary_says_whether_there_are_recordings_and_an_older_server_says_none()
    {
        var summary = JsonSerializer.Deserialize<LiveSummary>(
            """{"available":false,"allowed":true,"channels":0,"sources":0,"recent":[],"can_record":true,"has_recordings":true,"why_not_record":null}""", ApiJson.Options)!;
        Assert.True(summary.HasRecordings);
        Assert.False(summary.Available);
        var older = JsonSerializer.Deserialize<LiveSummary>("""{"available":true,"allowed":true,"channels":3,"sources":1,"recent":[]}""", ApiJson.Options)!;
        Assert.False(older.HasRecordings);
    }

    [Fact]
    public void A_recording_reads_past_what_the_app_doesnt_use()
    {
        var r = JsonSerializer.Deserialize<LiveRecording>("""
            {"id":7,"channel_id":null,"channel_name":"Pley News HD","title":"The Briefing","subtitle":null,"description":null,"categories":[],
             "season":null,"episode":4,"start":100,"stop":200,"padding_before":60,"padding_after":180,"state":"done","reason":"interrupted",
             "conflict":false,"waiting":false,"bytes":5,"item_id":70,"position_ms":null,"watched":false,"duration_ms":null,"mine":true,
             "series":false,"keep":false,"expires_at":null,"film":false,"group":"thebriefing","owners":[{"user_id":1,"username":"a","series":false,"keep":true}],
             "something_newer":{"a":1}}
            """, ApiJson.Options)!;
        Assert.Equal(7, r.Id);
        Assert.Equal(70L, r.ItemId);
        Assert.Null(r.Season);
        Assert.Equal(4, r.Episode);
        Assert.Equal(0, r.PositionMs);
        Assert.Null(r.DurationMs);
        Assert.Equal("thebriefing", r.Group);
        Assert.True(RecordingRules.Plays(r));
        Assert.False(RecordingRules.Plays(r with { ItemId = null }));
        Assert.False(RecordingRules.Plays(r with { State = "missing" }));
    }

    [Fact]
    public void A_tile_says_the_episode_and_its_subtitle_else_the_subtitle_else_the_channel_and_when_it_aired()
    {
        const long now = 1_761_825_600; // 30 Oct 2025, 12:00 UTC
        var clock = new LiveClock(CultureInfo.GetCultureInfo("en-GB"), TimeZoneInfo.Utc);
        var episode = FakeLive.Recording(2, 1002, "Quiz Night", now - 3_600, season: 1, episode: 2, subtitle: "The Final", positionMs: 600_000);
        Assert.Equal("S1 E2 · The Final", RecordingRules.Line(episode, now, clock));
        Assert.Equal("S1 E2", RecordingRules.Line(episode with { Subtitle = " " }, now, clock));
        Assert.Equal("E2", RecordingRules.Line(episode with { Season = null, Subtitle = null }, now, clock));
        Assert.Equal("The Final", RecordingRules.Line(episode with { Episode = null }, now, clock));
        Assert.Equal("The Final", RecordingRules.Line(episode with { Season = null, Episode = null }, now, clock));
        Assert.Equal("Pley News HD · Today · 11:00", RecordingRules.Line(episode with { Season = null, Episode = null, Subtitle = null }, now, clock));
        Assert.Equal("Pley News HD · Yesterday · 12:00", RecordingRules.Line(episode with { Season = null, Episode = null, Subtitle = null, Start = now - 86_400 }, now, clock));

        var tile = RecordingRules.Tile(episode, FakeLive.Server, now, clock);
        Assert.Equal("Quiz Night", tile.Title);
        Assert.Equal("S1 E2 · The Final", tile.Subtitle);
        Assert.Equal("Quiz Night, S1 E2 · The Final, 20 minutes left", tile.Description);
        Assert.Equal(new[] { FakeLive.Server + "/api/items/1002/images/thumb" }, tile.Images);
        // Stopped part way: the resume line; watched: the mark, and no line.
        Assert.Equal(1f / 3, tile.Progress, 3);
        Assert.False(tile.Watched);
        var watched = RecordingRules.Tile(episode with { Watched = true }, FakeLive.Server, now, clock);
        Assert.True(watched.Watched);
        Assert.Equal(0f, watched.Progress);
        Assert.Equal(0f, RecordingRules.Tile(episode with { PositionMs = 0 }, FakeLive.Server, now, clock).Progress);

        // On its show's page, as an episode: what it is, then the channel, the day and how long.
        var onPage = RecordingRules.EpisodeTile(episode, FakeLive.Server, now, clock);
        Assert.Equal("S1 E2 · The Final", onPage.Title);
        Assert.Equal("Pley News HD · Today · 20 min left", onPage.Subtitle);
        var plain = RecordingRules.EpisodeTile(episode with { Season = null, Episode = null, Subtitle = null, PositionMs = 0 }, FakeLive.Server, now, clock);
        Assert.Equal("Quiz Night", plain.Title);
        Assert.Equal("Pley News HD · Today · 11:00 · 30 min", plain.Subtitle);
    }

    [Fact]
    public void Two_airings_of_a_day_are_told_apart_by_their_time_and_the_tile_never_cuts_it()
    {
        const long now = 1_761_825_600; // 30 Oct 2025, 12:00 UTC
        var clock = new LiveClock(CultureInfo.GetCultureInfo("en-US"), TimeZoneInfo.Utc);
        var early = FakeLive.Recording(1, 1001, "The World Tonight", now + 4_020);
        var late = early with { Id = 2, ItemId = 1002, Start = now + 4_740 };
        // A tile as wide as so many letters.
        string Shown(LiveRecording r, int width, bool onPage = false)
        {
            string Fit(string text, string beside)
            {
                var room = width - beside.Length;
                return text.Length <= room ? text : text.Substring(0, room - 1).TrimEnd() + "…";
            }
            var tile = onPage ? RecordingRules.EpisodeTile(r, FakeLive.Server, now, clock) : RecordingRules.Tile(r, FakeLive.Server, now, clock);
            return Caption.Fit(tile.Subtitle, tile.Kept, Fit);
        }
        Assert.Equal("Pley News HD · Today · 1:07 PM", Shown(early, 60));
        Assert.Equal("Pley News HD · Today · 1:19 PM", Shown(late, 60));
        Assert.Equal("Pley New… · Today · 1:07 PM", Shown(early, 27));
        Assert.Equal("Pley New… · Today · 1:19 PM", Shown(late, 27));

        // On its show's page the length goes first, then the end of the channel's name.
        Assert.Equal("Pley News HD · Today · 1:19 PM · 30 min", Shown(late, 60, onPage: true));
        // Never cut to a bare number.
        Assert.Equal("Pley News HD · Today · 1:19 PM", Shown(late, 36, onPage: true));
        Assert.Equal("Pley News HD · Today · 1:19 PM", Shown(late, 33, onPage: true));
        Assert.Equal("Pley News HD · Today · 1:19 PM", Shown(late, 30, onPage: true));
        Assert.Equal("Pley New… · Today · 1:19 PM", Shown(late, 27, onPage: true));

        // One with a number or a subtitle keeps its line, and a season alone is no number.
        Assert.Equal("E2", Shown(late with { Episode = 2 }, 60));
        Assert.Equal("Late Edition", Shown(late with { Subtitle = "Late Edition" }, 60));
        Assert.Equal("Pley News HD · Today · 30 min", Shown(late with { Episode = 2 }, 60, onPage: true));
        Assert.Equal("Pley News HD · Today · 30 min", Shown(late with { Subtitle = "Late Edition" }, 60, onPage: true));
        Assert.Equal("Pley News HD · Today · 1:19 PM", Shown(late with { Season = 2 }, 60));
    }

    [Fact]
    public void A_shows_tile_has_its_newest_picture_its_episodes_and_those_not_watched()
    {
        var show = RecordingRules.Rows(FakeLive.SampleRecordings()).Shows[0];
        var tile = RecordingRules.Tile(show, FakeLive.Server);
        Assert.Equal("Quiz Night", tile.Title);
        Assert.Equal("2 episodes", tile.Subtitle);
        Assert.Equal(1, tile.Unwatched);
        Assert.False(tile.Watched);
        Assert.Equal(new[] { FakeLive.Server + "/api/items/1002/images/thumb" }, tile.Images);
        Assert.Equal("1 episode", RecordingRules.Tile(RecordingRules.Rows(FakeLive.SampleRecordings()).Shows[1], FakeLive.Server).Subtitle);
    }

    [Fact]
    public void A_shows_tile_is_known_by_its_show_as_its_episodes_come_and_go()
    {
        static string Name(IEnumerable<LiveRecording> list) => RecordingRules.Tile(RecordingRules.Rows(list).Show("24")!, FakeLive.Server).Name;
        var first = FakeLive.Recording(24, 1024, "24", 1_000, group: "24", season: 1, episode: 1);
        var second = FakeLive.Recording(25, 1025, "24", 2_000, group: "24", season: 1, episode: 2);
        var one = Name(new[] { first });
        // A new episode, and that one alone once the older is deleted.
        Assert.Equal(one, Name(new[] { first, second }));
        Assert.Equal(one, Name(new[] { second }));
        // Never a recording's own, though the show's title is the first one's id.
        var tile = RecordingRules.Tile(first, FakeLive.Server, 2_000, new LiveClock());
        Assert.Equal("24", tile.Name);
        Assert.NotEqual(tile.Name, one);
    }
}

/// <summary>The Recordings view in Live TV, and a recorded show's page.</summary>
public class RecordingsModelTests
{
    readonly FakeLive live = new FakeLive
    {
        RecordingList = FakeLive.SampleRecordings(),
        SummaryAnswer = new LiveSummary { Allowed = true, Available = true, HasRecordings = true, Channels = 203 },
    };
    readonly FakeScheduler scheduler = new FakeScheduler();

    static RecordingRows Rows(RecordingsModel model) => Assert.IsType<RecordingsState.Ready>(model.State.Value).Rows;

    static bool ChannelCall(string sent) => sent.StartsWith("page", StringComparison.Ordinal) || sent.StartsWith("guide", StringComparison.Ordinal) || sent == "groups";

    [Fact]
    public void Live_TV_shows_in_the_rail_with_recordings_alone_and_takes_no_channels_then()
    {
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = false, HasRecordings = true };
        var entry = new LiveTvEntry(live, scheduler);
        Assert.True(entry.Shown.Value);
        // The remotes aren't told this TV takes channels.
        Assert.Equal(0, entry.Channels.Value);
        Assert.Equal(live.SummaryAnswer, entry.Last);
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = false };
        entry.Refresh();
        Assert.False(entry.Shown.Value);
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = true, Channels = 3 };
        entry.Refresh();
        Assert.True(entry.Shown.Value);
        Assert.Equal(3, entry.Channels.Value);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public void With_recordings_alone_Live_TV_opens_on_them_and_asks_for_no_channels_or_guide(bool summaryKnown)
    {
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = false, HasRecordings = true };
        live.View = new LiveTvView("all", "Channels", 2);
        var vm = new LiveTvModel(live, scheduler, summaryKnown ? live.SummaryAnswer : null);
        Assert.Equal(LiveTab.Recordings, vm.State.Value.Tab);
        Assert.Equal(new[] { LiveTab.Recordings }, vm.State.Value.Tabs);
        Assert.Equal(new[] { "recordings" }, live.Sent);
        Assert.Equal(new[] { 2L, 4L, 3L, 1L }, Rows(vm.Recordings).Recent.Select(r => r.Id));

        // Guide and Channels aren't there to pick, and the view kept stays as it was.
        vm.SetView(LiveView.Guide);
        Assert.Equal(LiveTab.Recordings, vm.State.Value.Tab);
        Assert.Equal("Channels", live.View.View);
        scheduler.Advance(LiveTvModel.TickMs * 5);
        live.Changed();
        vm.Returned();
        Assert.DoesNotContain(live.Sent, ChannelCall);

        // Channels come: the page stays on the recordings, with the other tabs now, and the channels are asked for.
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = true, HasRecordings = true, Channels = 203 };
        live.Changed();
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels, LiveTab.Recordings }, vm.State.Value.Tabs);
        Assert.Equal(LiveTab.Recordings, vm.State.Value.Tab);
        Assert.Contains("page all  0", live.Sent);
        vm.SetView(LiveView.Guide);
        Assert.Equal(LiveTab.Guide, vm.State.Value.Tab);
        vm.Dispose();
    }

    [Fact]
    public void With_channels_Live_TV_opens_on_the_view_kept_and_never_keeps_Recordings()
    {
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = true, HasRecordings = true, Channels = 203 };
        live.View = new LiveTvView(null, "Channels", null);
        var vm = new LiveTvModel(live, scheduler, live.SummaryAnswer);
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels, LiveTab.Recordings }, vm.State.Value.Tabs);
        Assert.Equal(LiveTab.Channels, vm.State.Value.Tab);
        Assert.Contains("page all  0", live.Sent);
        // The recordings are asked for when their view first shows.
        Assert.DoesNotContain("recordings", live.Sent);

        vm.ShowRecordings();
        Assert.Equal(LiveTab.Recordings, vm.State.Value.Tab);
        Assert.Equal(LiveView.Channels, vm.State.Value.View);
        Assert.Equal("Channels", live.View.View);
        Assert.Single(live.Sent, "recordings");
        vm.Dispose();

        // Back on Live TV, it opens on the view kept.
        var again = new LiveTvModel(live, scheduler, live.SummaryAnswer);
        Assert.Equal(LiveTab.Channels, again.State.Value.Tab);
        again.ShowRecordings();
        again.SetView(LiveView.Guide);
        Assert.Equal(LiveTab.Guide, again.State.Value.Tab);
        Assert.False(again.State.Value.Recordings);
        Assert.Equal("Guide", live.View.View);
        again.Dispose();

        // With recordings none of which plays yet, the view is there, and empty.
        live.RecordingList = FakeLive.SampleRecordings().Where(r => !RecordingRules.Plays(r)).ToList();
        var none = new LiveTvModel(live, scheduler, live.SummaryAnswer);
        Assert.Equal(LiveTab.Guide, none.State.Value.Tab);
        Assert.Equal(3, none.State.Value.Tabs.Count);
        none.ShowRecordings();
        Assert.True(Rows(none.Recordings).Empty);
        none.Dispose();
    }

    [Fact]
    public void The_Recordings_tab_comes_with_the_first_recording_and_goes_with_the_last_back_to_the_view_kept()
    {
        var some = live.SummaryAnswer;
        var without = some with { HasRecordings = false };
        live.SummaryAnswer = without;
        live.View = new LiveTvView(null, "Channels", null);
        var vm = new LiveTvModel(live, scheduler, live.SummaryAnswer);
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels }, vm.State.Value.Tabs);
        // Without the tab, there is nothing to show.
        vm.ShowRecordings();
        Assert.Equal(LiveTab.Channels, vm.State.Value.Tab);
        Assert.DoesNotContain("recordings", live.Sent);

        live.SummaryAnswer = some;
        live.RecordingsChanged();
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels, LiveTab.Recordings }, vm.State.Value.Tabs);
        Assert.Equal(LiveTab.Channels, vm.State.Value.Tab);
        vm.ShowRecordings();
        Assert.Equal(LiveTab.Recordings, vm.State.Value.Tab);

        // The last one goes while it shows: the view kept, and no more asked of the recordings.
        live.SummaryAnswer = without;
        live.RecordingList = new List<LiveRecording>();
        live.RecordingsChanged();
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels }, vm.State.Value.Tabs);
        Assert.Equal(LiveTab.Channels, vm.State.Value.Tab);
        Assert.Equal("Channels", live.View.View);
        Assert.Single(live.Sent, "recordings");

        // Recordings again: the tab comes back, and the page stays where it is.
        live.SummaryAnswer = some;
        live.RecordingList = FakeLive.SampleRecordings();
        live.RecordingsChanged();
        Assert.Equal(3, vm.State.Value.Tabs.Count);
        Assert.Equal(LiveTab.Channels, vm.State.Value.Tab);
        vm.ShowRecordings();
        Assert.Equal(4, Rows(vm.Recordings).Recent.Count);
        vm.Dispose();
    }

    [Fact]
    public void The_last_recording_gone_without_channels_the_page_says_there_are_none()
    {
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = false, HasRecordings = true };
        var vm = new LiveTvModel(live, scheduler, live.SummaryAnswer);
        Assert.Equal(new[] { LiveTab.Recordings }, vm.State.Value.Tabs);
        live.SummaryAnswer = new LiveSummary { Allowed = true, Available = false };
        live.RecordingList = new List<LiveRecording>();
        live.RecordingsChanged();
        Assert.Equal(new[] { LiveTab.Guide, LiveTab.Channels }, vm.State.Value.Tabs);
        Assert.Equal(LiveTab.Guide, vm.State.Value.Tab);
        // The channels are asked for: their page says why nothing shows.
        Assert.Contains("page all  0", live.Sent);
        vm.Dispose();
    }

    [Fact]
    public void Recordings_kept_as_the_view_are_read_as_before_and_the_guide_opens()
    {
        live.View = new LiveTvView(null, "Recordings", null);
        var vm = new LiveTvModel(live, scheduler);
        Assert.Equal(LiveView.Guide, vm.State.Value.View);
        Assert.Equal(LiveTab.Guide, vm.State.Value.Tab);
        vm.Dispose();
    }

    [Fact]
    public void A_recording_plays_its_item_from_where_it_was_stopped_and_never_opens_its_page()
    {
        var vm = new LiveTvModel(live, scheduler);
        vm.ShowRecordings();
        var played = new List<PlayRequest>();
        var opened = new List<RecordedShowPage>();
        vm.Recordings.PlayRequested += played.Add;
        vm.Recordings.ShowRequested += opened.Add;
        var rows = Rows(vm.Recordings);

        vm.Recordings.Play(rows.Recent[0]);
        Assert.Equal(new PlayRequest(1002, 600_000, FromStart: false), played.Last());
        // Watched: from the start, wherever it was stopped.
        vm.Recordings.Play(rows.Shows[0].Episodes[1] with { PositionMs = 5_000 });
        Assert.Equal(new PlayRequest(1001, 0, FromStart: true), played.Last());
        vm.Recordings.Play(rows.Films[0]);
        Assert.Equal(new PlayRequest(1003, 0, FromStart: true), played.Last());
        // One under way doesn't play.
        vm.Recordings.Play(live.RecordingList.First(r => r.State == "recording"));
        Assert.Equal(3, played.Count);
        Assert.Empty(opened);
        vm.Dispose();
    }

    [Fact]
    public void A_show_opens_its_page_which_lists_its_episodes_newest_first_and_plays_them()
    {
        var view = new RecordingsModel(live, scheduler);
        var opened = new List<RecordedShowPage>();
        view.ShowRequested += opened.Add;
        var show = Rows(view).Shows[0];
        view.Open(show);
        Assert.Equal(new RecordedShowPage("quiznight", "Quiz Night"), opened.Single());

        var page = new RecordingsModel(live, scheduler);
        var played = new List<PlayRequest>();
        page.PlayRequested += played.Add;
        var shown = Rows(page).Show("quiznight")!;
        Assert.Equal("Quiz Night", shown.Title);
        Assert.Equal(new[] { 2L, 1L }, shown.Episodes.Select(r => r.Id));
        page.Play(shown.Episodes[0]);
        Assert.Equal(new PlayRequest(1002, 600_000, FromStart: false), played.Single());

        // Its recordings deleted on the web: the page has nothing to list.
        live.RecordingList.RemoveAll(r => r.Group == "quiznight");
        live.RecordingsChanged();
        Assert.Null(Rows(page).Show("quiznight"));
        view.Dispose();
        page.Dispose();
    }

    [Fact]
    public void The_servers_event_asks_again_while_the_view_shows_and_refreshes_the_summary_in_any_case()
    {
        var vm = new LiveTvModel(live, scheduler);
        vm.ShowRecordings();
        int Asked() => live.Sent.Count(s => s == "recordings");
        Assert.Equal(1, Asked());
        var summaries = live.Summaries;

        live.RecordingList.Add(FakeLive.Recording(9, 1009, "Late Film", 8_000, group: "latefilm", film: true));
        live.RecordingsChanged();
        Assert.Equal(2, Asked());
        Assert.Equal(summaries + 1, live.Summaries);
        Assert.Equal(9, Rows(vm.Recordings).Recent[0].Id);

        // On the guide, the change waits for the view to show again.
        vm.SetView(LiveView.Guide);
        live.RecordingsChanged();
        Assert.Equal(2, Asked());
        Assert.Equal(summaries + 2, live.Summaries);
        vm.ShowRecordings();
        Assert.Equal(3, Asked());
        vm.Dispose();

        // Gone, it hears nothing.
        live.RecordingsChanged();
        Assert.Equal(3, Asked());
    }

    [Fact]
    public void Nothing_that_plays_is_empty_and_a_failure_says_so_until_tried_again()
    {
        live.RecordingList = FakeLive.SampleRecordings().Where(r => !RecordingRules.Plays(r)).ToList();
        var empty = new RecordingsModel(live, scheduler);
        Assert.True(Rows(empty).Empty);
        empty.Dispose();

        live.RecordingList = FakeLive.SampleRecordings();
        live.RecordingsFailure = new InvalidOperationException("no");
        var view = new RecordingsModel(live, scheduler);
        Assert.Same(live.RecordingsFailure, Assert.IsType<RecordingsState.Failed>(view.State.Value).Error);
        live.RecordingsFailure = null;
        view.Retry();
        Assert.Equal(4, Rows(view).Recent.Count);

        // Asked again and failing, the rows shown stay.
        live.RecordingsFailure = new InvalidOperationException("no");
        live.RecordingsChanged();
        Assert.Equal(4, Rows(view).Recent.Count);
        view.Dispose();
    }

    [Fact]
    public void A_failure_says_the_server_is_out_of_reach_else_that_the_recordings_didnt_load()
    {
        var away = LiveText.RecordingsMessage(new NetworkException(NetworkFailure.NoAnswerInTime));
        Assert.Equal("Can't reach your server", away.Title);
        Assert.Equal("No answer in time. Check that the server is on and that this device is on its network.", away.Body);
        var refused = LiveText.RecordingsMessage(new InvalidOperationException("no"));
        Assert.Equal("The recordings didn't load", refused.Title);
        Assert.Equal("No.", refused.Body);
    }

    [Fact]
    public void Back_from_a_recording_the_view_asks_again_for_where_each_resumes()
    {
        var view = new RecordingsModel(live, scheduler);
        live.RecordingList[1] = live.RecordingList[1] with { PositionMs = 900_000 };
        // A playback that ended refreshes the app's pages.
        live.Changed();
        Assert.Equal(900_000, Rows(view).Recent[0].PositionMs);
        view.Dispose();
    }
}

/// <summary>The Recordings view's words in other languages; English is the other tests'.</summary>
[Collection(LanguageShown.Name)]
public sealed class RecordingsWordsTests : IDisposable
{
    public void Dispose() => Strings.Reset();

    [Fact]
    public void Episodes_count_as_each_language_counts()
    {
        Strings.Use("pl");
        Assert.Equal(new[] { "1 odcinek", "3 odcinki", "5 odcinków", "22 odcinki" }, new[] { 1, 3, 5, 22 }.Select(LiveText.Episodes));
        Assert.Equal("Nagrania", LiveText.Recordings);
        Assert.Equal("Nagrywanie · Ann", LiveText.Holders(new BusyConnection { Recording = true, Watchers = new[] { "Ann" }, People = 1 }));
        Strings.Use("fr");
        Assert.Equal(new[] { "1 épisode", "2 épisodes" }, new[] { 1, 2 }.Select(LiveText.Episodes));
        Assert.Equal("Rien n’est encore enregistré", LiveText.NoRecordingsTitle);
        Strings.Use("ja");
        Assert.Equal("12話", LiveText.Episodes(12));
        Assert.Equal("最近の録画", LiveText.RecentRow);
        Strings.Use("ko");
        Assert.Equal("3화", LiveText.Episodes(3));
    }
}
