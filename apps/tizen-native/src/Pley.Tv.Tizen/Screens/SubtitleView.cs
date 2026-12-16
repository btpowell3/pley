using System;
using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core;
using Pley.Tv.Core.Player;
using Pley.Tv.Tizen.Kit;
using Tizen.NUI;
using Tizen.NUI.BaseComponents;

namespace Pley.Tv.Tizen.Screens;

/// <summary>
/// Text subtitles over the video (the Android app's ScreenCaptions, for the server's cues): white
/// (dimmed by Settings' brightness) and bold with a dark outline, or on a box of 66 % black as wide
/// as each line's words, in the size, face and position Settings → Subtitles gives them. The size
/// is a share of the screen's height; the text stays in the TV's safe area, a cue without a line
/// at the bottom, its last line 40 dp above the edge (raised as Settings says), the next one above
/// it; a cue's line, position, alignment and size place it as WebVTT says. While the controls
/// show, the text glides up above them, with them. The Style panel's preview is one of these too,
/// a box of its own size with the text at the size it has over the video.
/// </summary>
sealed class SubtitleView : View
{
    /// <summary>The last line's distance from the bottom edge: the safe area and a little more, so outlines clear an overscanned edge.</summary>
    const float Bottom = PleyTv.SafeVertical + 13;
    /// <summary>While the controls show, above them: their times start at 399 on the 540 dp canvas.</summary>
    const float Lifted = PleyTv.CanvasHeight - 399 + 12;
    /// <summary>66 % black.</summary>
    static readonly Color BoxColor = new Color(0, 0, 0, 0xA8 / 255f);

    /// <summary>A line of text on its own, never on screen: how wide and tall it draws.</summary>
    static TextLabel? measurer;

    readonly View layer = new View();
    /// <summary>The box the text is kept in, and the last line's distance from the bottom, in dp.</summary>
    readonly float width, height, insetX, insetY, bottom;
    IReadOnlyList<Cue> cues = new Cue[0];
    Settings look;
    Animation? glide;

    /// <summary>Over the whole screen, kept in the TV's safe area.</summary>
    public SubtitleView(Settings look) : this(look, PleyTv.CanvasWidth, PleyTv.CanvasHeight, PleyTv.SafeHorizontal, PleyTv.SafeVertical, Bottom)
    {
    }

    /// <summary>
    /// A preview <paramref name="widthDp"/> × <paramref name="heightDp"/>, the bottom of the screen
    /// within the TV's safe area: the last line stands as far above its edge as it does there, and
    /// is raised as far. At the sides and the top the text keeps clear of the corners.
    /// </summary>
    public SubtitleView(Settings look, float widthDp, float heightDp) : this(look, widthDp, heightDp, 12, 8, Bottom - PleyTv.SafeVertical)
    {
    }

    SubtitleView(Settings look, float width, float height, float insetX, float insetY, float bottom)
    {
        this.look = look;
        this.width = width;
        this.height = height;
        this.insetX = insetX;
        this.insetY = insetY;
        this.bottom = bottom;
        Size = new Size(Ui.Dp(width), Ui.Dp(height));
        layer.Size = Size;
        Add(layer);
    }

    /// <summary>The cues showing now, earliest first.</summary>
    public void Show(IReadOnlyList<Cue> showing)
    {
        if (Disposed) return;
        cues = showing;
        Draw();
    }

    /// <summary>Settings changed: drawn again when their look did.</summary>
    public void Restyle(Settings settings)
    {
        if (Disposed) return;
        var same = settings.SubtitleSize == look.SubtitleSize && settings.SubtitleBackground == look.SubtitleBackground
            && settings.SubtitleFont == look.SubtitleFont && settings.SubtitleRaise == look.SubtitleRaise
            && settings.SubtitleBrightness == look.SubtitleBrightness;
        look = settings;
        if (!same) Draw();
    }

    /// <summary>Above the controls while they show, back down when they go, over the controls' fade.</summary>
    public void Lift(bool up)
    {
        if (Disposed) return;
        glide?.Stop();
        glide = new Animation(PleyMotion.OverlayMs) { DefaultAlphaFunction = new AlphaFunction(up ? AlphaFunction.BuiltinFunctions.EaseOut : AlphaFunction.BuiltinFunctions.EaseIn) };
        glide.AnimateTo(layer, "PositionY", up ? -Ui.Dp(Lifted - Bottom) : 0f);
        glide.Play();
    }

