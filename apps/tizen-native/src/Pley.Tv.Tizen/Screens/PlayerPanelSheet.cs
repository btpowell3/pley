using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using Pley.Tv.Core;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Ui;
using Pley.Tv.Tizen.Kit;
using Tizen.NUI;
using Tizen.NUI.BaseComponents;
using Timer = Tizen.NUI.Timer;

namespace Pley.Tv.Tizen.Screens;

/// <summary>
/// The player's side panels (design spec §2.7; the Android app's TvPlayerPanels): Subtitles (with
/// Sync while the subtitles can move, Style while they are text, and Find subtitles… where the
/// server can search), Audio, Quality, Chapters, Speed and Info, as <see cref="PlayerModel.Panel"/>
/// lists them.
/// 360 dp (Info and Style 440 dp) from the right edge, full height, Surface2 with rounded
/// left corners, over the scrim; it slides in. Focus starts on the current choice and stays
/// inside; choosing closes the panel, but for Sync, which changes what shows behind it, and Back
/// closes it too. Sync's Left and Right move the subtitles, OK puts them back. Style opens the
/// subtitles' look in the panel's place, the panel widening to it: a preview of the subtitles at
/// their size over the item's backdrop, then a row per setting that Left and Right (and OK) step,
/// saved at once and shown in the preview and behind the panel; Back comes back to Style. Find
/// subtitles… opens what there is online for the file, focus on the first as they come, and its
/// Language row the languages to search in; the row chosen says "Adding…" until its subtitles show
/// and the panel closes, or why they couldn't be added. Info reads its numbers once a second while
/// it shows; Up and Down scroll it. The rows are the title's: the panel closes as another one
/// starts. The live player's Playback details are the same panel, read from its own model.
/// </summary>
sealed class PlayerPanelSheet : Sheet
{
    const float Inset = 24, InfoStep = 96;
    /// <summary>
    /// The Style panel's preview, as wide as its rows: tall enough for two lines at the largest size
    /// and the highest place, and no taller for the five rows to fit under it.
    /// </summary>
    const float PreviewHeight = 208;
    /// <summary>
    /// The preview's ground until the backdrop is in, or where there is none (the Android app's): a
    /// dusk over a lit street, where the outline tells above, and the box and the brightness below.
    /// </summary>
    static readonly (float, Color)[] Dusk =
    {
        (0f, new Color(0x1D / 255f, 0x27 / 255f, 0x33 / 255f, 1)),
        (0.55f, new Color(0x52 / 255f, 0x60 / 255f, 0x6B / 255f, 1)),
        (1f, new Color(0xB9 / 255f, 0xAE / 255f, 0x9C / 255f, 1)),
    };

    readonly Shell shell;
    /// <summary>A panel as it stands now.</summary>
    readonly Func<PlayerPanelKind, PlayerPanel> read;
    /// <summary>OK on a row: true when the panel stays open.</summary>
    readonly Func<PlayerRow, bool> choose;
    readonly Action<PlayerRow, int> step;
    readonly StyleKit? style;
    readonly View card;
    readonly View hairline;
    readonly View viewport;
    readonly View list = new View();
    readonly Timer? reader;
    /// <summary>What plays, for the panels that follow it; null for the live player's details.</summary>
    readonly PlayerModel? model;
    /// <summary>The title whose rows these are.</summary>
    readonly long item;
    /// <summary>The search for subtitles as it was last drawn.</summary>
    SubtitleSearch? search;
    /// <summary>How many subtitle tracks the title had then.</summary>
    int tracks;
    PlayerPanelKind kind;
    float width;
    float inner;
    float scroll;
    float bottom;
    bool gone;
    /// <summary>The Style panel's preview, made the first time it opens and kept while the panel shows.</summary>
    View? preview;
    SubtitleView? previewText;
    CancellationTokenSource? backdrop;
    Animation? resize;

    /// <summary>What the Style panel's preview draws with: the subtitles' look now, the pictures and the item's backdrop.</summary>
    public sealed record StyleKit(Func<Settings> Look, Images Images, IReadOnlyList<string> Backdrop);

