using System;
using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core.Ui;

namespace Pley.Tv.Core.Player;

/// <summary>The player's side panels (design spec §2.7), opened from the control row.</summary>
public enum PlayerPanelKind
{
    Subtitles,
    Audio,
    Quality,
    Chapters,
    /// <summary>Playback details: the readout, which Up and Down scroll; nothing to choose.</summary>
    Info,
    Speed,
    /// <summary>The subtitles' look, opened from Subtitles' Style row: a preview over the rows that step it.</summary>
    SubtitleStyle,
    /// <summary>Subtitles online for the file, opened from Subtitles' last row: the language searched in, then what was found.</summary>
    FindSubtitles,
    /// <summary>The languages to search in, opened from Find subtitles' Language row.</summary>
    SubtitleLanguage,
}

public enum PlayerRowKind
{
    /// <summary>A muted heading over the rows after it: "Video".</summary>
    Heading,
    /// <summary>A muted sentence, not focusable: why it plays lower, "Asking the server…".</summary>
    Note,
    /// <summary>A row OK chooses (<see cref="PlayerModel.Choose"/>), ticked when it is the current choice.</summary>
    Choice,
    /// <summary>
    /// A value Left and Right step (<see cref="PlayerModel.Step"/>): Sync, which OK resets, and the
    /// Style panel's rows, which OK steps on. Its <see cref="PlayerRow.Value"/> shows between
    /// chevrons, its <see cref="PlayerRow.Supporting"/> under the label.
    /// </summary>
    Step,
    /// <summary>A line of the readout: a muted label and its value.</summary>
    Fact,
    /// <summary>A row OK opens another panel with (Style, Language): its value, muted, before a chevron.</summary>
    Open,
    /// <summary>The subtitles as they will show, its <see cref="PlayerRow.Label"/> the sample line: drawn by the player's own subtitle view.</summary>
    Preview,
}

/// <summary>What choosing a row does.</summary>
public abstract record PlayerRowAction
{
    /// <summary>Null: off.</summary>
    public sealed record Subtitle(int? Index) : PlayerRowAction;
    public sealed record Audio(int Index) : PlayerRowAction;
    public sealed record Quality(string Id) : PlayerRowAction;
    public sealed record PlayOriginal : PlayerRowAction;
    public sealed record Chapter(long StartMs) : PlayerRowAction;
    public sealed record Speed(double Rate) : PlayerRowAction;
    /// <summary>The Sync row: Left and Right move the subtitles 0.1 s, OK puts them back.</summary>
    public sealed record SubtitleSync : PlayerRowAction;
    /// <summary>A row of the Style panel: Left and Right step its setting, OK steps on and goes round.</summary>
    public sealed record SubtitleLook(SubtitleStyleSetting Setting) : PlayerRowAction;
    /// <summary>Opens the panel <paramref name="Kind"/> in this one's place; Back comes back.</summary>
    public sealed record Open(PlayerPanelKind Kind) : PlayerRowAction;
    /// <summary>Searches for subtitles in this language instead, back in Find subtitles.</summary>
    public sealed record SubtitleLanguage(string Code) : PlayerRowAction;
    /// <summary>Adds the subtitle found, then shows it.</summary>
    public sealed record FoundSubtitle(string Id) : PlayerRowAction;
}

/// <summary>Where a step row's value is among its <paramref name="Count"/> choices: none before the first, none after the last.</summary>
public sealed record PlayerStepRange(int At, int Count)
{
    public bool First => At <= 0;
    public bool Last => At >= Count - 1;
}

/// <summary>A row of a player panel.</summary>
/// <param name="Supporting">The line under the label: a quality's hint, a chapter's time, Sync's "OK resets".</param>
/// <param name="Value">A step row's value ("+0.5 s"), or a fact's.</param>
/// <param name="Icon">Lucide's name: "rotate-ccw" for Play original.</param>
/// <param name="Range">A Style row's place among its choices; null for Sync, which has no ends to show.</param>
public sealed record PlayerRow(PlayerRowKind Kind, string Label, bool Checked = false, string? Supporting = null, string? Value = null, string? Icon = null, PlayerRowAction? Action = null, PlayerStepRange? Range = null);

