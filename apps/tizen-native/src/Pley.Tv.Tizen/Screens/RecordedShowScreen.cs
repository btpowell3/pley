using System;
using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Live;
using Pley.Tv.Core.Ui;
using Pley.Tv.Tizen.Kit;
using Tizen.NUI;
using Tizen.NUI.BaseComponents;

namespace Pley.Tv.Tizen.Screens;

/// <summary>Live TV's Recordings view as rows (the Android app's recordings rows): what each row shows, and what its tiles open.</summary>
static class RecordingsView
{
    /// <summary>What the rows draw, to draw them again only when it changed.</summary>
    public static string Key(RecordingRows rows, string origin, long now)
    {
        var clock = LiveClock.Local;
        static string Of(TileModel t) => $"{t.Id}/{t.Title}/{t.Subtitle}/{t.Progress}/{t.Watched}/{t.Unwatched}/{string.Join(" ", t.Images)}";
        return string.Join("\n", new[]
        {
            string.Join(",", rows.Recent.Select(r => Of(RecordingRules.Tile(r, origin, now, clock)))),
            string.Join(",", rows.Shows.Select(s => Of(RecordingRules.Tile(s, origin)))),
            string.Join(",", rows.Films.Select(r => Of(RecordingRules.Tile(r, origin, now, clock)))),
        });
    }

    /// <summary>
    /// Recently recorded, Shows and Films, each a row of wide tiles with its heading, as Home's rows
    /// (those without a recording aren't drawn), the first at <paramref name="top"/>, where the
    /// others come up to with focus. A recording plays; a show opens its page. The rows go in
    /// <paramref name="made"/>, for the page to dispose each one: a view's Dispose leaves its children.
    /// </summary>
    public static RowColumnView Rows(RecordingRows rows, RecordingsModel model, KeyRepeatGate gate, Images images, float top, Func<bool> toRail, Func<FocusItem, bool> focusItem,
        ICollection<RowView> made)
    {
        var column = new RowColumnView(gate, top, headerY: top);
        var origin = model.Origin;
        var now = model.Now;
        var clock = LiveClock.Local;
        void Add(RowView row)
        {
            column.Add(row);
            made.Add(row);
        }
        void Recordings(string title, IReadOnlyList<LiveRecording> list)
        {
            if (list.Count == 0) return;
            Add(new RowView(title, list.Select(r => RecordingRules.Tile(r, origin, now, clock)).ToList(), TileKind.Landscape, gate, images,
                tile =>
                {
                    if (list.FirstOrDefault(one => one.Id == tile.Id) is { } recording) model.Play(recording);
                }, null, toRail, focusItem: focusItem));
        }
        Recordings(LiveText.RecentRow, rows.Recent);
        if (rows.Shows.Count > 0)
        {
            Add(new RowView(LiveText.ShowsRow, rows.Shows.Select(s => RecordingRules.Tile(s, origin)).ToList(), TileKind.Landscape, gate, images,
                tile =>
                {
                    if (rows.Shows.FirstOrDefault(one => one.Latest.Id == tile.Id) is { } show) model.Open(show);
                }, null, toRail, focusItem: focusItem));
        }
        Recordings(LiveText.FilmsRow, rows.Films);
        return column;
    }
}

/// <summary>
/// A recorded show (the Android app's TvRecordedShowScreen): its title at the gutter and how many
/// episodes it has under it, then its recordings newest first as an item page's episode row, each
/// with what it is, its channel, its day and how long it is (or is left), its resume line or
/// watched mark. OK plays one from where it was stopped. It asks again as the recordings change;
/// once the show has none that plays, the page closes, back to the recordings.
/// </summary>
sealed class RecordedShowScreen : ShellPage
{
    const float MessageWidth = 520;
    static readonly float CountTop = PleyTv.SafeVertical + PleyType.PageTitle.Line + 4;
    /// <summary>Where the episodes' row starts: 40 under the count, as on Android TV.</summary>
    static readonly float RowTop = CountTop + PleyType.Body.Line + 40;

    readonly RecordingsModel model;
    readonly RecordedShowPage page;
    readonly KeyRepeatGate gate;
    readonly Images images;
    readonly IDisposable watch;
    readonly View body = new View { WidthResizePolicy = ResizePolicyType.FillToParent, HeightResizePolicy = ResizePolicyType.FillToParent };
    readonly TextLabel heading;
    readonly TextLabel count;
    IReadOnlyList<LiveRecording> episodes = Array.Empty<LiveRecording>();
    /// <summary>The episodes' row, disposed here as it goes: a view's Dispose leaves its children.</summary>
    RowView? row;
    /// <summary>What the page draws now: drawn again only when it changes.</summary>
    string shown = "";
    bool gone;