    public PlayerPanelSheet(Shell shell, PlayerModel model, PlayerPanelKind kind, StyleKit? style = null)
        : this(shell, model.Panel, model.Choose, model.Step, kind == PlayerPanelKind.Info ? model.SetDetailsOpen : null, kind, style, model)
    {
    }

    /// <summary>
    /// Playback details read from <paramref name="read"/> (the live player's): nothing to choose.
    /// <paramref name="details"/> is told as they open and as they close.
    /// </summary>
    public PlayerPanelSheet(Shell shell, Func<PlayerPanel> read, Action<bool> details)
        : this(shell, _ => read(), _ => true, (_, _) => { }, details, PlayerPanelKind.Info, null, null)
    {
    }

    /// <param name="details">For Info: told as the details open and close, and the panel reads its numbers again each second.</param>
    PlayerPanelSheet(Shell shell, Func<PlayerPanelKind, PlayerPanel> read, Func<PlayerRow, bool> choose, Action<PlayerRow, int> step, Action<bool>? details,
        PlayerPanelKind kind, StyleKit? style, PlayerModel? model) : base("player-panel")
    {
        this.shell = shell;
        this.model = model;
        item = model?.State.Value.ItemId ?? 0;
        tracks = model?.State.Value.Subtitles.Count ?? 0;
        this.read = read;
        this.choose = choose;
        this.step = step;
        this.kind = kind;
        this.style = style;
        // The details first, then the panel: a file played as it is has them at once, and the panel
        // showed "Asking the server…" for a second when made before them.
        details?.Invoke(true);
        var panel = read(kind);
        width = panel.PanelWidth;
        inner = width - Inset - PleyTv.SafeHorizontal;
        View.BackgroundColor = PleyColors.Scrim;
        card = new View
        {
            Size = new Size(Ui.Dp(width), Ui.Dp(PleyTv.CanvasHeight)),
            Position = new Position(Ui.Dp(PleyTv.CanvasWidth - width), 0),
            BackgroundColor = PleyColors.Surface2,
            CornerRadius = new Vector4(Ui.Dp(PleyShape.DialogRadius), 0, 0, Ui.Dp(PleyShape.DialogRadius)),
            ClippingMode = ClippingModeType.ClipChildren,
        };
        // Level 2's hairline along the top, from where the corner's curve meets it; as wide as the
        // widest panel, as the card clips it.
        hairline = new View
        {
            Size = new Size(Ui.Dp(PlayerPanel.StyleWidth), Ui.Dp(1)),
            PositionX = Ui.Dp(PleyShape.DialogRadius),
            BackgroundColor = PleyColors.Surface4,
        };
        card.Add(hairline);
        viewport = new View
        {
            Position = new Position(Ui.Dp(Inset), Ui.Dp(PleyTv.SafeVertical)),
            Size = new Size(Ui.Dp(inner), Ui.Dp(Room)),
            ClippingMode = ClippingModeType.ClipChildren,
        };
        viewport.Add(list);
        card.Add(viewport);
        View.Add(card);
        Fill(panel, panel.Focus);
        // Back from a panel opened by a row of another is back there, on that row.
        Back = () =>
        {
            if (gone) return false;
            var from = this.kind;
            PlayerPanelKind? to = from switch
            {
                PlayerPanelKind.SubtitleStyle or PlayerPanelKind.FindSubtitles => PlayerPanelKind.Subtitles,
                PlayerPanelKind.SubtitleLanguage => PlayerPanelKind.FindSubtitles,
                _ => null,
            };
            if (to == null) return false;
            Open(to.Value, p => Index(p, r => r.Action is PlayerRowAction.Open open && open.Kind == from));
            if (from == PlayerPanelKind.FindSubtitles) model?.CloseSubtitleSearch();
            return true;
        };
        if (model != null) model.State.Changed += Follow;
        if (details != null)
        {
            // Its numbers read again each second while it shows.
            reader = new Timer((uint)Readout.ReadMs);
            reader.Tick += (_, _) =>
            {
                if (!gone) Fill(read(this.kind), -1);
                return !gone;
            };
            reader.Start();
        }
        Gone += () =>
        {
            gone = true;
            if (model != null)
            {
                model.State.Changed -= Follow;
                model.CloseSubtitleSearch();
            }
            reader?.Stop();
            resize?.Stop();
            backdrop?.Cancel();
            preview?.Dispose();
            details?.Invoke(false);
        };
    }

