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
using Timer = Tizen.NUI.Timer;

namespace Pley.Tv.Tizen.Screens;

/// <summary>
/// Live TV (the Android app's TvLiveTvScreen): "Live TV" with the Guide and Channels tabs, and
/// Recordings while there are some; down the left the categories under the search (Favorites,
/// Recently watched, All channels, then the provider's groups, those of a region under it); beside
/// them the chosen category's guide (the page's first focus) or tiles, a page of channels loaded at
/// a time, opening on the channel last watched. OK on a channel watches it in the live player;
/// holding OK (or Menu, or Info) opens what's on in a side panel, with Watch and the favorite.
/// Recordings has the page to itself, without the categories: Recently recorded, Shows and Films
/// as rows of wide tiles, as Home draws its rows. OK on a recording plays it from where it was
/// stopped; on a show, opens its page. With recordings and no channels, Recordings is the only tab.
/// </summary>
sealed class LiveTvScreen : ShellPage
{
    const float HeaderHeight = 40, ContentTop = PleyTv.SafeVertical + HeaderHeight + 16, CategoriesLeft = PleyTv.Gutter - LiveCategories.Inset;
    const float ContentLeft = CategoriesLeft + LiveCategories.Width + 16, MessageWidth = 520;

    readonly Shell layers;
    readonly LiveTvModel model;
    readonly Action<LiveWatch, Action> play;
    readonly Action<PageKey> go;
    readonly Images images;
    readonly KeyRepeatGate gate;
    readonly List<IDisposable> watches = new List<IDisposable>();
    readonly View tabsView = new View();
    readonly FocusGroup tabs = new FocusGroup(Axis.Row, "tabs");
    readonly ButtonView guideTab;
    readonly ButtonView channelsTab;
    readonly ButtonView recordingsTab;
    readonly FocusGroup body = new FocusGroup(Axis.Row, "body");
    readonly TextInput search;
    readonly CategoryColumnView categories;
    readonly View contentView = new View();
    readonly FocusGroup content = new FocusGroup(Axis.Column, "content");
    readonly View notice;
    readonly TextLabel noticeText;
    readonly Timer noticeTimer = new Timer((uint)LiveTvModel.NoticeMs);
    /// <summary>The Recordings view: its rows, or why there are none.</summary>
    readonly View recordingsView = new View();
    readonly FocusGroup recordingsGroup = new FocusGroup(Axis.Column, "recordings");
    /// <summary>The recordings' rows, each disposed here as they go: a view's Dispose leaves its children.</summary>
    readonly List<RowView> recordingRows = new List<RowView>();
    RecordingsModel? recordings;
    IDisposable? recordingsWatch;
    /// <summary>What the Recordings view draws now: drawn again when it changes.</summary>
    string? recordingsShown;
    /// <summary>Focus was sent to the recordings (the page opened on them, or the channels went): they take it as they show.</summary>
    bool toRecordings;
    /// <summary>The tabs drawn, and the one that shows.</summary>
    string? tabsShown;
    LiveTab? tabShown;
    View? message;
    GuideView? guide;
    ChannelCardsView? cards;
    /// <summary>What the content shows now: drawn again when it changes.</summary>
    string? shown;
    bool allowedShown = true;
    (LiveGroups? Groups, LiveCategory Category, IReadOnlyList<LiveGroup> Found)? categoriesShown;
    /// <summary>Focus was sent to the channels (the page opened, a category chosen, a search made): they take it as they show.</summary>
    bool toContent = true;
    bool gone;

