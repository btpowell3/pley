using System;
using System.Collections.Generic;
using Pley.Tv.Core;
using Pley.Tv.Core.Requests;
using Pley.Tv.Core.Ui;
using Tizen.NUI;
using Tizen.NUI.BaseComponents;

namespace Pley.Tv.Tizen.Kit;

/// <summary>Who the rail's avatar shows: the profile's name, its avatar_color and its picture's full address, drawn as every avatar is (<see cref="AvatarView"/>).</summary>
sealed record RailProfile(string Name, string? AvatarColor, string? Picture);

/// <summary>
/// The rail (the Android app's TvRail, design spec §2.1): 56 dp entries collapsed, 256 open, 40
/// tall. The avatar at the top switches profiles; then the entries, 4 apart from y = 67; Settings at
/// the foot, at y = 473. Nine entries fit between them: more scroll as focus moves along them
/// (<see cref="Rail.Scroll"/>), clipped from the avatar's foot to Settings' top, which stay put.
/// Collapsed, the current entry has a 4 × 20 accent mark and its icon in Fg; open, it is a Surface3
/// pill. The focused entry is the accent pill at 1.05. Open (focus in it), the rail is Surface at
/// 96 % with a soft edge, and the page behind it is dimmed.
///
/// It moves as tv-material's drawer does: the panel and the entries widen, the labels fade in as
/// they slide in from the left and fade out where they are, and the dim comes and goes at once. The
/// panel fades over the last 15 % of its way, into the page's dark under the closed entries.
/// Over 200 ms, as the design spec gives the drawer (PleyMotion.OverlayMs); with Reduce motion, it
/// opens and closes in place.
/// </summary>
sealed class RailView : View
{
    /// <summary>The avatar's entry: 48 tall from y = 15, so its circle sits at y = 23; the entries' view starts at its foot.</summary>
    const float AvatarTop = 15, AvatarHeight = 48, AvatarSize = 32, ViewTop = AvatarTop + AvatarHeight;
    /// <summary>40 dp entries on a 44 dp pitch from y = 67; Settings at the foot.</summary>
    const float EntryHeight = Rail.EntryHeight, SettingsY = Rail.SettingsY;
    /// <summary>The open rail's soft right edge.</summary>
    const float Shadow = 64;
    /// <summary>How far a label slides in from: a little, not tv-material's whole width, since an entry doesn't clip it and it would cross the icon.</summary>
    const float LabelSlide = 24;
    /// <summary>
    /// The last of the panel's way, as a part of it (30 dp), over which it fades into the closed
    /// rail's dark, as on Android TV: on the cubic ease out, the first 5 % of the time opening and
    /// the last 53 % closing.
    /// </summary>
    const float Fade = 0.15f;
    static readonly int FadeInMs = (int)MathF.Round(PleyMotion.OverlayMs * (1 - MathF.Cbrt(1 - Fade)));
    static readonly int FadeOutFromMs = (int)MathF.Round(PleyMotion.OverlayMs * (1 - MathF.Cbrt(Fade)));

    readonly FocusTree tree;
    readonly View panel;
    readonly View edge;
    readonly List<Entry> entries = new List<Entry>();
    readonly Entry avatar;
    /// <summary>Where the profile's 32 dp avatar goes: a Surface3 circle while who is watching isn't known.</summary>
    readonly View avatarSlot;
    AvatarView? avatarView;
    RailProfile? profile;
    readonly Images images;
    readonly Func<bool> reduced;
    /// <summary>The entries' view, clipped from the avatar's foot to Settings' top, and the entries in it, moved to scroll them.</summary>
    readonly View view;
    readonly View track;
    Animation? motion;
    Animation? scrolling;
    string? current;
    /// <summary>The entries above Settings, in order.</summary>
    IReadOnlyList<RailItem> items = Array.Empty<RailItem>();
    bool open;
    /// <summary>How far the entries are scrolled, in dp.</summary>
    float scroll;
    /// <summary>The entries are being made again: focus goes to its entry at once, leaving no animation running on the one that went.</summary>
    bool remaking;