    /// <summary>The content's height in dp, between the safe area's top and bottom.</summary>
    static float Room => PleyTv.CanvasHeight - 2 * PleyTv.SafeVertical;

    /// <summary>Puts the panel over the player, sliding in from the right edge.</summary>
    public void Show()
    {
        shell.Push(this);
        card.PositionX = Ui.Dp(PleyTv.CanvasWidth);
        var slide = new Animation(PleyMotion.OverlayMs) { DefaultAlphaFunction = new AlphaFunction(AlphaFunction.BuiltinFunctions.EaseOut) };
        slide.AnimateTo(card, "PositionX", Ui.Dp(PleyTv.CanvasWidth - width));
        slide.PlayHeld();
    }

    public void Close()
    {
        if (!gone) shell.Pop(this);
    }

    /// <summary>
    /// The panel <paramref name="to"/> in this one's place, focus on the row <paramref name="focus"/>
    /// picks: the card widens or narrows to it from its right edge as its rows fade in.
    /// </summary>
    void Open(PlayerPanelKind to, Func<PlayerPanel, int> focus)
    {
        kind = to;
        var panel = read(to);
        width = panel.PanelWidth;
        inner = width - Inset - PleyTv.SafeHorizontal;
        scroll = 0;
        viewport.Size = new Size(Ui.Dp(inner), Ui.Dp(Room));
        Fill(panel, focus(panel));
        resize?.Stop();
        resize = new Animation(PleyMotion.OverlayMs) { DefaultAlphaFunction = new AlphaFunction(AlphaFunction.BuiltinFunctions.EaseOut) };
        resize.AnimateTo(card, "PositionX", Ui.Dp(PleyTv.CanvasWidth - width));
        resize.AnimateTo(card, "SizeWidth", Ui.Dp(width));
        list.Opacity = 0;
        resize.AnimateTo(list, "Opacity", 1f);
        resize.PlayHeld();
    }

    /// <summary>
    /// What plays moved on: another title's rows are others, so the panel closes (Info reads its own
    /// anew); the search for subtitles answered, or is adding one, or added it, which ends it.
    /// </summary>
    void Follow(PlayerState s)
    {
        if (gone) return;
        if (kind != PlayerPanelKind.Info && s.ItemId != item)
        {
            Close();
            return;
        }
        // Added after Back from the search: the list has it now, ticked.
        var added = s.Subtitles.Count != tracks;
        tracks = s.Subtitles.Count;
        if (added && kind == PlayerPanelKind.Subtitles) Fill();
        var moved = !ReferenceEquals(s.SubtitleSearch, search);
        search = s.SubtitleSearch;
        if (!moved || kind is not (PlayerPanelKind.FindSubtitles or PlayerPanelKind.SubtitleLanguage)) return;
        if (search == null)
        {
            Close();
            return;
        }
        // Behind the languages, it shows when they close.
        if (kind == PlayerPanelKind.FindSubtitles) Fill();
    }

    /// <summary>Draws the panel as it stands now, focus where it starts.</summary>
    void Fill()
    {
        var panel = read(kind);
        Fill(panel, panel.Focus);
    }

    static int Index(PlayerPanel panel, Func<PlayerRow, bool> which)
    {
        for (var i = 0; i < panel.Rows.Count; i++)
            if (which(panel.Rows[i])) return i;
        return panel.Focus;
    }