    /// <param name="play">Opens the live player on a channel; the action given is called once it closes.</param>
    /// <param name="go">Opens another page: a recorded show's.</param>
    public LiveTvScreen(TvShell shell, Shell layers, LiveTvModel model, Images images, KeyRepeatGate gate, Action<LiveWatch, Action> play, Action<PageKey> go)
        : base(shell, new PageKey.LiveTv(), "live")
    {
        this.layers = layers;
        this.model = model;
        this.play = play;
        this.go = go;
        this.images = images;
        this.gate = gate;

        var title = Text.Label(LiveText.Title, PleyType.PageTitle, PleyColors.Fg, width: 400);
        title.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(PleyTv.SafeVertical + (HeaderHeight - PleyType.PageTitle.Line) / 2));
        View.Add(title);
        guideTab = new ButtonView(LiveText.Guide, ButtonKind.Text, () => model.SetView(LiveView.Guide));
        channelsTab = new ButtonView(LiveText.Channels, ButtonKind.Text, () => model.SetView(LiveView.Channels));
        // Chosen from the tabs, the recordings leave focus on their tab, as on Android TV.
        recordingsTab = new ButtonView(LiveText.Recordings, ButtonKind.Text, model.ShowRecordings);
        View.Add(tabsView);
        tabs.Exit = d => d == Direction.Left && Scrolling.Left(gate, Shell.FocusRail);

        search = new TextInput(layers.Input, LiveCategories.Width - (LiveCategories.Inset - 10), LiveText.Search, iconName: "search");
        search.Changed += q =>
        {
            if (!gone) model.SetQuery(q);
        };
        search.Submitted = () =>
        {
            toContent = true;
            Tree.Enter(content);
        };
        categories = new CategoryColumnView(Tree, LiveCategories.Width, PleyTv.CanvasHeight - ContentTop, search)
        {
            Position = new Position(Ui.Dp(CategoriesLeft), Ui.Dp(ContentTop)),
            Chosen = Choose,
        };
        categories.Group.Exit = d => d == Direction.Left && Scrolling.Left(gate, Shell.FocusRail);
        View.Add(categories);
        contentView.Position = new Position(Ui.Dp(ContentLeft), Ui.Dp(ContentTop));
        View.Add(contentView);
        recordingsView.Hide();
        View.Add(recordingsView);

        Group.Add(tabs);
        Group.Add(body);
        // Up from the top of the categories, the guide or the recordings goes to the tabs on a
        // press; a held Up stops there, as a held Left stops at a row's start rather than open the rail.
        body.Exit = d => d == Direction.Up && gate.Holding;

        notice = new View { CornerRadius = Ui.Dp(PleyShape.ControlRadius), BackgroundColor = PleyColors.Surface3 };
        noticeText = Text.Label("", PleyType.Body, PleyColors.Fg);
        noticeText.Position = new Position(Ui.Dp(20), 0);
        notice.Add(noticeText);
        notice.Hide();
        View.Add(notice);
        noticeTimer.Tick += (_, _) =>
        {
            if (!gone) notice.Hide();
            return false;
        };