    void Draw()
    {
        foreach (var child in layer.Children.ToArray())
        {
            layer.Remove(child);
            child.Dispose();
        }
        if (cues.Count == 0) return;
        // The size and the raise are shares of the screen's height, a preview's too.
        var screen = Ui.Dp(PleyTv.CanvasHeight);
        var height = Ui.Dp(this.height);
        var px = look.SubtitleSize * screen;
        var line = px * 1.25f;
        var safeLeft = Ui.Dp(insetX);
        var safeWidth = Ui.Dp(width - 2 * insetX);
        var safeTop = Ui.Dp(insetY);
        var floor = height - Ui.Dp(bottom) - look.SubtitleRaise * screen;
        var stack = floor;
        foreach (var cue in cues)
        {
            var room = cue.Size is double share ? safeWidth * (float)Math.Max(10, Math.Min(100, share)) / 100 : safeWidth;
            var box = Box(cue, px, room);
            var w = box.SizeWidth;
            var h = box.SizeHeight;
            // Across: at the cue's position (or where its alignment puts it), kept in the safe area.
            var anchor = safeLeft + safeWidth * (float)(cue.Position ?? cue.Align switch
            {
                "start" or "left" => 0,
                "end" or "right" => 100,
                _ => 50,
            }) / 100;
            var x = cue.Align switch
            {
                "start" or "left" => anchor,
                "end" or "right" => anchor - w,
                _ => anchor - w / 2,
            };
            x = Math.Max(safeLeft, Math.Min(safeLeft + safeWidth - w, x));
            // Down: the bottom ones stacked upwards; a line number from the top or the bottom; a percentage from the top.
            float y;
            if (cue.Line is not double at)
            {
                y = stack - h;
                stack = y - line * 0.15f;
            }
            else if (!cue.SnapToLines) y = height * (float)Math.Max(0, Math.Min(100, at)) / 100;
            else if (at >= 0) y = safeTop + (float)at * line;
            else y = floor - h + (float)(at + 1) * line;
            y = Math.Max(safeTop, Math.Min(height - safeTop - h, y));
            box.Position = new Position((float)Math.Round(x), (float)Math.Round(y));
            layer.Add(box);
        }
    }

    /// <summary>The text's white at <paramref name="brightness"/> (<see cref="SubtitleStyle.Fill"/>): the outline and the box stay as they are.</summary>
    static Color Fill(float brightness)
    {
        var c = SubtitleStyle.Fill(brightness) / 255f;
        return new Color(c, c, c, 1);
    }

    /// <summary>
    /// One cue's text, as wide as its longest line (<paramref name="room"/> at most), on its box
    /// when Settings has one: a box a line, as wide as its words, each under the one before.
    /// </summary>
    View Box(Cue cue, float px, float room)
    {
        var dark = look.SubtitleBackground == SubtitleBackground.DarkBox;
        var padX = dark ? px * 0.25f : px * 0.1f;
        var padY = dark ? px * 0.08f : 0;
        var family = SubtitleFaces.Family(look.SubtitleFont);
        var lines = dark ? CueLines.Wrap(cue.Lines, room - 2 * padX - 2, spans => Measure(spans, px, family)) : new CueLine[0];
        if (dark) cue = cue with { Lines = lines.Select(l => l.Spans).ToList() };
        var label = new TextLabel
        {
            EnableMarkup = true,
            Text = cue.Markup(),
            PixelSize = px,
            TextColor = Fill(look.SubtitleBrightness),
            FontFamily = family,
            FontStyle = Text.Weight(PleyType.Bold),
            MultiLine = true,
            HorizontalAlignment = cue.Align switch
            {
                "start" or "left" => HorizontalAlignment.Begin,
                "end" or "right" => HorizontalAlignment.End,
                _ => HorizontalAlignment.Center,
            },
            VerticalAlignment = VerticalAlignment.Top,
        };
        if (!dark)
        {
            var outline = new PropertyMap();
            outline.Add("color", new PropertyValue(Color.Black));
            outline.Add("width", new PropertyValue((int)Math.Max(2, Math.Round(px * 0.06f))));
            label.Outline = outline;
        }
        var w = Math.Min((float)Math.Ceiling(label.NaturalSize.Width) + 2, room - 2 * padX);
        var h = label.GetHeightForWidth(w);
        label.Size = new Size(w, h);
        label.Position = new Position(padX, padY);
        var box = new View { Size = new Size(w + 2 * padX, h + 2 * padY) };
        // The lines' boxes meet on whole pixels: a gap or an overlap between them would show.
        float top = 0, tall = 0, all = lines.Sum(l => l.Height);
        for (var i = 0; i < lines.Count; i++)
        {
            var line = lines[i];
            tall += line.Height;
            var foot = i == lines.Count - 1 ? box.SizeHeight : (float)Math.Round(padY + h * tall / all);
            var wide = (float)Math.Ceiling(line.Width + 2 * padX);
            if (line.Width > 0)
                box.Add(new View
                {
                    Size = new Size(wide, foot - top),
                    Position = new Position(label.HorizontalAlignment switch
                    {
                        HorizontalAlignment.Begin => 0,
                        HorizontalAlignment.End => box.SizeWidth - wide,
                        _ => (float)Math.Round((box.SizeWidth - wide) / 2),
                    }, top),
                    BackgroundColor = BoxColor,
                });
            top = foot;
        }
        box.Add(label);
        return box;
    }

    /// <summary>How wide and tall <paramref name="spans"/> draw on one line; an empty line is as tall as any.</summary>
    static (float Width, float Height) Measure(IReadOnlyList<CueSpan> spans, float px, string family)
    {
        measurer ??= new TextLabel { EnableMarkup = true, FontStyle = Text.Weight(PleyType.Bold) };
        measurer.PixelSize = px;
        measurer.FontFamily = family;
        measurer.Text = spans.Count == 0 ? "x" : new Cue(0, 0, new[] { spans }).Markup();
        var size = measurer.NaturalSize;
        return (spans.Count == 0 ? 0 : size.Width, size.Height);
    }
}