    /// <summary>Draws <paramref name="panel"/>, focus on the row at <paramref name="focus"/> (none: where the panel scrolls).</summary>
    void Fill(PlayerPanel panel, int focus)
    {
        foreach (var child in list.Children.ToList())
        {
            list.Remove(child);
            // The preview stays made: its backdrop is in, and it changes in place.
            if (child != preview) child.Dispose();
        }
        Root.Clear();
        bottom = 0;
        var heading = PanelColumn.Lines(panel.Title, PleyType.Title, PleyColors.Fg, inner - 16, 2);
        heading.VerticalAlignment = VerticalAlignment.Center;
        Place(heading, heading.SizeHeight / Ui.Scale, 16, 8);
        bottom += 12;
        FocusItem? first = null;
        for (var i = 0; i < panel.Rows.Count; i++)
        {
            var row = panel.Rows[i];
            var at = i;
            switch (row.Kind)
            {
                case PlayerRowKind.Heading:
                    Place(Text.Label(row.Label, PleyType.Label, PleyColors.Muted, width: inner - 16), PleyType.Label.Line, 16, 16);
                    bottom += 6;
                    break;
                case PlayerRowKind.Note:
                    var note = PanelColumn.Lines(row.Label, PleyType.Body, PleyColors.Muted, inner - 32, 4);
                    Place(note, note.SizeHeight / Ui.Scale, 16, 8);
                    bottom += 8;
                    break;
                case PlayerRowKind.Fact:
                    Fact(row);
                    break;
                case PlayerRowKind.Preview:
                    if (style == null) break;
                    Place(Preview(row.Label), PreviewHeight, 0, 0);
                    bottom += 12;
                    break;
                case PlayerRowKind.Step:
                case PlayerRowKind.Open:
                    var value = new ValueRow(row, inner, d => Step(row, d, at), () => Choose(row, at));
                    var valueItem = Item(value, value.SizeHeight / Ui.Scale, value.Item);
                    if (at == focus) first = valueItem;
                    break;
                default:
                    // A subtitle that couldn't be added says why in its row, in OpenSubtitles' own words when it has some.
                    var choice = new PanelChoice(row.Label, () => Choose(row, at), row.Icon, row.Supporting, row.Checked, width: inner,
                        lines: row.Action is PlayerRowAction.FoundSubtitle ? 6 : 2);
                    var choiceItem = Item(choice, choice.SizeHeight / Ui.Scale, choice.Item);
                    if (at == focus || (first == null && at > focus && focus >= 0)) first = choiceItem;
                    break;
            }
        }
        bottom += 24;
        if (Root.Children.Count == 0)
        {
            // Nothing to choose (Info): focus holds the panel, and Up and Down scroll it.
            var reading = new FocusItem("readout")
            {
                OwnKey = (key, down) =>
                {
                    if (key != "Up" && key != "Down") return false;
                    if (down) ScrollTo(scroll + (key == "Down" ? InfoStep : -InfoStep));
                    return true;
                },
            };
            Root.Add(reading);
            first = reading;
        }
        ScrollTo(scroll);
        Tree.Focus(first ?? (FocusItem)Root.Children[0]);
    }

    /// <summary>
    /// The Style panel's preview: <paramref name="sample"/> drawn by the player's own subtitle view
    /// at the size it has over the video, over the item's backdrop (a gradient while it comes, or
    /// where there is none), in a frame as rounded as the rows. Made once; later only its look
    /// changes.
    /// </summary>
    View Preview(string sample)
    {
        var look = style!.Look();
        if (preview != null)
        {
            previewText!.Restyle(look);
            return preview;
        }
        // NUI clips children to a square, so the ground, the picture and the frame each round their own corners.
        preview = new View
        {
            Size = new Size(Ui.Dp(inner), Ui.Dp(PreviewHeight)),
            Background = Gradients.Vertical(Dusk),
            CornerRadius = Ui.Dp(PleyShape.ControlRadius),
        };
        var art = new ImageView
        {
            Size = preview.Size,
            CornerRadius = Ui.Dp(PleyShape.ControlRadius),
            DesiredWidth = (int)Math.Round(Ui.Dp(inner)),
            DesiredHeight = (int)Math.Round(Ui.Dp(PreviewHeight)),
            FittingMode = FittingModeType.ScaleToFill,
            Opacity = 0,
        };
        preview.Add(art);
        preview.Add(new View
        {
            Size = preview.Size,
            CornerRadius = Ui.Dp(PleyShape.ControlRadius),
            BackgroundColor = Color.Transparent,
            BorderlineWidth = Ui.Dp(1),
            BorderlineColor = PleyColors.Surface4,
            BorderlineOffset = -1f,
        });
        if (style.Backdrop.Count > 0)
        {
            backdrop = new CancellationTokenSource();
            style.Images.Load(style.Backdrop, inner, file =>
            {
                // The preview goes only with the panel.
                if (gone || file == null) return;
                art.ResourceUrl = file;
                var fade = new Animation(PleyMotion.ImageFadeMs);
                fade.AnimateTo(art, "Opacity", 1f);
                fade.PlayHeld();
            }, backdrop.Token);
        }
        previewText = new SubtitleView(look, inner, PreviewHeight);
        previewText.Show(new[] { new Cue(0, 0, new[] { new[] { new CueSpan(sample) } }) });
        preview.Add(previewText);
        return preview;
    }