    public RailView(FocusTree tree, Images images, Func<bool> reducedMotion, Action<RailItem> onSelect, Action onProfile)
    {
        this.tree = tree;
        this.images = images;
        reduced = reducedMotion;
        // Over the page and under the rail, as tv-material's scrim is: Bg at 50 %.
        Scrim = new View
        {
            Size = new Size(Ui.Dp(PleyTv.CanvasWidth), Ui.Dp(PleyTv.CanvasHeight)),
            BackgroundColor = new Color(PleyColors.Bg.R, PleyColors.Bg.G, PleyColors.Bg.B, 0.5f),
        };
        Scrim.Hide();
        Size = new Size(Ui.Dp(PleyTv.RailExpanded + Shadow), Ui.Dp(PleyTv.CanvasHeight));
        Group = new FocusGroup(Axis.Column, "rail");
        panel = new View { Size = new Size(Ui.Dp(PleyTv.RailExpanded), SizeHeight), BackgroundColor = new Color(PleyColors.Surface.R, PleyColors.Surface.G, PleyColors.Surface.B, 0.96f) };
        edge = new View { Size = new Size(Ui.Dp(Shadow), SizeHeight), Position = new Position(Ui.Dp(PleyTv.RailExpanded), 0), Background = Gradients.Horizontal(new Color(PleyColors.Surface.R, PleyColors.Surface.G, PleyColors.Surface.B, 0.85f), Color.Transparent) };
        panel.Hide();
        edge.Hide();
        Add(panel);
        Add(edge);

        avatar = new Entry(this, Rail.ProfileItem, null, "", AvatarTop, AvatarHeight, onProfile);
        avatarSlot = new View
        {
            Size = new Size(Ui.Dp(AvatarSize), Ui.Dp(AvatarSize)),
            Position = new Position(Ui.Dp(12), Ui.Dp((AvatarHeight - AvatarSize) / 2)),
            CornerRadius = Ui.Dp(AvatarSize / 2),
            BackgroundColor = PleyColors.Surface3,
        };
        avatar.Box.Add(avatarSlot);
        avatar.SetSecondLine(Strings.T("shell.rail.switchProfile"));
        Group.Add(avatar.Item);
        Add(avatar.Box);
        // As wide as the rail with its edge, so an open entry at 1.05 isn't cut. Clipped to its box:
        // ClipChildren needs a view that draws something, and with nothing to draw cut nothing.
        view = new View
        {
            Size = new Size(Ui.Dp(PleyTv.RailExpanded + Shadow), Ui.Dp(SettingsY - ViewTop)),
            Position = new Position(0, Ui.Dp(ViewTop)),
            ClippingMode = ClippingModeType.ClipToBoundingBox,
        };
        track = new View { Position = new Position(0, Ui.Dp(Rail.FirstEntry - ViewTop)) };
        view.Add(track);
        Add(view);
        this.onSelect = onSelect;
        Group.Add(AddEntry(Rail.SettingsItem, SettingsY, this).Item);
#if PROFILE
        // A profiling build says so, under Settings, where it's never in the way of a page.
        var debug = new TextLabel("DEBUG\nMODE")
        {
            PixelSize = Ui.Dp(8),
            TextColor = Color.Yellow,
            MultiLine = true,
            HorizontalAlignment = HorizontalAlignment.Center,
            Size = new Size(Ui.Dp(PleyTv.RailCollapsed), Ui.Dp(24)),
            Position = new Position(0, Ui.Dp(SettingsY + EntryHeight + 2)),
        };
        Add(debug);
#endif
        // Focus in the rail is what opens it, and places the entry it is on.
        tree.Moved += item =>
        {
            Open(item?.Parent == Group);
            Follow(item);
        };
    }

    readonly Action<RailItem> onSelect;

    public FocusGroup Group { get; }

    /// <summary>The open rail's dim over the page, for the shell to put between the page and the rail.</summary>
    public View Scrim { get; }

