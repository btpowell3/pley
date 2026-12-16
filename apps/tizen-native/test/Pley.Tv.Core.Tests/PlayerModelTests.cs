using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>A playback start to end, on a fake engine (the Android app's session tests: SessionHarness, TracksTest, MarkersAndUpNextTest…).</summary>
public class PlayerModelTests
{
    readonly PlayerHarness h = new PlayerHarness();

    [Fact]
    public void Starts_a_session_for_the_item_and_plays_it_from_where_it_was()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 120_000, false));
        var body = h.LastBody;
        Assert.Equal((1L, 10L, 120_000L, "auto", true), ((long)body["item_id"]!, (long)body["file_id"]!, (long)body["start_ms"]!, (string)body["mode"]!, (bool)body["keyed_urls"]!));
        // Automatic audio, as the details give it: named to no server.
        Assert.False(body.ContainsKey("audio_index"));
        var source = h.Engine.Prepared.Single();
        Assert.Equal((ItemKit.Origin + "/api/media/k3y/files/10/stream", false, "video/x-matroska", 120_000L, "eac3"), (source.Url, source.Hls, source.Mime, source.StartMs, source.AudioCodec));
        Assert.Equal(("Heat (1995)", (string?)null, "Direct play"), (h.State.Title, h.State.Subtitle, h.State.Method));
        Assert.Equal(PhaseKind.Playing, h.State.Phase.Kind);
        Assert.Equal(2_700_000, h.Model.Clock.Value.DurationMs);
        Assert.NotNull(h.State.FirstFrameMs);
        // The server's audio is switched to by the engine in direct play.
        Assert.Equal(new[] { (0, (string?)"eng") }, h.Engine.AudioSwitches);
    }

    [Fact]
    public void Reports_progress_every_10_s_while_playing_on_pause_and_ends_the_session_on_close()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(10_000);
        Assert.Equal(new[] { (1L, 10_000L, "playing", "s1") }, h.Source.Reports);
        h.Model.Pause();
        Assert.Equal(("paused", PhaseKind.Paused), (h.Source.Reports.Last().State, h.State.Phase.Kind));
        h.Play(29_000);
        Assert.Equal(2, h.Source.Reports.Count);
        h.Play(1_000);
        Assert.Equal(3, h.Source.Reports.Count);
        h.Model.Close();
        Assert.Equal(("stopped", "s1"), (h.Source.Reports.Last().State, h.Source.Reports.Last().Session));
        Assert.Equal(new[] { "s1" }, h.Source.Stopped);
        Assert.True(h.Engine.Released);
        // Once.
        h.Model.Close();
        Assert.Single(h.Source.Stopped);
    }

    [Fact]
    public void A_seek_reports_a_second_after_and_stops_short_of_the_end()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Model.SeekTo(9_999_999);
        Assert.Equal(2_700_000 - PlayerModel.SeekEndMarginMs, h.Engine.Seeks.Single());
        h.Clock.Advance(1_000);
        Assert.Equal(("playing", 2_700_000 - PlayerModel.SeekEndMarginMs), (h.Source.Reports.Single().State, h.Source.Reports.Single().Position));
    }

    /// <summary>
    /// The audio chosen is switched to once the engine is prepared, before its picture: a TV's
    /// player that says it's ready only once its picture moves would play the file's first track
    /// until then.
    /// </summary>
    [Fact]
    public void The_audio_chosen_is_switched_to_once_prepared_before_the_picture()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true, AudioIndex: 2), show: false);
        Assert.Empty(h.Engine.AudioSwitches);
        h.Engine.Open();
        Assert.Equal((1, "fre"), h.Engine.AudioSwitches.Single());
        h.Engine.Show();
        Assert.Single(h.Engine.AudioSwitches);
    }

    [Fact]
    public void Direct_play_switches_audio_in_the_engine_and_remembers_the_choice()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Model.SelectAudio(2);
        Assert.Equal((1, "fre"), h.Engine.AudioSwitches.Last());
        Assert.Single(h.Source.Bodies);
        Assert.Equal((1L, (long?)10, (int?)2, (int?)null), h.Source.Streams.Single());
        Assert.True(h.State.Audio.Single(a => a.Index == 2).Selected);
        // Subtitles changed alone leave the audio the server chose out of what is saved.
        var other = new PlayerHarness().Add(PlayerHarness.Movie());
        other.Start(new PlayRequest(1, 0, true));
        other.Model.SelectSubtitle(3);
        Assert.Equal((1L, (long?)10, (int?)null, (int?)3), other.Source.Streams.Single());
    }

    [Fact]
    public void A_streams_audio_switch_starts_a_session_with_audio_index()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Answer = body => FakePlayerSource.Stream((long)body["file_id"]!) with { AudioIndex = body.TryGetValue("audio_index", out var a) ? (int?)a : 1 };
        h.Start(new PlayRequest(1, 0, true));
        h.Play(5_000);
        h.Model.SelectAudio(2);
        Assert.Equal(2, h.Source.Bodies.Count);
        Assert.Equal(2, h.LastBody["audio_index"]);
        Assert.Equal(5_000L, h.LastBody["start_ms"]);
        // The session before ended first.
        Assert.Equal(new[] { "s1" }, h.Source.Stopped);
        Assert.Equal("stopped", h.Source.Reports.Last().State);
    }

    [Fact]
    public void Text_subtitles_come_from_the_servers_webvtt_and_follow_the_playhead_and_the_offset()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Vtt[ItemKit.Origin + "/api/files/10/subtitles/3.vtt"] = new SubtitleText("WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nHello\n", Complete: true);
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 3));
        Assert.True(h.State.SubtitleSync);
        Assert.True(h.State.SubtitleStyled);
        Assert.Empty(h.Model.Cues.Value);
        h.Play(1_000);
        Assert.Equal("Hello", h.Model.Cues.Value.Single().Text);
        // Moved 3.5 s later: gone until then, and kept for the file and the profile.
        h.Model.SetSubtitleOffset(3_500);
        Assert.Empty(h.Model.Cues.Value);
        Assert.Equal(3_500, new SubtitleOffsets(h.Source.Storage, () => 1).Get(ItemKit.Origin, 10));
        h.Play(4_000);
        Assert.Equal("Hello", h.Model.Cues.Value.Single().Text);
        // Off is off.
        h.Model.SelectSubtitle(null);
        Assert.Empty(h.Model.Cues.Value);
        Assert.False(h.State.SubtitleSync);
        Assert.False(h.State.SubtitleStyled);
    }

    [Fact]
    public void Subtitles_that_cant_be_loaded_say_so()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 3));
        Assert.Equal(SessionText.SubtitlesFailed, h.Toasts.Single().Text);
    }

    const string PgsMks = ItemKit.Origin + "/api/files/10/subtitles/4.mks";

    /// <summary>A PGS track that shows a picture from 1 s and clears at 3 s.</summary>
    static SubtitlePictures PgsTrack()
    {
        var shown = PictureKit.PgsDisplaySet(0x80, true, rle: new[] { 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 0, 0 });
        var cleared = PictureKit.PgsDisplaySet(0x00, false);
        return new SubtitlePictures(PictureKit.Mks("S_HDMV/PGS", new[] { new PictureKit.MksBlock(1000, shown), new PictureKit.MksBlock(3000, cleared) }), Complete: true);
    }

    /// <summary>The server burns in pictures it is asked to, into a stream; without, the file plays as it is.</summary>
    void BurnsWhenAsked() => h.Source.Answer = body => body.ContainsKey("subtitle_index")
        ? FakePlayerSource.Stream(10) with { BurnSubtitles = true, SubtitleIndex = (int)body["subtitle_index"]! }
        : FakePlayerSource.Direct(10);

    /// <summary>
    /// The player draws picture subtitles from the server's .mks, as the web TV app does: chosen,
    /// the file plays on as it is, and they follow the playhead and the offset like text.
    /// </summary>
    [Fact]
    public void Picture_subtitles_are_drawn_from_the_servers_mks_in_the_same_session()
    {
        h.Add(PlayerHarness.Movie());
        BurnsWhenAsked();
        h.Source.Mks[PgsMks] = PgsTrack();
        h.Start(new PlayRequest(1, 0, true));
        Assert.False(h.State.Subtitles.Single(t => t.Index == 4).BurnIn);
        h.Model.SelectSubtitle(4);
        Assert.Single(h.Source.Bodies);
        Assert.False(h.LastBody.ContainsKey("subtitle_index"));
        Assert.True(h.State.SubtitleSync);
        // They move with Sync but keep their own look: the panel has no Style row.
        Assert.False(h.State.SubtitleStyled);
        Assert.Equal(PlayerRowKind.Step, h.Model.Panel(PlayerPanelKind.Subtitles).Rows[0].Kind);
        Assert.DoesNotContain(h.Model.Panel(PlayerPanelKind.Subtitles).Rows, r => r.Kind == PlayerRowKind.Open);
        Assert.Null(h.Model.Picture.Value);
        h.Play(1_000);
        var frame = h.Model.Picture.Value!;
        Assert.Equal((1920, 1080), (frame.PlaneWidth, frame.PlaneHeight));
        Assert.Equal((100, 900, 4, 2), (frame.Bitmaps.Single().X, frame.Bitmaps.Single().Y, frame.Bitmaps.Single().Width, frame.Bitmaps.Single().Height));
        Assert.Empty(h.Model.Cues.Value);
        // Moved 1.5 s later: not yet at 1.5 s, shown at 2.5 s.
        h.Play(500);
        h.Model.SetSubtitleOffset(1_500);
        Assert.Null(h.Model.Picture.Value);
        h.Play(1_000);
        Assert.NotNull(h.Model.Picture.Value);
        // Cleared by the next display set, 3 s in the track's time.
        h.Play(2_000);
        Assert.Null(h.Model.Picture.Value);
        h.Model.SelectSubtitle(null);
        Assert.Null(h.Model.Picture.Value);
        Assert.Single(h.Source.Bodies);
        // Asked for once, whole, from where the player was as they were chosen: the start, which is said too.
        Assert.Equal(new[] { PgsMks + "?at=0" }, h.Source.MksAsked);
    }

    /// <summary>
    /// A server that can't make the .mks (404 from an older server, 503 from an older transcoder):
    /// pictures are burned in from then on, by a new session from where it was, as the web TV app does.
    /// </summary>
    [Theory]
    [InlineData(404)]
    [InlineData(503)]
    public void Picture_subtitles_are_burned_in_when_the_server_cant_make_them(int status)
    {
        h.Add(PlayerHarness.Movie());
        BurnsWhenAsked();
        h.Source.MksFailure = new ApiException(status, "unavailable", "no pictures here");
        h.Start(new PlayRequest(1, 0, true));
        h.Play(2_000);
        h.Model.SelectSubtitle(4);
        Assert.Equal(2, h.Source.Bodies.Count);
        Assert.Equal(4, h.LastBody["subtitle_index"]);
        Assert.Equal(2_000L, h.LastBody["start_ms"]);
        Assert.True(h.Engine.Prepared.Last().Hls);
        Assert.True(h.State.Subtitles.Single(t => t.Index == 4).BurnIn);
        Assert.False(h.State.SubtitleSync);
        Assert.Null(h.Model.Picture.Value);
        Assert.Empty(h.Toasts);
        h.Engine.Show();
        h.Model.SelectSubtitle(null);
        Assert.Equal(3, h.Source.Bodies.Count);
        Assert.False(h.LastBody.ContainsKey("subtitle_index"));
        // Chosen again, they are burned in at once: the .mks isn't asked for again.
        h.Engine.Show();
        h.Model.SelectSubtitle(4);
        Assert.Equal(4, h.Source.Bodies.Count);
        Assert.Equal(4, h.LastBody["subtitle_index"]);
        Assert.Single(h.Source.MksAsked);
    }

    /// <summary>
    /// A whole .mks with Cues is read in parts: the pictures around where the film resumed, then
    /// those around a seek; never the whole file.
    /// </summary>
    [Fact]
    public void Picture_subtitles_are_read_around_the_film_in_parts()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Mks[PgsMks] = new SubtitlePictures(CuedMks.Pgs(Enumerable.Range(0, 10).Select(i => i * 120_000).ToArray()), Complete: true);
        h.Start(new PlayRequest(1, 600_000, false, SubtitleIndex: 4), show: false);
        h.Engine.PositionMs = 600_000;
        h.Engine.Show();
        // Its header, its Cues, the clusters around 600 s.
        Assert.Equal(3, h.Source.MksParts.Count);
        Assert.Empty(h.Source.MksAsked);
        h.Play(500);
        Assert.NotNull(h.Model.Picture.Value);
        h.Model.SeekTo(1_000_000);
        Assert.Equal(4, h.Source.MksParts.Count);
        h.Play(500);
        Assert.NotNull(h.Model.Picture.Value);
        // Back where it was read: not asked for again.
        h.Model.SeekTo(650_000);
        h.Play(500);
        Assert.Equal(4, h.Source.MksParts.Count);
    }

    /// <summary>
    /// A picture track chosen as the film starts is asked for once its picture shows: its .mks is
    /// tens of MB, and asked for at once it took the network and the CPUs from the video's first
    /// seconds. A new session of the same film keeps it.
    /// </summary>
    [Fact]
    public void Picture_subtitles_are_asked_for_once_the_picture_shows()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Mks[PgsMks] = PgsTrack();
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 4), show: false);
        Assert.Empty(h.Source.MksAsked);
        h.Engine.Show();
        Assert.Single(h.Source.MksAsked);
        h.Play(1_000);
        Assert.NotNull(h.Model.Picture.Value);
        h.Engine.AskRestart(500);
        Assert.Single(h.Source.MksAsked);
        h.Engine.Show();
        Assert.Single(h.Source.MksAsked);
    }

    [Fact]
    public void Picture_subtitles_that_cant_be_read_say_so_and_play_on()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Mks[PgsMks] = new SubtitlePictures(new byte[] { 1, 2, 3, 4 }, Complete: true);
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 4));
        Assert.Equal(SessionText.SubtitlesFailed, h.Toasts.Single().Text);
        Assert.Single(h.Source.Bodies);
        Assert.Null(h.Model.Picture.Value);
    }

    /// <summary>A report that claims no picture subtitles (an app that can't draw them) has them burned in.</summary>
    [Fact]
    public void Picture_subtitles_are_burned_in_when_the_report_doesnt_claim_them()
    {
        h.Add(PlayerHarness.Movie());
        BurnsWhenAsked();
        h.Source.Report = TizenCaps.Of(new TizenFacts { OutputMode = "DOLBY_DIGITAL_PLUS", PictureSubtitles = false });
        h.Start(new PlayRequest(1, 0, true));
        Assert.True(h.State.Subtitles.Single(t => t.Index == 4).BurnIn);
        h.Model.SelectSubtitle(4);
        Assert.Equal(4, h.LastBody["subtitle_index"]);
        Assert.Empty(h.Source.MksAsked);
    }

    [Fact]
    public void Skip_intro_shows_inside_the_intro_and_lands_750_ms_before_its_end()
    {
        var intro = new Marker { FileId = 10, Kind = "intro", StartMs = 10_000, EndMs = 70_000, Source = "chapter" };
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { intro }));
        h.Start(new PlayRequest(1, 9_000, false));
        h.Play(500);
        Assert.Null(h.State.SkipLabel);
        h.Play(1_000);
        Assert.Equal("Skip Intro", h.State.SkipLabel);
        h.Model.Skip();
        Assert.Equal(69_250, h.Engine.Seeks.Single());
        h.Play(500);
        Assert.Null(h.State.SkipLabel);
    }

    /// <summary>Skip shows on its own for 8 s from entering its marker, then only with the controls; leaving and entering again starts afresh.</summary>
    [Fact]
    public void Skip_shows_on_its_own_for_8_s_then_only_with_the_controls()
    {
        var intro = new Marker { FileId = 10, Kind = "intro", StartMs = 10_000, EndMs = 70_000, Source = "chapter" };
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { intro }));
        h.Start(new PlayRequest(1, 9_000, false));
        h.Play(1_000);
        Assert.Equal(("Skip Intro", true), (h.State.SkipLabel, h.State.SkipAlone));
        h.Play(7_500);
        Assert.True(h.State.SkipAlone);
        h.Play(500);
        // The label stays, for the controls.
        Assert.Equal(("Skip Intro", false), (h.State.SkipLabel, h.State.SkipAlone));
        // A seek within the intro: still only with the controls.
        h.Engine.PositionMs = 50_000;
        h.Play(500);
        Assert.Equal(("Skip Intro", false), (h.State.SkipLabel, h.State.SkipAlone));
        // Out and back in: on its own again.
        h.Engine.PositionMs = 5_000;
        h.Play(500);
        Assert.Equal(((string?)null, false), (h.State.SkipLabel, h.State.SkipAlone));
        h.Engine.PositionMs = 20_000;
        h.Play(500);
        Assert.Equal(("Skip Intro", true), (h.State.SkipLabel, h.State.SkipAlone));
    }

    /// <summary>Skip Credits, hidden under Up Next, gets its 8 s on its own from when the card is cancelled.</summary>
    [Fact]
    public void Cancelling_up_next_gives_skip_credits_its_8_s_on_its_own_from_then()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_600_000, EndMs = 2_700_000, Source = "chapter" };
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { credits })).Add(next);
        h.Source.NextOf[1] = next;
        h.Start(new PlayRequest(1, 2_599_000, false));
        h.Play(1_000);
        Assert.NotNull(h.State.UpNext);
        h.Play(8_000);
        Assert.Equal(("Skip Credits", false), (h.State.SkipLabel, h.State.SkipAlone));
        h.Model.CancelUpNext();
        Assert.Equal(((UpNextCard?)null, "Skip Credits", true), (h.State.UpNext, h.State.SkipLabel, h.State.SkipAlone));
        // The 8 s run from the first tick without the card, as on Android TV.
        h.Play(8_000);
        Assert.True(h.State.SkipAlone);
        h.Play(500);
        Assert.Equal(("Skip Credits", false), (h.State.SkipLabel, h.State.SkipAlone));
    }

    /// <summary>A seek that stays in the credits ends Up Next: Skip Credits gets its 8 s on its own from then, as on Android TV.</summary>
    [Fact]
    public void A_seek_within_the_credits_ends_up_next_and_gives_skip_credits_its_8_s_on_its_own()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_580_000, EndMs = 2_700_000, Source = "chapter" };
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { credits })).Add(next);
        h.Source.NextOf[1] = next;
        h.Start(new PlayRequest(1, 2_579_000, false));
        h.Play(1_000);
        Assert.NotNull(h.State.UpNext);
        // Skip's first 8 s go by under the card.
        h.Play(8_000);
        Assert.Equal(("Skip Credits", false), (h.State.SkipLabel, h.State.SkipAlone));
        h.Model.SeekTo(2_581_000);
        Assert.Null(h.State.UpNext);
        h.Play(500);
        Assert.Equal(("Skip Credits", true), (h.State.SkipLabel, h.State.SkipAlone));
        h.Play(7_500);
        Assert.True(h.State.SkipAlone);
        h.Play(500);
        Assert.Equal(("Skip Credits", false), (h.State.SkipLabel, h.State.SkipAlone));
    }

    [Fact]
    public void Entering_the_credits_brings_up_next_whose_countdown_plays_it_on_the_same_engine()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_600_000, EndMs = 2_700_000, Source = "chapter" };
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { credits })).Add(next);
        h.Source.NextOf[1] = next with { UserState = new UserState { PositionMs = 30_000 } };
        h.Start(new PlayRequest(1, 2_599_000, false));
        Assert.Equal(("Ashfall", "S1 · E1 · Episode 1"), (h.State.Title, h.State.Subtitle));
        h.Play(1_000);
        var card = h.State.UpNext!;
        Assert.Equal((2L, "Episode 2", "Up next · S1 · E2", 10), (card.ItemId, card.Title, card.Heading, card.SecondsLeft));
        h.Play(5_000);
        Assert.Equal(5, h.State.UpNext!.SecondsLeft);
        h.Play(5_000);
        // The one before ended, the next starts where it was left.
        Assert.Null(h.State.UpNext);
        Assert.Equal(new[] { "s1" }, h.Source.Stopped);
        Assert.Equal((2L, 20L, 30_000L), ((long)h.LastBody["item_id"]!, (long)h.LastBody["file_id"]!, (long)h.LastBody["start_ms"]!));
        Assert.Equal(2, h.State.ItemId);
        Assert.Equal("S1 · E2 · Episode 2", h.State.Subtitle);
        Assert.Equal(2, h.Engine.Prepared.Count);
    }

    /// <summary>Credits that begin 6 s before the end: the file ends with the countdown under way, and the card keeps its count rather than losing it until the next step.</summary>
    [Fact]
    public void The_file_ending_while_the_credits_countdown_runs_keeps_the_cards_seconds()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_694_000, EndMs = 2_700_000, Source = "chapter" };
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { credits })).Add(next);
        h.Source.NextOf[1] = next;
        h.Start(new PlayRequest(1, 2_693_000, false));
        h.Play(1_000);
        Assert.Equal(10, h.State.UpNext!.SecondsLeft);
        // To just after one of the countdown's steps, so the end falls well inside a second.
        while (h.State.UpNext!.SecondsLeft == 10) h.Play(50);
        h.Play(4_000);
        Assert.Equal(5, h.State.UpNext!.SecondsLeft);
        h.End();
        Assert.Equal((PhaseKind.Paused, 5), (h.State.Phase.Kind, h.State.UpNext!.SecondsLeft));
        // The countdown wasn't started again: the next episode plays when it was going to.
        h.Play(4_900);
        Assert.Equal(1, h.State.UpNext!.SecondsLeft);
        Assert.Single(h.Source.Bodies);
        h.Play(100);
        Assert.Null(h.State.UpNext);
        Assert.Equal(2L, h.LastBody["item_id"]);
    }

    /// <summary>Credits a minute before the end (an after-credits scene after them) bring Skip Credits alone; Up Next comes at the end, as without credits.</summary>
    [Fact]
    public void Credits_that_something_follows_bring_skip_credits_alone_and_up_next_at_the_end()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_520_000, EndMs = 2_640_000, Source = "fingerprint" };
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1, markers: new[] { credits })).Add(next);
        h.Source.NextOf[1] = next;
        h.Start(new PlayRequest(1, 2_519_000, false));
        h.Play(1_000);
        Assert.Equal(("Skip Credits", (UpNextCard?)null), (h.State.SkipLabel, h.State.UpNext));
        h.Play(130_000);
        Assert.Equal(((string?)null, (UpNextCard?)null), (h.State.SkipLabel, h.State.UpNext));
        h.End();
        Assert.Equal((2L, 10), (h.State.UpNext!.ItemId, h.State.UpNext.SecondsLeft));
    }

    [Fact]
    public void A_playlists_movies_follow_the_same_rule()
    {
        var credits = new Marker { FileId = 10, Kind = "credits", StartMs = 2_520_000, EndMs = 2_640_000, Source = "fingerprint" };
        h.Add(PlayerHarness.Movie(1) with { Markers = new[] { credits } }).Add(PlayerHarness.Movie(5));
        h.Source.Queues[9] = new[] { new ItemSummary { Id = 1, Kind = "movie" }, new ItemSummary { Id = 5, Kind = "movie" } };
        h.Start(new PlayRequest(1, 2_519_000, false, Queue: new PlayQueue.Playlist(9)));
        h.Play(1_000);
        Assert.Equal(("Skip Credits", (UpNextCard?)null), (h.State.SkipLabel, h.State.UpNext));
        h.End();
        Assert.Equal(5, h.State.UpNext!.ItemId);
    }

    [Fact]
    public void An_engine_that_cant_go_on_from_a_place_gets_a_session_there_under_the_cover()
    {
        h.Add(PlayerHarness.Episode(1, 1));
        h.Start(new PlayRequest(1, 1_800_000, false));
        h.Play(1_000);
        Assert.NotNull(h.State.FirstFrameMs);
        // A seek before where the stream it has begins (a resumed film's, trimmed to where it resumed).
        h.Engine.AskRestart(600_000);
        Assert.Equal(new[] { "s1" }, h.Source.Stopped);
        Assert.Equal(600_000L, (long)h.LastBody["start_ms"]!);
        Assert.Equal(2, h.Engine.Prepared.Count);
        Assert.Equal(600_000, h.Engine.Prepared[1].StartMs);
        // Black until the new stream's first picture, as for any new stream.
        Assert.Null(h.State.FirstFrameMs);
        Assert.Equal(PhaseKind.Preparing, h.State.Phase.Kind);
    }

    /// <summary>
    /// A file that ends a minute or more before the item says: the engine opens it again where it
    /// ended, and it ends there again. That is its end, weighed from where the film started, not a
    /// stream that doesn't hold that part (which falls back to a transcode).
    /// </summary>
    [Fact]
    public void A_film_that_ends_again_where_the_engine_opened_it_again_ends()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 1_000_000, false));
        h.Play(10_000);
        h.Engine.AskRestart(2_000_000);
        Assert.Equal(2, h.Source.Bodies.Count);
        h.Engine.Show();
        h.Engine.PositionMs = 2_000_500;
        h.Engine.Tell(EngineStatus.Ended);
        Assert.Equal(PhaseKind.Ended, h.State.Phase.Kind);
        Assert.Equal(2, h.Source.Bodies.Count);
    }

    [Fact]
    public void Without_autoplay_the_card_waits_and_cancelling_it_at_the_end_ends_playback()
    {
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1)).Add(next);
        h.Source.NextOf[1] = next;
        h.Source.Settings = h.Source.Settings with { AutoplayNext = false };
        h.Start(new PlayRequest(1, 0, true));
        h.End();
        Assert.Equal(PhaseKind.Paused, h.State.Phase.Kind);
        Assert.Null(h.State.UpNext!.SecondsLeft);
        h.Play(30_000);
        Assert.Single(h.Source.Bodies);
        h.Model.CancelUpNext();
        Assert.Equal(PhaseKind.Ended, h.State.Phase.Kind);
        Assert.Null(h.State.UpNext);
    }

    [Fact]
    public void Play_next_says_so_when_there_is_nothing_next_and_a_playlist_plays_its_next_video()
    {
        h.Add(PlayerHarness.Episode(1, 1));
        h.Start(new PlayRequest(1, 0, true));
        h.Model.PlayNext();
        Assert.Equal("This is the last episode", h.Toasts.Single().Text);

        var p = new PlayerHarness().Add(PlayerHarness.Movie(1)).Add(PlayerHarness.Movie(5));
        p.Source.Queues[9] = new[] { new ItemSummary { Id = 1, Kind = "movie" }, new ItemSummary { Id = 3, Kind = "track" }, new ItemSummary { Id = 5, Kind = "movie" } };
        p.Start(new PlayRequest(1, 0, true, Queue: new PlayQueue.Playlist(9)));
        p.End();
        Assert.Equal(5, p.State.UpNext!.ItemId);
        Assert.Equal("Up next", p.State.UpNext.Heading);
        p.Model.PlayNext();
        Assert.Equal(5L, p.LastBody["item_id"]);
    }

    [Fact]
    public void The_end_of_a_movie_is_the_end_and_reports_the_whole_of_it()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 2_000_000, false));
        h.Play(10_000);
        h.Engine.PositionMs = 2_699_000;
        h.Engine.Tell(EngineStatus.Ended);
        Assert.Equal(PhaseKind.Ended, h.State.Phase.Kind);
        Assert.Equal(("stopped", 2_700_000L), (h.Source.Reports.Last().State, h.Source.Reports.Last().Position));
    }

    [Fact]
    public void Media_that_ends_where_it_started_is_asked_again_as_a_transcode_never_the_end()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 1_000_000, false));
        h.Engine.PositionMs = 1_001_000;
        h.Engine.Tell(EngineStatus.Ended);
        Assert.Equal(2, h.Source.Bodies.Count);
        Assert.Equal(("transcode", 1_000_000L), ((string)h.LastBody["mode"]!, (long)h.LastBody["start_ms"]!));
        // Nothing reported at the media's end.
        Assert.DoesNotContain(h.Source.Reports, r => r.Position > 1_000_000);
    }

    static readonly MediaStream Aac = new MediaStream { Index = 1, Kind = "audio", Codec = "aac", Language = "eng", Default = true, Channels = 2 };

    /// <summary>A movie whose one audio track is AAC, the server's last resort when it converts.</summary>
    static ItemDetail AacMovie() => PlayerHarness.Movie() with { Files = new[] { PlayerHarness.FileOf(10) with { Streams = new[] { PlayerHarness.Video, Aac } } } };

    /// <summary>The audio codecs in <paramref name="list"/> of the report a body sends.</summary>
    static IEnumerable<string> AudioIn(IReadOnlyDictionary<string, object?> body, string list) =>
        (IEnumerable<string>)((IReadOnlyDictionary<string, object?>)body["caps"]!)[list]!;

    /// <summary>AAC is the server's last resort when it converts: there is nothing to leave out, so the ladder goes on.</summary>
    [Fact]
    public void An_AAC_track_that_fails_in_direct_play_falls_back_to_a_remux_then_a_transcode_then_fails()
    {
        h.Add(AacMovie());
        h.Start(new PlayRequest(1, 0, true));
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("remux", h.LastBody["mode"]);
        Assert.Same(h.Source.Bodies[0]["caps"], h.LastBody["caps"]);
        Assert.Equal("This device couldn't play the original file.", h.State.Note);
        h.Source.Answer = _ => FakePlayerSource.Stream(10, "remux");
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("transcode", h.LastBody["mode"]);
        h.Source.Answer = _ => FakePlayerSource.Stream(10);
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal(PlayerPhase.Error(SessionText.ErrorUnplayable, canRetry: false), h.State.Phase);
    }

    [Fact]
    public void Audio_that_fails_is_asked_for_again_in_the_same_mode_without_its_codec_and_the_server_converts_it()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        Assert.Contains("eac3", AudioIn(h.LastBody, "audio_codecs"));
        h.Play(2_000);
        h.Source.Answer = _ => FakePlayerSource.Stream(10, "remux") with { AudioConverted = true };
        // Tizen's player doesn't say which codec: the file's track that plays (E-AC-3) is the one.
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        // The same mode, not a remux that would copy the same E-AC-3 again.
        Assert.Equal(("auto", 2_000L), ((string)h.LastBody["mode"]!, (long)h.LastBody["start_ms"]!));
        foreach (var list in new[] { "audio_codecs", "audio_decode", "audio_passthrough" }) Assert.DoesNotContain("eac3", AudioIn(h.LastBody, list));
        Assert.Contains("ac3", AudioIn(h.LastBody, "audio_passthrough"));
        Assert.Equal(("This device couldn't play the original audio.", "Direct stream · Audio transcoding"), (h.State.Note, h.State.Method));

        // Its video fails next: the ladder goes on, still without E-AC-3.
        h.Source.Answer = _ => FakePlayerSource.Stream(10);
        h.Engine.Fail(new EngineError.Unsupported("video"));
        Assert.Equal("transcode", h.LastBody["mode"]);
        Assert.DoesNotContain("eac3", AudioIn(h.LastBody, "audio_codecs"));
        Assert.Equal(3, h.Source.Bodies.Count);
    }

    [Fact]
    public void A_track_picked_whose_audio_failed_is_named_for_the_server_to_convert_and_Retry_keeps_it_refused()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true, AudioIndex: 2));
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        // The French AC-3 no longer plays here as the report says: the server converts it.
        Assert.Equal(("auto", 2), ((string)h.LastBody["mode"]!, (int)h.LastBody["audio_index"]!));
        Assert.DoesNotContain("ac3", AudioIn(h.LastBody, "audio_passthrough"));
        h.Engine.Fail(new EngineError.Other("PLAYER_ERROR_INVALID_OPERATION"));
        h.Model.Retry();
        Assert.Equal(3, h.Source.Bodies.Count);
        Assert.DoesNotContain("ac3", AudioIn(h.LastBody, "audio_codecs"));
    }

    [Fact]
    public void A_track_picked_whose_codec_failed_here_goes_to_the_server_not_to_the_engine()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        var before = h.Engine.AudioSwitches.Count;
        h.Model.SelectAudio(2);
        Assert.Equal((before + 1, (1, "fre")), (h.Engine.AudioSwitches.Count, h.Engine.AudioSwitches.Last()));
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal(2, (int)h.LastBody["audio_index"]!);
        // Back to the E-AC-3, which plays as it is; then the French AC-3 again: the server converts it.
        h.Engine.Open();
        h.Engine.Show();
        h.Play(2_000);
        h.Model.SelectAudio(1);
        Assert.Equal((0, "eng"), h.Engine.AudioSwitches.Last());
        var asked = h.Source.Bodies.Count;
        var switched = h.Engine.AudioSwitches.Count;
        h.Model.SelectAudio(2);
        Assert.Equal(asked + 1, h.Source.Bodies.Count);
        Assert.Equal(2, (int)h.LastBody["audio_index"]!);
        Assert.Equal(switched, h.Engine.AudioSwitches.Count);
    }

    [Fact]
    public void An_audio_failure_before_the_player_is_ready_is_the_track_the_file_starts_with()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        // The E-AC-3 fails and is refused; the server then plays the AC-3 beside it as it is.
        h.Source.Answer = _ => FakePlayerSource.Direct(10) with { AudioIndex = 2 };
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.DoesNotContain("eac3", AudioIn(h.LastBody, "audio_codecs"));
        // The AC-3 is switched to once the player is ready; before that, the E-AC-3 the file starts
        // with fails again. The AC-3 isn't refused: a remux carries it alone.
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("remux", h.LastBody["mode"]);
        Assert.Contains("ac3", AudioIn(h.LastBody, "audio_passthrough"));
    }

    [Fact]
    public void A_remux_whose_first_track_is_TrueHD_starts_on_the_track_after_it()
    {
        // The TV's player leaves the TrueHD out of its tracks and starts on the E-AC-3, which the server picked.
        var trueHd = new MediaStream { Index = 1, Kind = "audio", Codec = "truehd", Language = "eng", Default = true, Channels = 8 };
        var eac3 = new MediaStream { Index = 2, Kind = "audio", Codec = "eac3", Language = "eng", Channels = 6 };
        h.Add(PlayerHarness.Movie() with { Files = new[] { PlayerHarness.FileOf(10) with { Streams = new[] { PlayerHarness.Video, trueHd, eac3 } } } });
        h.Source.Answer = _ => FakePlayerSource.Direct(10) with { AudioIndex = 2 };
        h.Start(new PlayRequest(1, 0, true), show: false);
        // It fails before the player is ready: the E-AC-3 is refused, not the TrueHD that never played.
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("auto", h.LastBody["mode"]);
        Assert.DoesNotContain("eac3", AudioIn(h.LastBody, "audio_codecs"));
    }

    [Fact]
    public void Audio_is_refused_only_as_it_reached_the_TV_and_as_the_report_listed_it()
    {
        // The server converted it already: leaving out the file's codec would change nothing.
        var converted = new PlayerHarness().Add(PlayerHarness.Movie());
        converted.Source.Answer = _ => FakePlayerSource.Stream(10, "remux") with { AudioConverted = true };
        converted.Start(new PlayRequest(1, 0, true));
        converted.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("transcode", converted.LastBody["mode"]);
        Assert.Same(converted.Source.Bodies[0]["caps"], converted.LastBody["caps"]);

        // DTS that a 2025 TV without a receiver neither decodes nor sends on: not in the report to leave out.
        var dts = new MediaStream { Index = 1, Kind = "audio", Codec = "dts", Language = "eng", Default = true, Channels = 6 };
        var unlisted = new PlayerHarness().Add(PlayerHarness.Movie() with { Files = new[] { PlayerHarness.FileOf(10) with { Streams = new[] { PlayerHarness.Video, dts } } } });
        unlisted.Source.Report = TizenCaps.Of(new TizenFacts());
        unlisted.Start(new PlayRequest(1, 0, true));
        unlisted.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("remux", unlisted.LastBody["mode"]);

        // A file on a drive has no server to convert its audio.
        var drive = new PlayerHarness().Add(PlayerHarness.Movie());
        drive.Source.Local = true;
        drive.Start(new PlayRequest(1, 0, true));
        drive.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal("remux", drive.LastBody["mode"]);
    }

    [Fact]
    public void An_engine_failure_names_its_code_and_retry_starts_again_where_it_was()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(3_000);
        h.Engine.Fail(new EngineError.Other("PLAYER_ERROR_NOT_SUPPORTED_FORMAT: boom"));
        Assert.Equal(("Playback failed (PLAYER_ERROR_NOT_SUPPORTED_FORMAT).", true, "Can't play this item"), (h.State.Phase.Message, h.State.Phase.CanRetry, h.State.Phase.Title));
        h.Model.Retry();
        Assert.Equal(2, h.Source.Bodies.Count);
        Assert.Equal(3_000L, h.LastBody["start_ms"]);
    }

    [Fact]
    public void A_server_out_of_reach_at_the_start_says_so()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.StartFailure = new NetworkException(NetworkFailure.NoAnswerInTime);
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal(PhaseKind.Error, h.State.Phase.Kind);
        Assert.Equal(PlayerText.OfflineTitle, h.State.Phase.Title);
        Assert.EndsWith("Check that the server is on and that this device is on its network.", h.State.Phase.Message);
        Assert.True(h.State.Phase.CanRetry);
        // An item that isn't there can't be tried again.
        var missing = new PlayerHarness();
        missing.Start(new PlayRequest(99, 0, true));
        Assert.False(missing.State.Phase.CanRetry);
    }

    [Fact]
    public void A_server_that_stops_answering_mid_playback_is_waited_for_then_a_new_session_starts_there()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(20_000);
        h.Source.StatusFailure = new NetworkException(NetworkFailure.NothingAnswers);
        h.Engine.Fail(new EngineError.Network("connection reset"));
        Assert.True(h.State.Reconnecting);
        Assert.Equal(PhaseKind.Buffering, h.State.Phase.Kind);
        h.Clock.Advance(3_500);
        Assert.True(h.State.Reconnecting);
        h.Source.StatusFailure = null;
        h.Clock.Advance(2_000);
        Assert.False(h.State.Reconnecting);
        Assert.Equal(2, h.Source.Bodies.Count);
        Assert.Equal(20_000L, h.LastBody["start_ms"]);
    }

    [Fact]
    public void A_server_gone_for_90_s_fails_as_out_of_reach()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(5_000);
        h.Source.StatusFailure = new NetworkException(NetworkFailure.NothingAnswers);
        h.Engine.Fail(new EngineError.Network("gone"));
        h.Clock.Advance(PlayerModel.OutageMs + 2_000);
        Assert.Equal(PlayerText.OfflineTitle, h.State.Phase.Title);
        Assert.False(h.State.Reconnecting);
    }

    [Fact]
    public void A_session_the_server_stopped_says_who_and_plays_no_more()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(4_000);
        h.Source.Emit(new ServerEvent { Type = "session_stopped", SessionId = "s1", Message = "Bedtime", ByAdmin = true });
        Assert.True(h.State.StoppedByServer);
        Assert.Equal(PlayerPhase.Error("Playback was stopped by the server's administrator.\nBedtime", canRetry: false, PlayerText.StoppedTitle), h.State.Phase);
        Assert.Equal(1, h.Engine.Stops);
        // "stopped" for the resume point; nothing deleted, nothing started again.
        Assert.Equal(("stopped", 4_000L), (h.Source.Reports.Last().State, h.Source.Reports.Last().Position));
        Assert.Empty(h.Source.Stopped);
        h.Model.Retry();
        h.Model.Play();
        Assert.Single(h.Source.Bodies);
    }

    [Fact]
    public void A_stalled_direct_play_becomes_a_transcode_a_slow_server_suggests_a_lower_quality()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        h.Play(2_000);
        // Ready, meant to play, but not moving.
        h.Clock.Advance(PlayerModel.StallMs + 1_000);
        Assert.Equal("transcode", h.LastBody["mode"]);
        Assert.Equal(SessionText.FallbackNotSmooth, h.State.Note);

        var s = new PlayerHarness().Add(PlayerHarness.Movie());
        s.Source.Answer = _ => FakePlayerSource.Stream(10);
        s.Source.Status = id => new SessionStatus { SessionId = id, Method = "transcode", Transcode = new TranscodeInfo { JobId = "j", Speed = 0.7 } };
        s.Start(new PlayRequest(1, 0, true));
        s.Play(2_000);
        s.Clock.Advance(PlayerModel.StallMs + 1_000);
        Assert.True(s.State.SuggestLowerQuality);
        Assert.Equal(SessionText.SlowServer, s.State.Note);
        Assert.Equal(PlayerText.SlowServerToast(SessionText.SlowServer), s.Toasts.Single().Text);
        Assert.True(s.Toasts.Single().Error);
        Assert.Single(s.Source.Bodies);
    }

    [Fact]
    public void Dropped_frames_switch_the_original_to_a_transcode_once_and_play_original_goes_back()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Settings = h.Source.Settings with { Quality = "original" };
        h.Start(new PlayRequest(1, 0, true));
        long rendered = 0, dropped = 0;
        for (var i = 0; i < 8; i++)
        {
            rendered += 48;
            dropped += 2;
            h.Engine.Frames = new FrameCounts(rendered, dropped);
            h.Play(2_000);
        }
        Assert.Equal("transcode", h.LastBody["mode"]);
        Assert.True(h.State.CanPlayOriginal);
        Assert.Equal(PlayerText.TranscodeToast(SessionText.FallbackNotSmooth), h.Toasts.Single().Text);
        var quality = h.Model.Panel(PlayerPanelKind.Quality);
        Assert.Equal(new PlayerRow(PlayerRowKind.Note, SessionText.FallbackNotSmooth), quality.Rows[0]);
        Assert.Equal(PlayerText.PlayOriginal, quality.Rows[1].Label);
        h.Model.Choose(quality.Rows[1]);
        Assert.Equal("auto", h.LastBody["mode"]);
        Assert.False(h.State.CanPlayOriginal);
    }

    [Fact]
    public void Picking_a_quality_starts_a_session_at_it_and_is_remembered_original_and_automatic_play_the_same()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal("Automatic · Original", h.State.Quality);
        Assert.Equal(new[] { "original", "auto", "8m", "4m", "2m" }, h.State.Qualities.Select(q => q.Id));
        Assert.Equal(("1080p · 10 Mbps", "Dynamically adjust to conditions"), (h.State.Qualities[0].Hint, h.State.Qualities[1].Hint));
        h.Model.SelectQuality("original");
        Assert.Single(h.Source.Bodies);
        Assert.Equal(("Original", "Original"), (h.Source.Settings.Quality, h.State.Quality));
        h.Model.SelectQuality("8m");
        Assert.Equal((8_000, 1_080, "transcode"), ((int)h.LastBody["max_bitrate"]!, (int)h.LastBody["max_height"]!, (string)h.LastBody["mode"]!));
        Assert.Equal("8 Mbps 1080p", h.State.Quality);
        // A quality the file isn't offered changes nothing.
        h.Model.SelectQuality("30m");
        Assert.Equal(2, h.Source.Bodies.Count);
    }

    [Fact]
    public void A_server_that_converts_no_video_is_offered_the_original_alone_and_the_quality_kept_stays()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.UpdateSettings(s => s with { Quality = "8m" });
        h.Source.Answer = _ => FakePlayerSource.Stream(10, "remux") with { OriginalOnly = true };
        h.Start(new PlayRequest(1, 0, true));
        // Asked as kept; the answer is the original, which plays on.
        Assert.Equal("transcode", (string)h.LastBody["mode"]!);
        Assert.Single(h.Source.Bodies);
        Assert.Equal("Original", h.State.Quality);
        Assert.Equal(new[] { "original" }, h.State.Qualities.Select(q => q.Id));
        h.Model.SelectQuality("8m");
        Assert.Single(h.Source.Bodies);
        Assert.Equal("8m", h.Source.Settings.Quality);
    }

    [Fact]
    public void Automatic_names_the_quality_the_server_converts_the_original_at()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Answer = _ => FakePlayerSource.Stream(10) with { AutoQuality = "8m" };
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal("Automatic · 8 Mbps 1080p", h.State.Quality);
        Assert.Equal("Now 8 Mbps 1080p", h.State.Qualities.Single(q => q.Id == "auto").Hint);
        Assert.Equal("Transcoding", h.State.Method);
    }

    [Fact]
    public void A_dolby_vision_profile_5_remux_is_asked_again_as_a_transcode()
    {
        var p5 = PlayerHarness.Video with { DynamicRange = "dolby_vision", DvProfile = 5 };
        var item = PlayerHarness.Movie() with { Files = new[] { PlayerHarness.FileOf(10) with { Streams = new[] { p5, PlayerHarness.English } } } };
        h.Add(item);
        h.Source.Answer = body => (string)body["mode"]! == "transcode" ? FakePlayerSource.Stream(10) : FakePlayerSource.Stream(10, "remux");
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal(new[] { "auto", "transcode" }, h.Source.Bodies.Select(b => (string)b["mode"]!));
        // The first never played: deleted without "stopped".
        Assert.Equal(new[] { "s1" }, h.Source.Stopped);
        Assert.DoesNotContain(h.Source.Reports, r => r.Session == "s1");
        Assert.Single(h.Engine.Prepared);
    }

    [Fact]
    public void An_address_without_its_own_key_wont_play_on_this_tv()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Answer = _ => FakePlayerSource.Direct(10) with { Url = "/api/files/10/stream" };
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal("This server is too old to play on this TV: update it.", h.State.Phase.Message);
        Assert.Empty(h.Engine.Prepared);
        Assert.True(PlayerModel.IsKeyed("http://nas:7539/api/media/abc/files/1/stream"));
        Assert.False(PlayerModel.IsKeyed("http://nas:7539/api/media/abc"));
    }

    [Fact]
    public void The_speed_is_this_titles_only_at_the_speeds_the_tvs_player_plays()
    {
        var next = PlayerHarness.Episode(2, 2);
        h.Add(PlayerHarness.Episode(1, 1)).Add(next);
        h.Source.NextOf[1] = next;
        h.Engine.Speeds = new[] { 0.5, 1, 1.5 };
        h.Start(new PlayRequest(1, 0, true));
        h.Model.SetSpeed(2);
        Assert.Equal(1, h.State.Speed);
        h.Model.SetSpeed(1.5);
        Assert.Equal(1.5, h.State.Speed);
        Assert.Equal(new[] { "0.5×", "1×", "1.5×" }, h.Model.Panel(PlayerPanelKind.Speed).Rows.Select(r => r.Label));
        h.Model.PlayNext();
        Assert.Equal(1, h.State.Speed);
        Assert.Equal(1, h.Engine.SpeedsSet.Last());
        // A player that only plays at normal speed offers none.
        var plain = new PlayerHarness().Add(PlayerHarness.Movie());
        plain.Start(new PlayRequest(1, 0, true));
        Assert.False(RowOptions.Of(plain.State).Speed);
    }

    [Fact]
    public void Seek_previews_are_asked_for_every_20_s_while_the_server_makes_them()
    {
        h.Add(PlayerHarness.Movie());
        h.Start(new PlayRequest(1, 0, true));
        Assert.Equal(1, h.Source.TrickplayAsks);
        Assert.Null(h.Model.Preview(0));
        h.Clock.Advance(20_000);
        Assert.Equal(2, h.Source.TrickplayAsks);
        h.Source.TrickplayAnswer = _ => new TrickplayInfo { Id = "v1", IntervalMs = 10_000, Width = 320, Height = 180, Columns = 10, Rows = 10, Count = 270, Sheets = 3 };
        h.Clock.Advance(20_000);
        var frame = h.Model.Preview(1_005_000)!;
        Assert.Equal((ItemKit.Origin + "/api/files/10/trickplay/1.jpg?v=v1", 0, 0), (frame.SheetUrl, frame.Left, frame.Top));
        h.Clock.Advance(600_000);
        Assert.Equal(3, h.Source.TrickplayAsks);
    }

    [Fact]
    public void The_captions_key_turns_subtitles_off_and_back_on_saying_so()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Vtt[ItemKit.Origin + "/api/files/10/subtitles/3.vtt"] = new SubtitleText("WEBVTT\n", Complete: true);
        h.Start(new PlayRequest(1, 0, true));
        var remembered = h.Model.ToggleCaptions(null);
        Assert.Equal("Subtitles: English (SRT)", h.Toasts.Last().Text);
        Assert.True(h.State.Subtitles.Single(t => t.Index == 3).Selected);
        remembered = h.Model.ToggleCaptions(remembered);
        Assert.Equal((3, "Subtitles off"), (remembered, h.Toasts.Last().Text));
        h.Model.ToggleCaptions(remembered);
        Assert.True(h.State.Subtitles.Single(t => t.Index == 3).Selected);
    }

    [Fact]
    public void The_details_are_asked_for_while_info_is_open()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Answer = _ => FakePlayerSource.Stream(10, "remux") with { Reasons = new[] { "EAC3 audio isn't supported by this player." } };
        var asked = 0;
        h.Source.Status = id =>
        {
            asked++;
            return new SessionStatus { SessionId = id, Transcode = new TranscodeInfo { JobId = "j", Video = "copy", Audio = "transcode", AudioIn = "EAC3 5.1", AudioOut = "AAC 2.0" } };
        };
        h.Start(new PlayRequest(1, 0, true));
        Assert.Null(h.State.Details);
        h.Model.SetDetailsOpen(true);
        Assert.Equal(("Direct stream", "EAC3 audio isn't supported by this player."), (h.State.Details!.Method, h.State.Details.Why));
        Assert.Contains(h.State.Details.Rows, r => r.Value == "EAC3 5.1 → AAC 2.0");
        h.Clock.Advance(2_000);
        Assert.Equal(2, asked);
        var info = h.Model.Panel(PlayerPanelKind.Info);
        Assert.Equal(new PlayerRow(PlayerRowKind.Heading, Readout.HowItPlays), info.Rows[0]);
        Assert.Equal(new PlayerRow(PlayerRowKind.Fact, "Playback", Value: "Direct stream"), info.Rows[1]);
        h.Model.SetDetailsOpen(false);
        Assert.Null(h.State.Details);
        h.Clock.Advance(10_000);
        Assert.Equal(2, asked);
    }

    [Fact]
    public void A_failure_the_TV_says_twice_starts_one_session_at_the_next_step()
    {
        h.Add(AacMovie());
        h.Start(new PlayRequest(1, 0, true));
        var again = true;
        h.Source.Answer = _ =>
        {
            // As on the TV: the second report comes while the new session is still being asked for.
            if (again)
            {
                again = false;
                h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
            }
            return FakePlayerSource.Stream(10, "remux");
        };
        h.Engine.Fail(new EngineError.Unsupported("audio", Audio: true, Container: false));
        Assert.Equal(new[] { "auto", "remux" }, h.Source.Bodies.Select(b => (string)b["mode"]!));
    }

}