    /// <summary>Places <paramref name="view"/> under what is there, <paramref name="height"/> dp tall.</summary>
    float Place(View view, float height, float x, float gap)
    {
        var top = bottom + gap;
        view.Position = new Position(Ui.Dp(x), Ui.Dp(top));
        list.Add(view);
        bottom = top + height;
        return top;
    }

    /// <summary>A row focus can land on, which scrolls into view when it does.</summary>
    FocusItem Item(View view, float height, FocusItem item)
    {
        var top = Place(view, height, 0, 0);
        // Style's rows touch, as Android TV's do: what they leave is the preview's.
        if (kind != PlayerPanelKind.SubtitleStyle) bottom += 4;
        Root.Add(item);
        item.FocusChanged += on =>
        {
            if (!on || gone) return;
            if (top < scroll) ScrollTo(top);
            else if (top + height > scroll + Room) ScrollTo(top + height - Room);
            // The first rows sit under the title: back near the top, the title shows again.
            if (top <= Room - height && scroll <= top) ScrollTo(0);
        };
        return item;
    }

    /// <summary>A line of the readout: its label, muted in a 112 dp column, and its value beside it.</summary>
    void Fact(PlayerRow row)
    {
        const float x = 16, gap = 12;
        var valueWidth = inner - 2 * x - PlayerPanel.InfoLabelWidth - gap;
        var label = PanelColumn.Lines(row.Label, PleyType.Caption, PleyColors.Muted, PlayerPanel.InfoLabelWidth, 2);
        var value = PanelColumn.Lines(row.Value ?? "", PleyType.Caption, PleyColors.Fg, valueWidth, 3);
        var height = Math.Max(label.SizeHeight, value.SizeHeight) / Ui.Scale;
        var line = new View { Size = new Size(Ui.Dp(inner - 2 * x), Ui.Dp(height)) };
        line.Add(label);
        value.PositionX = Ui.Dp(PlayerPanel.InfoLabelWidth + gap);
        line.Add(value);
        Place(line, height, x, 4);
    }

    void ScrollTo(float to)
    {
        scroll = Math.Max(0, Math.Min(Math.Max(0, bottom - Room), to));
        list.PositionY = -Ui.Dp(scroll);
    }

    /// <summary>OK on a row: the model does what it says, and the panel closes, shows the change, or opens the panel the row names.</summary>
    void Choose(PlayerRow row, int index)
    {
        if (gone) return;
        // A language picked is searched in, back in Find subtitles.
        PlayerPanelKind? to = row.Action is PlayerRowAction.Open open ? open.Kind : row.Action is PlayerRowAction.SubtitleLanguage ? PlayerPanelKind.FindSubtitles : null;
        if (!choose(row)) Close();
        else if (to != null) Open(to.Value, p => p.Focus);
        // A subtitle found draws its own change, as the search moves on (Follow).
        else if (row.Action is not PlayerRowAction.FoundSubtitle) Fill(read(kind), index);
    }

    void Step(PlayerRow row, int direction, int index)
    {
        if (gone) return;
        step(row, direction);
        Fill(read(kind), index);
    }

    /// <summary>
    /// A row with its value on the right: a step row (Sync, the Style panel's) with Left and Right
    /// stepping it and the value between chevrons, the chevron faded at an end it can't pass; or a
    /// row that opens a panel (Style), its value muted before a chevron. The label, and Sync's hint
    /// under it, are on the left; focused, on the accent. A font's name is drawn in that font.
    /// </summary>
    sealed class ValueRow : View
    {
        const float Pad = 16, Glyph = 20, EndAlpha = 0.3f;