    /// <summary>
    /// The entries above Settings, as <see cref="Rail.Items"/> lists them. Focus on an entry stays
    /// on it as they're made again, or goes to the one in its place (<see cref="Rail.Refocus"/>):
    /// left on the entry that went, nothing showed it, and Down went to the avatar.
    /// </summary>
    public void SetItems(IReadOnlyList<RailItem> items)
    {
        this.items = items;
        var place = PlaceOf(tree.Current) ?? -1;
        var focused = place >= 0 && place < Count ? entries.Find(e => e.Item == tree.Current) : null;
        foreach (var e in entries)
        {
            if (e.Id == Rail.SettingsItem.Id) continue;
            Group.Remove(e.Item);
            e.Box.Unparent();
        }
        entries.RemoveAll(e => e.Id != Rail.SettingsItem.Id);
        for (var i = 0; i < items.Count; i++) Group.Insert(1 + i, AddEntry(items[i], i * Rail.Pitch, track).Item);
        Mark();
        if (focused != null)
        {
            var to = Rail.Refocus(focused.Id, place, items);
            remaking = true;
            tree.Focus((FocusItem)Group.Children[1 + to]);
            remaking = false;
        }
        // Made again: the focused entry, else the page's, placed by the same rule; on the avatar or Settings, the scroll within the entries' ends.
        Follow(tree.Current);
    }

    /// <summary>The profile the avatar shows, in its own colors whatever the theme; null while it isn't known.</summary>
    public void SetProfile(RailProfile? shown)
    {
        avatar.SetLabel(shown?.Name ?? "");
        if (shown == profile) return;
        profile = shown;
        if (avatarView != null)
        {
            avatarView.Unparent();
            avatarView.Dispose();
            avatarView = null;
        }
        avatarSlot.BackgroundColor = shown == null ? PleyColors.Surface3 : Color.Transparent;
        if (shown == null) return;
        avatarView = new AvatarView(shown.Name, shown.AvatarColor, shown.Picture, AvatarSize, images);
        avatarSlot.Add(avatarView);
    }

    /// <summary>The entry for the page showing (<see cref="Rail.Current"/>); null on sign-in and Who's watching?.</summary>
    public void SetCurrent(string? id)
    {
        current = id;
        Mark();
        // Closed, the rail shows the page's entry where focus on it would.
        Follow(tree.Current);
    }

    /// <summary>Focus to the current entry (D-pad rule 3: Left from content, Back from a top page), which opens the rail.</summary>
    public bool FocusCurrent()
    {
        var target = entries.Find(e => e.Id == (current ?? "home")) ?? entries.Find(e => e.Id == "home");
        return target != null && tree.Focus(target.Item);
    }

    Entry AddEntry(RailItem item, float y, View parent)
    {
        var e = new Entry(this, item.Id, item.Icon, item.Label, y, EntryHeight, () => onSelect(item));
        if (item.Requests is { Badge: > 0 } requests) e.SetCount(requests);
        e.Open(open, null);
        entries.Add(e);
        parent.Add(e.Box);
        return e;
    }

    /// <summary>Entries between the avatar and Settings.</summary>
    int Count => Group.Children.Count - 2;

    /// <summary>Where <paramref name="item"/> is in the rail: an entry's index, -1 the avatar, <see cref="Count"/> Settings; null outside it.</summary>
    int? PlaceOf(FocusItem? item)
    {
        if (item == null || item.Parent != Group) return null;
        var children = Group.Children;
        for (var i = 0; i < children.Count; i++)
            if (children[i] == item) return i - 1;
        return null;
    }

    /// <summary>
    /// Focus moved to <paramref name="item"/>: the entries placed for its entry (<see cref="Rail.Scroll"/>), or, with
    /// focus outside the rail, for the page's, so the rail opens on it without moving; on the avatar or Settings, kept
    /// where they are.
    /// </summary>
    void Follow(FocusItem? item) => ScrollTo(Rail.Scroll(scroll, PlaceOf(item) ?? CurrentPlace(), Count));

    /// <summary>The page's entry's index; -1 when it has none among the entries (Settings, Who's watching?).</summary>
    int CurrentPlace()
    {
        for (var i = 0; i < items.Count; i++)
            if (items[i].Id == current) return i;
        return -1;
    }