/// <summary>
/// A player panel: its title, its rows, and the row focus starts on (the current choice, else the
/// first choice). 360 dp wide; Info, with a 112 dp label column, and Style, for its preview to show
/// a short subtitle on one line at its size, 440 dp.
/// </summary>
public sealed record PlayerPanel(PlayerPanelKind Kind, string Title, IReadOnlyList<PlayerRow> Rows, int Focus)
{
    public const float Width = 360, InfoWidth = 440, InfoLabelWidth = 112, StyleWidth = 440;

    public bool Wide => Kind == PlayerPanelKind.Info;

    /// <summary>The panel's width in dp.</summary>
    public float PanelWidth => Kind switch
    {
        PlayerPanelKind.Info => InfoWidth,
        PlayerPanelKind.SubtitleStyle => StyleWidth,
        _ => Width,
    };
}

/// <summary>What the control row offers beyond playing and seeking (the Android app's RowOptions).</summary>
/// <param name="PreviousNext">Previous and Next: an episode, or a file with chapters.</param>
/// <param name="Speed">Unlike Android's, only when the TV's player plays other speeds with their sound.</param>
public sealed record RowOptions(bool PreviousNext, bool Subtitles, bool Audio, bool Quality, bool Chapters, bool Speed)
{
    public static RowOptions Of(PlayerState s) => new RowOptions(
        PreviousNext: s.Subtitle != null || s.Chapters.Count > 1,
        Subtitles: s.SubtitleMenu,
        // One track still has its panel, as on Android, where its delay is.
        Audio: s.Audio.Count > 0,
        Quality: s.Qualities.Count > 0,
        Chapters: s.Chapters.Count > 1,
        Speed: s.Speeds.Count > 0);
}

/// <summary>
/// The player's panels as data (the Android app's TvPlayerPanels): what each lists, what is
/// ticked, and where focus starts. Choosing closes the panel, but for the subtitles' look and the
/// Sync row, which change what shows behind it, the rows that open another panel (Style, Find
/// subtitles… and its Language), and a subtitle found, whose panel closes once it is added.
/// </summary>
public static class PlayerPanels
{
    public static string SubtitleSize => Strings.T("player.look.size");
    public static string SubtitleBackground => Strings.T("player.look.background");
    public static string SubtitleFont => Strings.T("player.look.font");
    public static string SubtitlePosition => Strings.T("player.look.position");

    /// <summary>Settings' subtitle sizes' names, in <see cref="Settings.SubtitleSizes"/>' order, in the language shown.</summary>
    public static IReadOnlyList<string> SizeLabels => new[]
    {
        Strings.T("player.look.sizes.small"),
        Strings.T("player.look.sizes.normal"),
        Strings.T("player.look.sizes.large"),
        Strings.T("player.look.sizes.huge"),
    };

    /// <summary>Settings' positions' names, in <see cref="Settings.SubtitleRaises"/>' order, in the language shown.</summary>
    public static IReadOnlyList<string> PositionLabels => new[]
    {
        Strings.T("player.look.positions.bottom"),
        Strings.T("player.look.positions.raised"),
        Strings.T("player.look.positions.higher"),
        Strings.T("player.look.positions.highest"),
    };

    public static string BackgroundLabel(Core.SubtitleBackground background) =>
        background == Core.SubtitleBackground.DarkBox ? Strings.T("player.look.backgrounds.darkBox") : Strings.T("player.look.backgrounds.none");

    public static string FontLabel(Core.SubtitleFont font) => font switch
    {
        Core.SubtitleFont.Serif => Strings.T("player.look.fonts.serif"),
        Core.SubtitleFont.Monospace => Strings.T("player.look.fonts.monospace"),
        Core.SubtitleFont.Casual => Strings.T("player.look.fonts.casual"),
        _ => Strings.T("player.look.fonts.sansSerif"),
    };

