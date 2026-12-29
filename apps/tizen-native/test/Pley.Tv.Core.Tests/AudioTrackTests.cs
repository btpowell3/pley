using System.Linq;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>
/// The audio track chosen, on the TV's player: switched to once the player is ready, found among
/// the tracks it lists (a 2025 S95F leaves TrueHD out), and Info saying what plays.
/// </summary>
public class AudioTrackTests
{
    readonly PlayerHarness h = new PlayerHarness();

    static readonly MediaStream TrueHd = new MediaStream { Index = 1, Kind = "audio", Codec = "truehd", Language = "eng", Default = true, Channels = 8 };
    static readonly MediaStream Eac3 = new MediaStream { Index = 2, Kind = "audio", Codec = "eac3", Language = "eng", Channels = 8 };
    static readonly MediaStream Italian = new MediaStream { Index = 3, Kind = "audio", Codec = "eac3", Language = "ita", Channels = 6 };

    static ItemDetail Film(params MediaStream[] streams) => PlayerHarness.Movie() with
    {
        Files = new[] { PlayerHarness.FileOf(10) with { Streams = streams } },
    };

    [Fact]
    public void The_track_is_switched_to_once_the_player_is_ready_not_before()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true), show: false);
        // Asked while it prepared, the TV's player said no and the file played its first track.
        Assert.Empty(h.Engine.AudioSwitches);
        h.Engine.Show();
        Assert.Equal(new[] { (0, (string?)"eng") }, h.Engine.AudioSwitches);
    }

    [Fact]
    public void A_track_after_one_the_player_leaves_out_is_found_at_its_place_in_the_players_list()
    {
        var streams = new[] { TrueHd, Eac3, Italian };
        Assert.Equal(1, PlaybackPlan.EngineAudioOrdinal(streams, Italian, 2));
        Assert.Equal(0, PlaybackPlan.EngineAudioOrdinal(streams, Eac3, 2));
        // Left out itself: the other in its language, or none.
        Assert.Equal(0, PlaybackPlan.EngineAudioOrdinal(streams, TrueHd, 2));
        Assert.Null(PlaybackPlan.EngineAudioOrdinal(new[] { TrueHd, Italian }, TrueHd, 1));
        Assert.Same(Eac3, PlaybackPlan.EngineAudioStream(streams, 0, 2));
    }

    [Fact]
    public void A_player_listing_every_track_or_none_goes_by_the_files_order()
    {
        var streams = new[] { TrueHd, Eac3, Italian };
        Assert.Equal(0, PlaybackPlan.EngineAudioOrdinal(streams, TrueHd, 3));
        Assert.Equal(2, PlaybackPlan.EngineAudioOrdinal(streams, Italian, 0));
        // Fewer tracks for another reason than one it leaves out: the file's order, as before.
        Assert.Equal(2, PlaybackPlan.EngineAudioOrdinal(new[] { Eac3, Italian, TrueHd with { Codec = "opus" } }, TrueHd with { Codec = "opus" }, 2));
    }

    [Fact]
    public void Places_are_the_web_apps()
    {
        foreach (var c in Fixtures.Load("audio-tracks").GetProperty("places").EnumerateArray())
        {
            var q = c.GetProperty("in");
            string Spoken(int i) => q.TryGetProperty("languages", out var all) ? all[i].GetString()! : "eng";
            var streams = q.GetProperty("codecs").EnumerateArray()
                .Select((codec, i) => new MediaStream { Index = i + 1, Kind = "audio", Codec = codec.GetString()!, Language = Spoken(i) }).ToList();
            int? place = c.GetProperty("out").ValueKind == System.Text.Json.JsonValueKind.Null ? null : c.GetProperty("out").GetInt32();
            Assert.Equal(place, PlaybackPlan.EngineAudioOrdinal(streams, streams[q.GetProperty("chosen").GetInt32()], q.GetProperty("listed").GetInt32()));
        }
    }

    [Fact]
    public void A_film_starts_with_its_ac3_not_the_commentary_after_it_when_the_player_leaves_out_the_dts_before()
    {
        var dts = TrueHd with { Codec = "dts" };
        var ac3 = Eac3 with { Codec = "ac3", Default = false };
        h.Add(Film(PlayerHarness.Video, dts, ac3, Italian with { Codec = "aac", Language = "eng" }));
        h.Engine.Tracks.AddRange(new[] { new EngineTrack("eng", null, null), new EngineTrack("eng", null, null) });
        h.Start(new PlayRequest(1, 0, true, AudioIndex: ac3.Index));
        Assert.Equal(new[] { (0, (string?)"eng") }, h.Engine.AudioSwitches);
    }

    [Fact]
    public void Choosing_the_second_of_two_tracks_after_trueHd_switches_the_players_second()
    {
        h.Add(Film(PlayerHarness.Video, TrueHd, Eac3, Italian));
        h.Engine.Tracks.AddRange(new[] { new EngineTrack("eng", null, null), new EngineTrack("ita", null, null) });
        h.Start(new PlayRequest(1, 0, true));
        h.Model.SelectAudio(Italian.Index);
        Assert.Equal((1, "ita"), h.Engine.AudioSwitches.Last());
    }

    [Fact]
    public void A_place_is_sure_where_what_the_player_leaves_out_explains_how_many_it_lists()
    {
        var streams = new[] { TrueHd, Eac3, Italian };
        Assert.True(PlaybackPlan.AudioPlacesSure(streams, 3));
        Assert.True(PlaybackPlan.AudioPlacesSure(streams, 2));
        Assert.False(PlaybackPlan.AudioPlacesSure(streams, 1));
        Assert.False(PlaybackPlan.AudioPlacesSure(streams, 0));
        // The engine hears it with the switch: a Frame's own name for German, "der", is then no reason to refuse.
        h.Add(Film(PlayerHarness.Video, TrueHd, Eac3, Italian));
        h.Engine.Tracks.AddRange(new[] { new EngineTrack("eng", null, null), new EngineTrack("ita", null, null) });
        h.Start(new PlayRequest(1, 0, true, AudioIndex: Italian.Index));
        Assert.Equal((1, "ita"), h.Engine.AudioSwitches.Last());
        Assert.True(h.Engine.SureOfPlace);
    }

    [Fact]
    public void Info_says_what_plays_when_the_player_leaves_the_chosen_track_out()
    {
        h.Add(Film(PlayerHarness.Video, TrueHd, Eac3));
        h.Engine.Tracks.Add(new EngineTrack("eng", null, null));
        h.Engine.PlayingTrack = 0;
        h.Start(new PlayRequest(1, 0, true));
        // TrueHD isn't among the player's tracks: the one beside it, in its language.
        Assert.Equal(new[] { (0, (string?)"eng") }, h.Engine.AudioSwitches);
        h.Model.SetDetailsOpen(true);
        Assert.Equal(SessionText.AudioNotOffered(Details.AudioLabel(TrueHd), Details.AudioLabel(Eac3)), h.State.Details!.Why);
        Assert.Contains(h.State.Details.Rows, r => r.Value == Details.AudioLabel(Eac3));
    }
}