        readonly bool opens;
        readonly TextLabel label;
        readonly TextLabel? hint;
        readonly TextLabel value;
        readonly ImageView? left;
        readonly ImageView right;
        /// <summary>Left or Right does nothing at this end: its chevron is faded.</summary>
        readonly bool first, last;

        public ValueRow(PlayerRow row, float width, Action<int> step, Action select)
        {
            opens = row.Kind == PlayerRowKind.Open;
            Item = new FocusItem(row.Label)
            {
                Selected = select,
                OwnKey = opens ? null : (key, down) =>
                {
                    if (key != "Left" && key != "Right") return false;
                    if (down) step(key == "Left" ? -1 : 1);
                    return true;
                },
            };
            value = Text.Label(row.Value ?? "", PleyType.Label, opens ? PleyColors.Muted : PleyColors.Fg);
            if (row.Action is PlayerRowAction.SubtitleLook { Setting: SubtitleStyleSetting.Font } && row.Range is { } font && font.At < SubtitleStyle.Fonts.Count)
                value.FontFamily = SubtitleFaces.Family(SubtitleStyle.Fonts[font.At]);
            var valueWidth = Text.Width(value);
            var textWidth = width - 2 * Pad - Glyph - 6 - valueWidth - 12 - (opens ? 0 : Glyph + 6);
            label = Text.Label(row.Label, PleyType.Label, PleyColors.Fg, width: textWidth);
            var textHeight = PleyType.Label.Line;
            if (!string.IsNullOrEmpty(row.Supporting))
            {
                hint = PanelColumn.Lines(row.Supporting!, PleyType.Caption, PleyColors.Muted, textWidth, 2);
                textHeight += hint.SizeHeight / Ui.Scale;
            }
            var height = Math.Max(PleyTv.ListRowHeight, 8 + textHeight + 8);
            Size = new Size(Ui.Dp(width), Ui.Dp(height));
            CornerRadius = Ui.Dp(PleyShape.ControlRadius);
            var textTop = (height - textHeight) / 2;
            label.Position = new Position(Ui.Dp(Pad), Ui.Dp(textTop));
            Add(label);
            if (hint != null)
            {
                hint.Position = new Position(Ui.Dp(Pad), Ui.Dp(textTop + PleyType.Label.Line));
                Add(hint);
            }
            var x = width - Pad - Glyph;
            right = Icons.Icon("chevron-right", Glyph, PleyColors.Muted);
            right.Position = new Position(Ui.Dp(x), Ui.Dp((height - Glyph) / 2));
            Add(right);
            x -= 6 + valueWidth;
            value.Size = new Size(Ui.Dp(valueWidth), Ui.Dp(height));
            value.Position = new Position(Ui.Dp(x), 0);
            Add(value);
            if (!opens)
            {
                x -= 6 + Glyph;
                left = Icons.Icon("chevron-left", Glyph, PleyColors.Muted);
                left.Position = new Position(Ui.Dp(x), Ui.Dp((height - Glyph) / 2));
                Add(left);
                first = row.Range?.First == true;
                last = row.Range?.Last == true;
            }
            Item.FocusChanged += Look;
            Look(false);
        }

        public FocusItem Item { get; }

        void Look(bool focused)
        {
            if (Disposed) return;
            BackgroundColor = focused ? PleyColors.Accent : Color.Transparent;
            var ink = focused ? PleyColors.OnAccent : PleyColors.Fg;
            var muted = focused ? PleyColors.OnAccent : PleyColors.Muted;
            label.TextColor = ink;
            value.TextColor = opens ? muted : ink;
            if (hint != null) hint.TextColor = muted;
            // At an end, its chevron fades: Left or Right does nothing there. The alpha is the
            // color's, as a view's opacity is: set apart, the color would put it back.
            if (left != null) left.Color = Faded(muted, first);
            right.Color = Faded(muted, last);
        }

        static Color Faded(Color color, bool faded) => faded ? new Color(color.R, color.G, color.B, color.A * EndAlpha) : color;
    }
}