/// <summary>The panels as the screen builds them (the Android app's TvPlayerPanels and its screen test).</summary>
public class PlayerPanelTests
{
    readonly PlayerHarness h = new PlayerHarness();

    [Fact]
    public void The_subtitles_panel_ticks_the_current_track_under_sync_and_style()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Vtt[ItemKit.Origin + "/api/files/10/subtitles/3.vtt"] = new SubtitleText("WEBVTT\n", Complete: true);
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 3));
        var panel = h.Model.Panel(PlayerPanelKind.Subtitles);
        Assert.Equal("Subtitles", panel.Title);
        Assert.Equal(new PlayerRow(PlayerRowKind.Step, "Sync", Supporting: "OK resets", Value: "0.0 s", Action: new PlayerRowAction.SubtitleSync()), panel.Rows[0]);
        // Style sits under Sync, saying the size, and opens the look's own panel.
        Assert.Equal(new PlayerRow(PlayerRowKind.Open, "Style", Value: "Normal", Action: new PlayerRowAction.Open(PlayerPanelKind.SubtitleStyle)), panel.Rows[1]);
        Assert.Equal(new[] { "Off", "English (SRT)", "French (PGS)", "Find subtitles…" }, panel.Rows.Skip(2).Select(r => r.Label));
        // Focus starts on the track playing; the look is no longer inline.
        Assert.Equal(3, panel.Focus);
        Assert.True(panel.Rows[3].Checked);
        Assert.DoesNotContain(panel.Rows, r => r.Kind == PlayerRowKind.Heading);
        Assert.True(h.Model.Choose(panel.Rows[1]));

        // Sync steps 0.1 s, OK puts it back; both keep the panel open.
        h.Model.Step(panel.Rows[0], 1);
        h.Model.Step(panel.Rows[0], 1);
        Assert.Equal("+0.2 s", h.Model.Panel(PlayerPanelKind.Subtitles).Rows[0].Value);
        Assert.True(h.Model.Choose(panel.Rows[0]));
        Assert.Equal(0, h.State.SubtitleOffsetMs);
        // A track closes it.
        Assert.False(h.Model.Choose(panel.Rows[2]));
        Assert.Null(h.State.Subtitles.Single(t => t.Selected).Index);
        // Off, there is nothing to style.
        Assert.DoesNotContain(h.Model.Panel(PlayerPanelKind.Subtitles).Rows, r => r.Kind == PlayerRowKind.Open);
    }

    [Fact]
    public void A_file_without_subtitles_has_no_subtitles_button()
    {
        // Where the server can't search for any: SubtitleSearchTests has the rest.
        h.Source.Answer = body => FakePlayerSource.Direct((long)body["file_id"]!) with { SubtitleSearch = false };
        var film = PlayerHarness.Movie();
        h.Add(film with { Files = film.Files!.Select(f => f with { Streams = f.Streams.Where(s => s.Kind != "subtitle").ToList() }).ToList() });
        h.Start(new PlayRequest(1, 0, true));
        Assert.False(RowOptions.Of(h.State).Subtitles);
        Assert.True(RowOptions.Of(h.State).Audio);
    }

    [Fact]
    public void The_style_panel_previews_the_look_and_steps_each_setting_into_settings()
    {
        h.Add(PlayerHarness.Movie());
        h.Source.Vtt[ItemKit.Origin + "/api/files/10/subtitles/3.vtt"] = new SubtitleText("WEBVTT\n", Complete: true);
        h.Start(new PlayRequest(1, 0, true, SubtitleIndex: 3));
        var panel = h.Model.Panel(PlayerPanelKind.SubtitleStyle);
        Assert.Equal(("Style", PlayerPanel.StyleWidth), (panel.Title, panel.PanelWidth));
        // The preview first, its sample line, then a step row a setting, focus on the first.
        Assert.Equal(new PlayerRow(PlayerRowKind.Preview, "Subtitles will look like this."), panel.Rows[0]);
        Assert.Equal(1, panel.Focus);
        Assert.Equal(
            new[] { ("Size", "Normal"), ("Background", "None"), ("Font", "Sans serif"), ("Position", "Bottom"), ("Brightness", "100%") },
            panel.Rows.Skip(1).Select(r => (r.Label, r.Value ?? "")));
        Assert.All(panel.Rows.Skip(1), r => Assert.Equal(PlayerRowKind.Step, r.Kind));
        Assert.Equal(new PlayerStepRange(1, 4), panel.Rows[1].Range);
        Assert.True(panel.Rows[5].Range!.First);

        StyleRow(SubtitleStyleSetting.Size, 1);
        StyleRow(SubtitleStyleSetting.Size, 1);
        Assert.Equal(0.076f, h.Source.Settings.SubtitleSize);
        // Right stops at the last, Left at the first; OK goes round.
        StyleRow(SubtitleStyleSetting.Size, 1);
        Assert.Equal(0.076f, h.Source.Settings.SubtitleSize);
        Assert.True(h.Model.Choose(Row(SubtitleStyleSetting.Size)));
        Assert.Equal(0.038f, h.Source.Settings.SubtitleSize);
        StyleRow(SubtitleStyleSetting.Size, -1);
        Assert.Equal(0.038f, h.Source.Settings.SubtitleSize);
        StyleRow(SubtitleStyleSetting.Background, 1);
        Assert.Equal(SubtitleBackground.DarkBox, h.Source.Settings.SubtitleBackground);
        StyleRow(SubtitleStyleSetting.Font, 1);
        Assert.Equal(SubtitleFont.Serif, h.Source.Settings.SubtitleFont);
        StyleRow(SubtitleStyleSetting.Position, 1);
        Assert.Equal(0.05f, h.Source.Settings.SubtitleRaise);
        StyleRow(SubtitleStyleSetting.Brightness, 1);
        StyleRow(SubtitleStyleSetting.Brightness, 1);
        StyleRow(SubtitleStyleSetting.Brightness, 1);
        Assert.Equal(0.55f, h.Source.Settings.SubtitleBrightness);
        // The rows say what was chosen, and Subtitles' Style row the size.
        Assert.Equal(new[] { "Small", "Dark box", "Serif", "Raised", "55%" }, h.Model.Panel(PlayerPanelKind.SubtitleStyle).Rows.Skip(1).Select(r => r.Value));
        Assert.True(Row(SubtitleStyleSetting.Brightness).Range!.Last);
        Assert.Equal("Small", h.Model.Panel(PlayerPanelKind.Subtitles).Rows[1].Value);

        PlayerRow Row(SubtitleStyleSetting setting) =>
            h.Model.Panel(PlayerPanelKind.SubtitleStyle).Rows.Single(r => r.Action is PlayerRowAction.SubtitleLook l && l.Setting == setting);
        void StyleRow(SubtitleStyleSetting setting, int direction) => h.Model.Step(Row(setting), direction);
    }

    [Fact]
    public void The_audio_quality_and_chapters_panels()
    {
        var item = PlayerHarness.Movie() with
        {
            Files = new[]
            {
                PlayerHarness.FileOf(10) with
                {
                    Chapters = new[]
                    {
                        new Chapter { StartMs = 0, EndMs = 600_000, Title = "Opening" },
                        new Chapter { StartMs = 600_000, EndMs = 1_200_000 },
                        new Chapter { StartMs = 1_200_000, EndMs = 2_700_000, Title = "The heist" },
                    },
                },
            },
        };
        h.Add(item);
        h.Start(new PlayRequest(1, 700_000, false));
        var audio = h.Model.Panel(PlayerPanelKind.Audio);
        Assert.Equal(new[] { "English (EAC3 5.1)", "French (AC3 5.1)" }, audio.Rows.Select(r => r.Label));
        Assert.Equal(0, audio.Focus);
        var quality = h.Model.Panel(PlayerPanelKind.Quality);
        Assert.Equal(new[] { "Original", "Automatic", "8 Mbps 1080p", "4 Mbps 720p", "2 Mbps 480p" }, quality.Rows.Select(r => r.Label));
        Assert.Equal(1, quality.Focus);
        var chapters = h.Model.Panel(PlayerPanelKind.Chapters);
        Assert.Equal(new[] { ("Opening", "0:00"), ("Chapter 2", "10:00"), ("The heist", "20:00") }, chapters.Rows.Select(r => (r.Label, r.Supporting!)));
        Assert.Equal(1, chapters.Focus);
        Assert.False(h.Model.Choose(chapters.Rows[2]));
        Assert.Equal(1_200_000, h.Engine.Seeks.Last());
        Assert.True(RowOptions.Of(h.State).Chapters);
        Assert.True(RowOptions.Of(h.State).PreviousNext);
        // Next and Previous go by chapter for a film.
        h.Model.Next(1_250_000);
        Assert.Equal(1_200_000, h.Engine.Seeks.Last());
        // More than 3 s into a chapter, Previous starts it again; less, it goes to the one before.
        h.Model.Previous(1_250_000);
        Assert.Equal(1_200_000, h.Engine.Seeks.Last());
        h.Model.Previous(1_202_000);
        Assert.Equal(600_000, h.Engine.Seeks.Last());
    }

    [Fact]
    public void A_dolby_vision_profile_7_file_on_a_drive_plays_as_it_is()
    {
        var video = PlayerHarness.Video with { DynamicRange = "dolby_vision", DvProfile = 7, ColorTransfer = "smpte2084" };
        h.Source.Local = true;
        h.Add(PlayerHarness.Movie() with { Files = new[] { PlayerHarness.FileOf(10) with { Streams = new[] { video, PlayerHarness.English } } } });
        h.Start(new PlayRequest(1, 0, true));
        // A server would be asked again for a remux; a drive has none, and refused it.
        Assert.Single(h.Source.Bodies);
        Assert.Single(h.Engine.Prepared);
        Assert.Equal(PhaseKind.Playing, h.State.Phase.Kind);
    }
}