    /// <summary>The panel's title, as the control row's button names it.</summary>
    public static string Title(PlayerPanelKind kind) => kind switch
    {
        PlayerPanelKind.Subtitles => PlayerText.Subtitles,
        PlayerPanelKind.Audio => PlayerText.Audio,
        PlayerPanelKind.Quality => PlayerText.Quality,
        PlayerPanelKind.Chapters => PlayerText.Chapters,
        PlayerPanelKind.Info => PlayerText.InfoTitle,
        PlayerPanelKind.SubtitleStyle => SubtitleStyle.Title,
        PlayerPanelKind.FindSubtitles => SubtitleSearch.Title,
        PlayerPanelKind.SubtitleLanguage => SubtitleSearch.LanguageTitle,
        _ => PlayerText.Speed,
    };

    /// <summary>
    /// The panel <paramref name="kind"/> for <paramref name="state"/>, the playhead at
    /// <paramref name="positionMs"/> (the chapter playing is ticked). The subtitles' look is
    /// <paramref name="settings"/>'. Info lists <paramref name="readout"/>'s sections.
    /// </summary>
    public static PlayerPanel Build(PlayerPanelKind kind, PlayerState state, long positionMs, Settings settings, ReadoutInput? readout = null)
    {
        var rows = new List<PlayerRow>();
        int? focus = null;
        void Choices(IEnumerable<PlayerRow> choices)
        {
            var start = rows.Count;
            rows.AddRange(choices);
            if (focus != null || rows.Count == start) return;
            var ticked = rows.FindIndex(start, r => r.Checked);
            focus = ticked >= 0 ? ticked : start;
        }
        switch (kind)
        {
            case PlayerPanelKind.Subtitles:
                if (state.SubtitleSync)
                    rows.Add(new PlayerRow(PlayerRowKind.Step, PlayerText.Sync, Supporting: PlayerText.SyncHint, Value: Player.SubtitleSync.Label(state.SubtitleOffsetMs), Action: new PlayerRowAction.SubtitleSync()));
                // Under Sync, the look's own panel. Pictures keep their own look, and subtitles off have none.
                if (state.SubtitleStyled)
                    rows.Add(new PlayerRow(PlayerRowKind.Open, SubtitleStyle.Title, Value: SubtitleStyle.Value(settings, SubtitleStyleSetting.Size),
                        Action: new PlayerRowAction.Open(PlayerPanelKind.SubtitleStyle)));
                Choices(state.Subtitles.Select(t => new PlayerRow(PlayerRowKind.Choice, t.Label, t.Selected, Action: new PlayerRowAction.Subtitle(t.Index))));
                if (state.CanFindSubtitles)
                    rows.Add(new PlayerRow(PlayerRowKind.Choice, SubtitleSearch.Row, Icon: "search", Action: new PlayerRowAction.Open(PlayerPanelKind.FindSubtitles)));
                break;
            case PlayerPanelKind.FindSubtitles when state.SubtitleSearch is { } search:
                if (search.Unavailable != null)
                {
                    rows.Add(new PlayerRow(PlayerRowKind.Note, search.Unavailable));
                    break;
                }
                rows.Add(new PlayerRow(PlayerRowKind.Open, SubtitleSearch.LanguageRow, Value: search.LanguageName, Action: new PlayerRowAction.Open(PlayerPanelKind.SubtitleLanguage)));
                if (search.Searching) rows.Add(new PlayerRow(PlayerRowKind.Note, SubtitleSearch.SearchingNote));
                if (search.Message != null) rows.Add(new PlayerRow(PlayerRowKind.Note, search.Message));
                // The best result, or the one chosen while it is added and if it couldn't be; the language when there is none.
                var first = rows.Count;
                rows.AddRange(search.Results.Select(r => new PlayerRow(PlayerRowKind.Choice, r.Label, Supporting: search.LineOf(r), Action: new PlayerRowAction.FoundSubtitle(r.Id))));
                var chosen = rows.FindIndex(r => r.Action is PlayerRowAction.FoundSubtitle f && f.Id == search.Chosen);
                focus = chosen >= 0 ? chosen : first < rows.Count ? first : 0;
                break;
            case PlayerPanelKind.SubtitleLanguage:
                Choices(TrackLanguages.All.Select(l => new PlayerRow(PlayerRowKind.Choice, l.Name, l.Code == state.SubtitleSearch?.Language, Action: new PlayerRowAction.SubtitleLanguage(l.Code))));
                break;
            case PlayerPanelKind.SubtitleStyle:
                rows.Add(new PlayerRow(PlayerRowKind.Preview, SubtitleStyle.Sample));
                focus = rows.Count;
                foreach (var setting in SubtitleStyle.All)
                    rows.Add(new PlayerRow(PlayerRowKind.Step, SubtitleStyle.Name(setting), Value: SubtitleStyle.Value(settings, setting),
                        Action: new PlayerRowAction.SubtitleLook(setting), Range: new PlayerStepRange(SubtitleStyle.IndexOf(settings, setting), SubtitleStyle.Count(setting))));
                break;
            case PlayerPanelKind.Audio:
                Choices(state.Audio.Where(t => t.Index != null).Select(t => new PlayerRow(PlayerRowKind.Choice, t.Label, t.Selected, Action: new PlayerRowAction.Audio(t.Index!.Value))));
                break;
            case PlayerPanelKind.Quality:
                if (state.Note != null) rows.Add(new PlayerRow(PlayerRowKind.Note, state.Note));
                if (state.CanPlayOriginal)
                    rows.Add(new PlayerRow(PlayerRowKind.Choice, PlayerText.PlayOriginal, Supporting: PlayerText.PlayOriginalHint, Icon: "rotate-ccw", Action: new PlayerRowAction.PlayOriginal()));
                Choices(state.Qualities.Select(q => new PlayerRow(PlayerRowKind.Choice, q.Label, q.Selected, q.Hint, Action: new PlayerRowAction.Quality(q.Id))));
                break;
            case PlayerPanelKind.Chapters:
                var playing = PlayerText.ChapterAt(state.Chapters, positionMs);
                Choices(state.Chapters.Select((c, i) => new PlayerRow(PlayerRowKind.Choice, PlayerText.ChapterTitle(c, i), i == playing, PlayerText.Time(c.StartMs), Action: new PlayerRowAction.Chapter(c.StartMs))));
                break;
            case PlayerPanelKind.Speed:
                Choices(PlaybackSpeeds.All.Where(r => r == 1 || state.Speeds.Contains(r)).Select(r => new PlayerRow(PlayerRowKind.Choice, PlaybackSpeeds.Label(r), r == state.Speed, Action: new PlayerRowAction.Speed(r))));
                break;
            case PlayerPanelKind.Info:
                return Info(readout != null ? Readout.Sections(readout) : new MediaFactBlock[0], waiting: readout?.Details == null);
        }
        return new PlayerPanel(kind, Title(kind), rows, focus ?? 0);
    }

    /// <summary>
    /// Playback details of <paramref name="sections"/>, each under its heading, with nothing to
    /// choose; "Asking the server…" first while <paramref name="waiting"/> for how it plays. A
    /// film's and a live channel's.
    /// </summary>
    public static PlayerPanel Info(IReadOnlyList<MediaFactBlock> sections, bool waiting)
    {
        var rows = new List<PlayerRow>();
        if (waiting) rows.Add(new PlayerRow(PlayerRowKind.Note, PlayerText.InfoWaiting));
        foreach (var section in sections)
        {
            rows.Add(new PlayerRow(PlayerRowKind.Heading, section.Title));
            rows.AddRange(section.Facts.Select(f => new PlayerRow(PlayerRowKind.Fact, f.Label, Value: f.Value)));
        }
        return new PlayerPanel(PlayerPanelKind.Info, Title(PlayerPanelKind.Info), rows, 0);
    }
}