    public RecordedShowScreen(TvShell shell, RecordingsModel model, RecordedShowPage page, Images images, KeyRepeatGate gate)
        : base(shell, page, "recorded-show")
    {
        this.model = model;
        this.page = page;
        this.gate = gate;
        this.images = images;
        View.BackgroundColor = PleyColors.Bg;
        var width = PleyTv.CanvasWidth - PleyTv.Gutter - PleyTv.SafeHorizontal;
        heading = Text.Label(page.Title, PleyType.PageTitle, PleyColors.Fg, width: width);
        heading.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(PleyTv.SafeVertical));
        View.Add(heading);
        count = Text.Label("", PleyType.Body, PleyColors.Muted, width: width);
        count.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(CountTop));
        View.Add(count);
        View.Add(body);
        model.PlayRequested += OnPlay;
        watch = model.State.Watch(Show);
    }

    public override void Enter()
    {
        if (!Tree.Enter(Group) && !Wait()) Shell.FocusRail();
    }

    public override void Gone()
    {
        gone = true;
        model.PlayRequested -= OnPlay;
        watch.Dispose();
        model.Dispose();
        row?.Dispose();
        row = null;
    }

    void OnPlay(PlayRequest request)
    {
        if (!gone) Shell.Play?.Invoke(request);
    }

    void Show(RecordingsState state)
    {
        if (gone) return;
        switch (state)
        {
            case RecordingsState.Failed failed:
                Message(LiveText.RecordingsMessage(failed.Error));
                return;
            case RecordingsState.Ready ready when ready.Rows.Show(page.Group) is { } show:
                Episodes(show);
                return;
            case RecordingsState.Ready:
                // Every recording of it went (deleted on the web, say).
                Shell.Close(this);
                return;
        }
    }

    /// <summary>
    /// The show's recordings in a row, focus staying on the one it was on (on the one in its place once
    /// it's deleted), or coming back to it from the rail.
    /// </summary>
    void Episodes(RecordedShow show)
    {
        var now = model.Now;
        var clock = LiveClock.Local;
        var tiles = show.Episodes.Select(r => RecordingRules.EpisodeTile(r, model.Origin, now, clock)).ToList();
        var key = "row\n" + show.Title + "\n" + string.Join("\n", tiles.Select(t => $"{t.Id}/{t.Title}/{t.Subtitle}/{t.Progress}/{t.Watched}"));
        if (key == shown) return;
        shown = key;
        Text.Show(heading, show.Title);
        Text.Show(count, LiveText.Episodes(show.Count));
        // Focus on the page (waiting for them, too) or nowhere goes to them; elsewhere (the rail) it stays there.
        var takesFocus = Tree.Current == null || Within(Tree.Current, Group);
        var last = Group.LastSpot;
        Clear();
        episodes = show.Episodes;
        var column = new RowColumnView(gate, RowTop, headerY: RowTop);
        row = new RowView(null, tiles, TileKind.Episode, gate, images,
            tile =>
            {
                if (episodes.FirstOrDefault(r => r.Id == tile.Id) is { } recording) model.Play(recording);
            }, null, Shell.FocusRail, focusItem: Tree.Focus);
        column.Add(row);
        body.Add(column);
        Group.Add(column.Group);
        Waited();
        if (last != null) column.Group.RememberSpot(last);
        if (takesFocus) Tree.Enter(column.Group);
    }

    /// <summary>Why there is nothing to show: the title in Section, the sentence in Body Muted, and Try again.</summary>
    void Message(LibraryMessage why)
    {
        var key = "message\n" + why.Title + "\n" + why.Body;
        if (key == shown) return;
        shown = key;
        // Focus on the page (or nowhere) stays on it; elsewhere (the rail, the player) it stays there.
        var hadFocus = Tree.Current == null || Within(Tree.Current, Group);
        Clear();
        Text.Show(count, "");
        var view = new View { Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(CountTop + 24)) };
        view.Add(Text.Label(why.Title, PleyType.Section, PleyColors.Fg, width: MessageWidth));
        var words = Text.Label(why.Body, PleyType.Body, PleyColors.Muted, maxLines: 3, width: MessageWidth);
        words.VerticalAlignment = VerticalAlignment.Top;
        words.PositionY = Ui.Dp(PleyType.Section.Line + 8);
        view.Add(words);
        var buttons = new ButtonRow();
        buttons.Add(new ButtonView(LiveText.Retry, ButtonKind.Pill, model.Retry, iconName: "refresh-cw"));
        buttons.PositionY = Ui.Dp(PleyType.Section.Line + 8 + PleyType.Body.Line * 2 + 24);
        view.Add(buttons);
        Group.Add(buttons.Group);
        body.Add(view);
        Waited();
        if (hadFocus) Tree.Enter(Group);
    }

    /// <summary>Takes the row or the message away.</summary>
    void Clear()
    {
        row?.Dispose();
        row = null;
        Group.Clear();
        foreach (var child in body.Children.ToList())
        {
            body.Remove(child);
            child.Dispose();
        }
    }

    static bool Within(FocusNode node, FocusGroup group)
    {
        for (var n = node.Parent; n != null; n = n.Parent)
            if (n == group) return true;
        return false;
    }
}