        model.WatchRequested += Watch;
        model.Told += Told;
        watches.Add(model.State.Watch(OnState));
        watches.Add(model.Channels.Watch(_ => ShowContent()));
        watches.Add(model.Guide.Watch(g => guide?.SetPrograms(g)));
        watches.Add(model.Now.Watch(now =>
        {
            guide?.SetNow(now);
            cards?.SetNow(now);
        }));
        watches.Add(model.Landing.Watch(l =>
        {
            guide?.Land(l);
            cards?.Land(l);
        }));
    }

    public override void Enter()
    {
        if (allowedShown && tabShown == LiveTab.Recordings)
        {
            if (Tree.Enter(recordingsGroup)) return;
            // The recordings take focus as they show.
            toRecordings = true;
            if (Tree.Focus(recordingsTab.Item)) return;
            Shell.FocusRail();
            return;
        }
        if (Tree.Enter(content)) return;
        if (allowedShown && categories.FocusShown()) return;
        Shell.FocusRail();
    }

    /// <summary>
    /// Back goes up a step at a time: the guide back to now first, then from the guide or the
    /// channels to the categories, then (the shell's) to the rail; not from the guide to the rail.
    /// </summary>
    public override bool Back()
    {
        if (guide?.Back() == true) return true;
        return allowedShown && Tree.Current is { } at && InContent(at) && categories.FocusShown();
    }

    public override void Gone()
    {
        gone = true;
        noticeTimer.Stop();
        model.WatchRequested -= Watch;
        model.Told -= Told;
        foreach (var w in watches) w.Dispose();
        watches.Clear();
        if (recordings != null)
        {
            recordings.PlayRequested -= PlayRecording;
            recordings.ShowRequested -= OpenShow;
        }
        recordingsWatch?.Dispose();
        DropRecordingRows();
        model.Dispose();
    }

    void OnState(LivePage page)
    {
        Profile.Mark("live page: state");
        if (gone) return;
        var started = Profile.Start();
        if (page.Allowed != allowedShown)
        {
            allowedShown = page.Allowed;
            if (!page.Allowed)
            {
                var hadFocus = InPage(Tree.Current);
                tabsView.Hide();
                categories.Hide();
                tabs.Clear();
                body.Clear();
                shown = null;
                ClearContent();
                ClearRecordings();
                recordingsView.Hide();
                tabsShown = null;
                tabShown = null;
                var m = Message(LiveText.NotAllowedTitle, LiveText.NotAllowedBody, null);
                m.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(ContentTop + 24));
                View.Add(m);
                message = m;
                if (hadFocus) Shell.FocusRail();
                return;
            }
            // Open again (an administrator changed it): the page as it was, its tabs and body drawn below.
            message?.Dispose();
            message = null;
            tabsView.Show();
        }
        if (!page.Allowed) return;
        LayTabs(page.Tabs, page.Tab);
        Tab(guideTab, page.Tab == LiveTab.Guide);
        Tab(channelsTab, page.Tab == LiveTab.Channels);
        Tab(recordingsTab, page.Tab == LiveTab.Recordings);
        tabs.RememberChild(Math.Max(0, IndexOf(page.Tabs, page.Tab)));
        if (page.Tab != tabShown) ShowTab(page.Tab);
        if (page.Tab == LiveTab.Recordings)
        {
            Profile.Took("live page: state shown", started);
            return;
        }
        var wanted = (page.Groups, page.Category, page.Found);
        if (categoriesShown is not { } was || was.Groups != wanted.Groups || was.Category != wanted.Category || !was.Found.SequenceEqual(wanted.Found))
        {
            categoriesShown = wanted;
            categories.Show(page.Groups, page.Category, page.Found);
        }
        ShowContent();
        Profile.Took("live page: state shown", started);
    }

    static void Tab(ButtonView tab, bool on)
    {
        tab.Rest = on ? PleyColors.Surface3 : Color.Transparent;
        tab.Ink = on ? PleyColors.Fg : PleyColors.Muted;
    }

    /// <summary>The channels as the category's state says: why there are none, or the guide or the tiles.</summary>
    void ShowContent()
    {
        if (gone) return;
        var page = model.State.Value;
        if (!page.Allowed || tabShown == LiveTab.Recordings) return;
        var pages = model.Channels.Value;
        var kind = pages.Total == null ? pages.Error != null ? "failed" : "loading" : pages.Total == 0 ? "empty" : "list";
        var key = $"{kind}|{page.View}|{page.Listed.Key}|{(kind == "empty" ? page.Query.Trim() : "")}";
        if (key != shown)
        {
            var hadFocus = Tree.Current != null && InContent(Tree.Current);
            var elsewhere = Tree.Current != null && !hadFocus && !InPage(Tree.Current);
            shown = key;
            ClearContent();
            switch (kind)
            {
                case "failed":
                    var e = pages.Error!;
                    var failed = Message(Errors.Unreachable(e) ? Errors.OfflineTitle : LiveText.Failed, Errors.Unreachable(e) ? Errors.OfflineBody(e) : Errors.Message(e), model.Retry);
                    failed.PositionY = Ui.Dp(24);
                    contentView.Add(failed);
                    message = failed;
                    break;
                case "empty":
                    var (t, b) = Empty(page);
                    var empty = Message(t, b, null);
                    empty.PositionY = Ui.Dp(24);
                    contentView.Add(empty);
                    message = empty;
                    break;
                case "list":
                    MakeList(page);
                    break;
            }
            // Shown as a search is typed, the list leaves focus in the search; sent there, or with focus gone, it takes it.
            if (!elsewhere && (toContent || hadFocus || Tree.Current == null || !categories.HoldsFocus) && content.CanTakeFocus)
            {
                if (Tree.Enter(content)) toContent = false;
            }
            else if (hadFocus && !content.CanTakeFocus) categories.FocusShown();
        }
        guide?.SetPages(pages);
        cards?.SetPages(pages);
    }

    void MakeList(LivePage page)
    {
        var width = PleyTv.CanvasWidth - ContentLeft - PleyTv.SafeHorizontal;
        var height = PleyTv.CanvasHeight - ContentTop;
        if (page.View == LiveView.Guide)
        {
            guide = new GuideView(model, images, gate, page.Listed, page.Origin, width, height, categories.FocusShown, model.Watch, Details);
            contentView.Add(guide);
            content.Add(guide.Item);
            guide.SetPages(model.Channels.Value);
            guide.SetPrograms(model.Guide.Value);
            guide.Land(model.Landing.Value);
        }
        else
        {
            cards = new ChannelCardsView(model, images, gate, page.Listed, page.Origin, width + PleyTv.SafeHorizontal, height, categories.FocusShown, model.Watch, Details);
            contentView.Add(cards);
            content.Add(cards.Item);
            cards.SetPages(model.Channels.Value);
            cards.Land(model.Landing.Value);
        }
    }

    void ClearContent()
    {
        content.Clear();
        foreach (var child in contentView.Children.ToList())
        {
            contentView.Remove(child);
            child.Dispose();
        }
        if (message != null && message.GetParent() != null && message.GetParent() != contentView)
        {
            message.Unparent();
            message.Dispose();
        }
        message = null;
        guide = null;
        cards = null;
    }

    /// <summary>A category or search without channels: why, in its own words.</summary>
    static (string Title, string Body) Empty(LivePage page)
    {
        if (page.Searching) return (LiveText.NoMatchTitle, LiveText.NoMatchSearch(page.Query));
        return page.Category switch
        {
            LiveCategory.Favorites => (LiveText.NoneFavoritesTitle, LiveText.NoneFavoritesBody),
            LiveCategory.Recent => (LiveText.NoneRecentTitle, LiveText.NoneRecentBody),
            LiveCategory.Group => (LiveText.NoMatch, ""),
            _ => (LiveText.NoneTitle, LiveText.NoneBody),
        };
    }

    /// <summary>The title in Section, the sentence in Body Muted, and Try again when there is something to try (in <paramref name="into"/>, the channels' by default).</summary>
    View Message(string title, string text, Action? retry, FocusGroup? into = null)
    {
        var view = new View();
        view.Add(Text.Label(title, PleyType.Section, PleyColors.Fg, width: MessageWidth));
        if (text.Length > 0)
        {
            var words = Text.Label(text, PleyType.Body, PleyColors.Muted, maxLines: 3, width: MessageWidth);
            words.VerticalAlignment = VerticalAlignment.Top;
            words.PositionY = Ui.Dp(PleyType.Section.Line + 8);
            view.Add(words);
        }
        if (retry != null)
        {
            var buttons = new ButtonRow();
            buttons.Add(new ButtonView(LiveText.Retry, ButtonKind.Pill, retry, iconName: "refresh-cw"));
            buttons.PositionY = Ui.Dp(PleyType.Section.Line + 8 + PleyType.Body.Line * 2 + 24);
            view.Add(buttons);
            (into ?? content).Add(buttons.Group);
        }
        return view;
    }

    /// <summary>The tabs the page has, from the right edge, 8 apart: Guide and Channels, Recordings while there are some; <paramref name="showing"/> is the one that shows.</summary>
    void LayTabs(IReadOnlyList<LiveTab> list, LiveTab showing)
    {
        var key = string.Join(",", list);
        if (key == tabsShown) return;
        tabsShown = key;
        var hadFocus = Tree.Current != null && Within(Tree.Current, tabs);
        foreach (var button in new[] { guideTab, channelsTab, recordingsTab })
            if (button.GetParent() == tabsView) tabsView.Remove(button);
        tabs.Clear();
        var x = 0f;
        var width = 0f;
        foreach (var tab in list)
        {
            var button = TabButton(tab);
            if (width > 0) width += 8;
            button.PositionX = Ui.Dp(x);
            tabsView.Add(button);
            tabs.Add(button.Item);
            x += button.WidthDp + 8;
            width += button.WidthDp;
        }
        tabsView.Position = new Position(Ui.Dp(PleyTv.CanvasWidth - PleyTv.SafeHorizontal - width), Ui.Dp(PleyTv.SafeVertical));
        // A tab that went had focus: the one that shows takes it.
        if (hadFocus && !Within(Tree.Current!, tabs)) Tree.Focus(TabButton(showing).Item);
    }

    ButtonView TabButton(LiveTab tab) => tab switch
    {
        LiveTab.Guide => guideTab,
        LiveTab.Channels => channelsTab,
        _ => recordingsTab,
    };

    static int IndexOf(IReadOnlyList<LiveTab> list, LiveTab tab)
    {
        for (var i = 0; i < list.Count; i++)
            if (list[i] == tab) return i;
        return -1;
    }

    /// <summary>
    /// The body for <paramref name="tab"/>: the recordings across the page, or the categories and
    /// the channels beside them, drawn again as they were.
    /// </summary>
    void ShowTab(LiveTab tab)
    {
        var was = tabShown;
        tabShown = tab;
        if (tab == LiveTab.Recordings)
        {
            // Focus in the categories or the channels (the channels went while it was there) goes to the recordings.
            var hadFocus = Tree.Current != null && Within(Tree.Current, body);
            categories.Hide();
            ClearContent();
            shown = null;
            body.Clear();
            body.Add(recordingsGroup);
            recordingsView.Show();
            if (hadFocus) toRecordings = true;
            recordingsShown = null;
            // Heard the first time, they show as they are heard.
            if (recordings == null) Follow(model.Recordings);
            else ShowRecordings(recordings.State.Value);
            if (hadFocus && (Tree.Current == null || !Within(Tree.Current, recordingsGroup))) Tree.Focus(recordingsTab.Item);
            return;
        }
        if (was is LiveTab.Guide or LiveTab.Channels) return;
        // From the recordings, or drawn for the first time: the categories and the channels. Focus on
        // a recording (the last of them went while it was there) goes to the tab that shows.
        var onRecording = Tree.Current != null && Within(Tree.Current, recordingsGroup);
        toRecordings = false;
        ClearRecordings();
        recordingsView.Hide();
        body.Clear();
        body.Add(categories.Group);
        body.Add(content);
        categories.Show();
        categoriesShown = null;
        shown = null;
        if (onRecording) Tree.Focus(TabButton(tab).Item);
    }

    /// <summary>Hears the recordings once: what to play and which show to open, and their state.</summary>
    void Follow(RecordingsModel heard)
    {
        recordings = heard;
        heard.PlayRequested += PlayRecording;
        heard.ShowRequested += OpenShow;
        recordingsWatch = heard.State.Watch(ShowRecordings);
    }

    void PlayRecording(PlayRequest request)
    {
        if (!gone) Shell.Play?.Invoke(request);
    }

    void OpenShow(RecordedShowPage page)
    {
        if (!gone) go(page);
    }

    /// <summary>
    /// The recordings as their state says: nothing while they load, why there are none, or their
    /// rows, focus staying on the tile it was on when they come again (on the one in its place once
    /// it's deleted), or coming back to it from the rail or a show's page.
    /// </summary>
    void ShowRecordings(RecordingsState state)
    {
        if (gone || tabShown != LiveTab.Recordings || recordings == null) return;
        var key = state switch
        {
            RecordingsState.Failed => "failed",
            RecordingsState.Ready { Rows.Empty: true } => "empty",
            RecordingsState.Ready ready => "rows\n" + RecordingsView.Key(ready.Rows, recordings.Origin, recordings.Now),
            _ => "loading",
        };
        if (key == recordingsShown) return;
        var current = Tree.Current;
        var hadFocus = current != null && Within(current, recordingsGroup);
        var last = recordingsGroup.LastSpot;
        ClearRecordings();
        recordingsShown = key;
        switch (state)
        {
            case RecordingsState.Failed failed:
                var why = LiveText.RecordingsMessage(failed.Error);
                var problem = Message(why.Title, why.Body, recordings.Retry, recordingsGroup);
                problem.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(ContentTop + 24));
                recordingsView.Add(problem);
                break;
            case RecordingsState.Ready { Rows.Empty: true }:
                var empty = Message(LiveText.NoRecordingsTitle, LiveText.NoRecordingsHint, null, recordingsGroup);
                empty.Position = new Position(Ui.Dp(PleyTv.Gutter), Ui.Dp(ContentTop + 24));
                recordingsView.Add(empty);
                break;
            case RecordingsState.Ready ready:
                var column = RecordingsView.Rows(ready.Rows, recordings, gate, images, ContentTop, Shell.FocusRail, Tree.Focus, recordingRows);
                recordingsView.Add(column);
                recordingsGroup.Add(column.Group);
                break;
        }
        if (last != null) recordingsGroup.RememberSpot(last);
        // Sent here, it takes focus unless focus went elsewhere (the rail) meanwhile.
        if ((hadFocus || (toRecordings && (Tree.Current == null || InPage(Tree.Current)))) && recordingsGroup.CanTakeFocus)
        {
            if (Tree.Enter(recordingsGroup)) toRecordings = false;
        }
        else if (hadFocus)
        {
            // Asked again (Try again): the rows take focus back as they come.
            if (state is RecordingsState.Loading) toRecordings = true;
            Tree.Focus(recordingsTab.Item);
        }
    }

    /// <summary>Takes the recordings' rows or message away.</summary>
    void ClearRecordings()
    {
        DropRecordingRows();
        recordingsGroup.Clear();
        foreach (var child in recordingsView.Children.ToList())
        {
            recordingsView.Remove(child);
            child.Dispose();
        }
        recordingsShown = null;
    }

    void DropRecordingRows()
    {
        foreach (var row in recordingRows) row.Dispose();
        recordingRows.Clear();
    }

    static bool Within(FocusNode node, FocusGroup group)
    {
        for (var n = node.Parent; n != null; n = n.Parent)
            if (n == group) return true;
        return false;
    }

    /// <summary>A category chosen: its channels show, and take focus; a search ends.</summary>
    void Choose(LiveCategory category)
    {
        toContent = true;
        if (search.Value.Length > 0) search.Value = "";
        model.SetCategory(category);
        if (content.CanTakeFocus && Tree.Enter(content)) toContent = false;
    }

    void Details(LiveChannel channel, LiveProgram? program)
    {
        var page = model.State.Value;
        var name = LiveRules.ChannelName(channel, page.Listed);
        new ProgramPanelSheet(layers, images, channel, name, program, page.Origin, model.Now.Value, () => model.Watch(channel), model.ToggleFavorite).Show();
    }

    void Watch(LiveWatch watch)
    {
        if (gone) return;
        // Back from the player, the list opens at the channel watched.
        play(watch, () =>
        {
            if (!gone) model.Returned();
        });
    }

    void Told(Exception e)
    {
        if (gone) return;
        noticeText.Text = LiveText.FavoriteFailed(e);
        var w = noticeText.NaturalSize.Width;
        noticeText.Size = new Size(w + 2, Ui.Dp(PleyType.Body.Line + 24));
        notice.Size = new Size(w + Ui.Dp(40), Ui.Dp(PleyType.Body.Line + 24));
        notice.Position = new Position((Ui.Dp(PleyTv.CanvasWidth) - notice.SizeWidth) / 2, Ui.Dp(PleyTv.CanvasHeight - 32 - PleyType.Body.Line - 24));
        notice.Show();
        notice.RaiseToTop();
        noticeTimer.Stop();
        noticeTimer.Start();
    }

    bool InContent(FocusNode node)
    {
        for (var n = node.Parent; n != null; n = n.Parent)
            if (n == content) return true;
        return false;
    }

    bool InPage(FocusNode? node)
    {
        if (node == null) return false;
        for (var n = node.Parent; n != null; n = n.Parent)
            if (n == Group) return true;
        return false;
    }
}