    void ScrollTo(float target)
    {
        if (target == scroll) return;
        scroll = target;
        scrolling?.Stop();
        scrolling = null;
        var y = Ui.Dp(Rail.FirstEntry - ViewTop - target);
        if (reduced())
        {
            track.PositionY = y;
            return;
        }
        scrolling = new Animation(PleyMotion.FocusMs) { DefaultAlphaFunction = new AlphaFunction(AlphaFunction.BuiltinFunctions.EaseOut) };
        scrolling.AnimateTo(track, "PositionY", y);
        scrolling.Play();
    }

    void Open(bool on)
    {
        if (on == open) return;
        open = on;
        motion?.Stop();
        motion = null;
        if (on) Scrim.Show();
        else Scrim.Hide();
        if (reduced())
        {
            panel.SizeWidth = Ui.Dp(PleyTv.RailExpanded);
            panel.Opacity = 1;
            edge.PositionX = Ui.Dp(PleyTv.RailExpanded);
            edge.Opacity = 1;
            Panel(on);
            avatar.Open(on, null);
            foreach (var e in entries) e.Open(on, null);
            Mark();
            return;
        }
        var a = new Animation(PleyMotion.OverlayMs) { DefaultAlphaFunction = new AlphaFunction(AlphaFunction.BuiltinFunctions.EaseOut) };
        if (on && !panel.Visibility)
        {
            // From the closed rail's width: the panel grows out of it, its edge riding on its right.
            panel.SizeWidth = Ui.Dp(PleyTv.RailCollapsed);
            panel.Opacity = 0;
            edge.PositionX = Ui.Dp(PleyTv.RailCollapsed);
            edge.Opacity = 0;
            Panel(true);
        }
        var width = Ui.Dp(on ? PleyTv.RailExpanded : PleyTv.RailCollapsed);
        a.AnimateTo(panel, "SizeWidth", width);
        // Closing, from where the panel has the last of its way to go, on the same curve: its strength follows its width.
        if (on) a.AnimateTo(panel, "Opacity", 1f, 0, FadeInMs, new AlphaFunction(AlphaFunction.BuiltinFunctions.Linear));
        else a.AnimateTo(panel, "Opacity", 0f, FadeOutFromMs, PleyMotion.OverlayMs, new AlphaFunction(AlphaFunction.BuiltinFunctions.EaseOut));
        a.AnimateTo(edge, "PositionX", width);
        a.AnimateTo(edge, "Opacity", on ? 1f : 0f);
        avatar.Open(on, a);
        foreach (var e in entries) e.Open(on, a);
        // Closed, what only the open rail shows goes once it has narrowed: hidden, it costs nothing to draw.
        a.Finished += (_, _) =>
        {
            if (a != motion || open) return;
            Panel(false);
            avatar.Closed();
            foreach (var e in entries) e.Closed();
        };
        motion = a;
        Profile.Slowed(a);
        a.Play();
        Mark();
    }

    void Panel(bool shown)
    {
        if (shown)
        {
            panel.Show();
            edge.Show();
        }
        else
        {
            panel.Hide();
            edge.Hide();
        }
    }

    void Mark()
    {
        avatar.Look(open, current == Rail.ProfileItem);
        foreach (var e in entries) e.Look(open, e.Id == current);
    }

    /// <summary>One entry: its pill, icon and label, and the collapsed rail's current mark.</summary>
    sealed class Entry
    {
        readonly RailView rail;
        readonly ImageView? icon;
        readonly TextLabel label;
        TextLabel? second;
        readonly View mark;
        /// <summary>The number on the way into requests, ringed in the page's color, astride the icon's upper right.</summary>
        View? countRing;
        CountBadge? count;
        readonly float height;
        bool lastOpen, lastCurrent, lastFocused, labelsShown;
        Animation? focusAnimation;

        public Entry(RailView rail, string id, string? iconName, string text, float y, float height, Action select)
        {
            this.rail = rail;
            this.height = height;
            Id = id;
            Item = new FocusItem(id) { Selected = select };
            Box = new View
            {
                Size = new Size(Ui.Dp(56), Ui.Dp(height)),
                Position = new Position(Ui.Dp(8), Ui.Dp(y)),
                CornerRadius = Ui.Dp(PleyShape.ControlRadius),
                PivotPoint = global::Tizen.NUI.PivotPoint.CenterLeft,
            };
            mark = new View
            {
                Size = new Size(Ui.Dp(4), Ui.Dp(20)),
                Position = new Position(0, Ui.Dp((height - 20) / 2)),
                CornerRadius = Ui.Dp(2),
                BackgroundColor = PleyColors.Accent,
            };
            mark.Hide();
            Box.Add(mark);
            if (iconName != null)
            {
                icon = Icons.Icon(iconName, PleyTv.IconSize, PleyColors.Muted);
                icon.Position = new Position(Ui.Dp(18), Ui.Dp((height - PleyTv.IconSize) / 2));
                Box.Add(icon);
            }
            label = Text.Label(text, PleyType.Label, PleyColors.Muted, width: 256 - 56 - 12);
            label.Position = new Position(Ui.Dp(56), Ui.Dp((height - PleyType.Label.Line) / 2));
            label.Hide();
            Box.Add(label);
            Item.FocusChanged += _ => Look(lastOpen, lastCurrent);
        }

        public string Id { get; }
        public FocusItem Item { get; }
        public View Box { get; }

        public void SetLabel(string text) => Text.Show(label, text);

        /// <summary>
        /// The number waiting in requests (the Android app's RailCount): 18 dp, ringed 2 dp in the page's
        /// color, astride the icon's upper right; red while failed requests wait for a manager.
        /// </summary>
        public void SetCount(RequestsEntry entry)
        {
            count = new CountBadge(entry.Badge, entry.Alarm, height: 18);
            countRing = new View
            {
                Size = new Size(count.SizeWidth + Ui.Dp(4), count.SizeHeight + Ui.Dp(4)),
                Position = new Position(Ui.Dp(18 + 9), Ui.Dp((height - PleyTv.IconSize) / 2 - 10)),
                CornerRadius = (count.SizeHeight + Ui.Dp(4)) / 2,
                BackgroundColor = PleyColors.Bg,
            };
            count.Position = new Position(Ui.Dp(2), Ui.Dp(2));
            countRing.Add(count);
            Box.Add(countRing);
            count.Focused(Item.Focused);
        }

        /// <summary>The avatar's second line, under its name.</summary>
        public void SetSecondLine(string text)
        {
            label.Position = new Position(Ui.Dp(56), Ui.Dp(height / 2 - 17));
            second = Text.Label(text, PleyType.Caption, PleyColors.Muted, width: 256 - 56 - 12);
            second.Position = new Position(Ui.Dp(56), Ui.Dp(height / 2));
            second.Hide();
            Box.Add(second);
        }

        /// <summary>The pill's width and the labels, open or closed: over <paramref name="motion"/>, or at once without one.</summary>
        public void Open(bool open, Animation? motion)
        {
            var width = Ui.Dp(open ? 256 : 56);
            if (motion == null)
            {
                Box.SizeWidth = width;
                foreach (var text in Labels())
                {
                    text.Opacity = 1;
                    text.PositionX = Ui.Dp(56);
                }
                if (open) ShowLabels();
                else Closed();
                return;
            }
            motion.AnimateTo(Box, "SizeWidth", width);
            if (open && !labelsShown)
            {
                foreach (var text in Labels())
                {
                    text.Opacity = 0;
                    text.PositionX = Ui.Dp(56 - LabelSlide);
                }
                ShowLabels();
            }
            foreach (var text in Labels())
            {
                motion.AnimateTo(text, "Opacity", open ? 1f : 0f);
                if (open) motion.AnimateTo(text, "PositionX", Ui.Dp(56));
            }
        }

        /// <summary>The rail has closed: its labels go.</summary>
        public void Closed()
        {
            labelsShown = false;
            foreach (var text in Labels()) text.Hide();
        }

        void ShowLabels()
        {
            labelsShown = true;
            foreach (var text in Labels()) text.Show();
        }

        IEnumerable<TextLabel> Labels()
        {
            yield return label;
            if (second != null) yield return second;
        }

        public void Look(bool open, bool current)
        {
            lastOpen = open;
            lastCurrent = current;
            var focused = Item.Focused;
            Box.BackgroundColor = focused ? PleyColors.Accent : open && current ? PleyColors.Surface3 : Color.Transparent;
            var ink = focused ? PleyColors.OnAccent : current ? PleyColors.Fg : PleyColors.Muted;
            if (icon != null) icon.Color = ink;
            label.TextColor = ink;
            count?.Focused(focused);
            if (second != null) second.TextColor = focused ? PleyColors.OnAccent : PleyColors.Muted;
            if (current && !open) mark.Show();
            else mark.Hide();
            if (focused == lastFocused) return;
            lastFocused = focused;
            var size = focused ? PleyShape.PillScale : 1f;
            var scale = new Vector3(size, size, 1);
            focusAnimation?.Stop();
            focusAnimation = null;
            if (rail.reduced() || rail.remaking)
            {
                Box.Scale = scale;
                return;
            }
            focusAnimation = new Animation(focused ? PleyMotion.FocusMs : PleyMotion.UnfocusMs)
            {
                DefaultAlphaFunction = new AlphaFunction(focused ? AlphaFunction.BuiltinFunctions.EaseOut : AlphaFunction.BuiltinFunctions.EaseIn),
            };
            focusAnimation.AnimateTo(Box, "Scale", scale);
            focusAnimation.Play();
        }
    }
}

/// <summary>Gradients as NUI draws them: a visual on the view's background.</summary>
static class Gradients
{
    /// <summary>A 135° gradient, from the top left corner to the bottom right, as CSS draws it.</summary>
    public static PropertyMap Diagonal(Color from, Color to)
    {
        var offsets = new PropertyArray();
        offsets.Add(new PropertyValue(0f));
        offsets.Add(new PropertyValue(1f));
        var colors = new PropertyArray();
        colors.Add(new PropertyValue(from));
        colors.Add(new PropertyValue(to));
        var map = new PropertyMap();
        map.Add(Visual.Property.Type, new PropertyValue((int)Visual.Type.Gradient));
        map.Add(GradientVisualProperty.StartPosition, new PropertyValue(new Vector2(-0.5f, -0.5f)));
        map.Add(GradientVisualProperty.EndPosition, new PropertyValue(new Vector2(0.5f, 0.5f)));
        map.Add(GradientVisualProperty.StopOffset, new PropertyValue(offsets));
        map.Add(GradientVisualProperty.StopColor, new PropertyValue(colors));
        return map;
    }

    public static PropertyMap Horizontal(Color from, Color to, float stop = 0) => Linear(from, to, stop, new Vector2(-0.5f, 0), new Vector2(0.5f, 0));

    /// <summary>From the top down: <paramref name="from"/> until <paramref name="stop"/> (0 to 1), then to <paramref name="to"/> at the foot.</summary>
    public static PropertyMap Vertical(Color from, Color to, float stop = 0) => Linear(from, to, stop, new Vector2(0, -0.5f), new Vector2(0, 0.5f));

    /// <summary>From the top down through <paramref name="stops"/>: each a place (0 to 1) and its color.</summary>
    public static PropertyMap Vertical(params (float At, Color Color)[] stops) => Linear(stops, new Vector2(0, -0.5f), new Vector2(0, 0.5f));

    static PropertyMap Linear(Color from, Color to, float stop, Vector2 start, Vector2 end) =>
        Linear(stop > 0 ? new[] { (0f, from), (stop, from), (1f, to) } : new[] { (0f, from), (1f, to) }, start, end);

    static PropertyMap Linear((float At, Color Color)[] stops, Vector2 start, Vector2 end)
    {
        var offsets = new PropertyArray();
        var colors = new PropertyArray();
        foreach (var (at, color) in stops)
        {
            offsets.Add(new PropertyValue(at));
            colors.Add(new PropertyValue(color));
        }
        var map = new PropertyMap();
        map.Add(Visual.Property.Type, new PropertyValue((int)Visual.Type.Gradient));
        map.Add(GradientVisualProperty.StartPosition, new PropertyValue(start));
        map.Add(GradientVisualProperty.EndPosition, new PropertyValue(end));
        map.Add(GradientVisualProperty.StopOffset, new PropertyValue(offsets));
        map.Add(GradientVisualProperty.StopColor, new PropertyValue(colors));
        return map;
    }
}
