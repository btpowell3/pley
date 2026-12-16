using System;
using System.Collections.Generic;
using System.Linq;

namespace Pley.Tv.Core.Player;

/// <summary>A setting of the subtitles' look: a row of the player's Style panel and of Settings.</summary>
public enum SubtitleStyleSetting
{
    Size,
    Background,
    Font,
    Position,
    Brightness,
}

/// <summary>
/// The subtitles' look as the player's Style panel steps through it: each setting's choices in
/// order, its name and its value's, and a step to the choice before or after. What it sets is
/// Settings' own, saved there, so Settings → Subtitles and display shows the same.
/// </summary>
public static class SubtitleStyle
{
    public static readonly IReadOnlyList<SubtitleBackground> Backgrounds = new[] { SubtitleBackground.None, SubtitleBackground.DarkBox };

    /// <summary>The fonts this TV has a face for (<see cref="SubtitleFaces"/>), sans serif first.</summary>
    public static IReadOnlyList<SubtitleFont> Fonts => SubtitleFaces.Fonts;

    static readonly IReadOnlyList<SubtitleStyleSetting> Every = new[]
    {
        SubtitleStyleSetting.Size, SubtitleStyleSetting.Background, SubtitleStyleSetting.Font, SubtitleStyleSetting.Position, SubtitleStyleSetting.Brightness,
    };

    /// <summary>The settings with something to choose, top to bottom: no font on a TV that has only one.</summary>
    public static IReadOnlyList<SubtitleStyleSetting> All => Every.Where(s => Count(s) > 1).ToList();

    /// <summary>"Style": the Subtitles panel's row and the panel it opens.</summary>
    public static string Title => Strings.T("player.look.style");

    /// <summary>The line the Style panel's preview shows.</summary>
    public static string Sample => Strings.T("player.look.sample");

    public static string Brightness => Strings.T("player.look.brightness");

    /// <summary>"Size", "Brightness"…: the setting's name in the Style panel.</summary>
    public static string Name(SubtitleStyleSetting setting) => setting switch
    {
        SubtitleStyleSetting.Size => PlayerPanels.SubtitleSize,
        SubtitleStyleSetting.Background => PlayerPanels.SubtitleBackground,
        SubtitleStyleSetting.Font => PlayerPanels.SubtitleFont,
        SubtitleStyleSetting.Position => PlayerPanels.SubtitlePosition,
        _ => Brightness,
    };

    /// <summary>How many choices <paramref name="setting"/> has.</summary>
    public static int Count(SubtitleStyleSetting setting) => setting switch
    {
        SubtitleStyleSetting.Size => Settings.SubtitleSizes.Count,
        SubtitleStyleSetting.Background => Backgrounds.Count,
        SubtitleStyleSetting.Font => Fonts.Count,
        SubtitleStyleSetting.Position => Settings.SubtitleRaises.Count,
        _ => Settings.SubtitleBrightnesses.Count,
    };

    /// <summary>The place of <paramref name="settings"/>' choice for <paramref name="setting"/> among its choices (the nearest one offered).</summary>
    public static int IndexOf(Settings settings, SubtitleStyleSetting setting) => setting switch
    {
        SubtitleStyleSetting.Size => Nearest(Settings.SubtitleSizes, settings.SubtitleSize),
        SubtitleStyleSetting.Background => Math.Max(0, IndexIn(Backgrounds, settings.SubtitleBackground)),
        SubtitleStyleSetting.Font => Math.Max(0, IndexIn(Fonts, settings.SubtitleFont)),
        SubtitleStyleSetting.Position => Nearest(Settings.SubtitleRaises, settings.SubtitleRaise),
        _ => Math.Max(0, IndexIn(Settings.SubtitleBrightnesses, Settings.NearestBrightness(settings.SubtitleBrightness))),
    };

    /// <summary>The name of choice <paramref name="index"/> of <paramref name="setting"/>: "Normal", "Dark box", "85 %".</summary>
    public static string Label(SubtitleStyleSetting setting, int index) => setting switch
    {
        SubtitleStyleSetting.Size => PlayerPanels.SizeLabels[index],
        SubtitleStyleSetting.Background => PlayerPanels.BackgroundLabel(Backgrounds[index]),
        SubtitleStyleSetting.Font => PlayerPanels.FontLabel(Fonts[index]),
        SubtitleStyleSetting.Position => PlayerPanels.PositionLabels[index],
        _ => BrightnessLabel(Settings.SubtitleBrightnesses[index]),
    };

    /// <summary>The name of <paramref name="settings"/>' choice for <paramref name="setting"/>.</summary>
    public static string Value(Settings settings, SubtitleStyleSetting setting) => Label(setting, IndexOf(settings, setting));

    /// <summary><paramref name="settings"/> with choice <paramref name="index"/> of <paramref name="setting"/>.</summary>
    public static Settings With(Settings settings, SubtitleStyleSetting setting, int index) => setting switch
    {
        SubtitleStyleSetting.Size => settings with { SubtitleSize = Settings.SubtitleSizes[index] },
        SubtitleStyleSetting.Background => settings with { SubtitleBackground = Backgrounds[index] },
        SubtitleStyleSetting.Font => settings with { SubtitleFont = Fonts[index] },
        SubtitleStyleSetting.Position => settings with { SubtitleRaise = Settings.SubtitleRaises[index] },
        _ => settings with { SubtitleBrightness = Settings.SubtitleBrightnesses[index] },
    };

    /// <summary>
    /// The choice before (<paramref name="direction"/> −1) or after (+1) <paramref name="settings"/>'
    /// one: Left and Right stop at the ends, OK (<paramref name="wrap"/>) goes round to the first.
    /// </summary>
    public static Settings Step(Settings settings, SubtitleStyleSetting setting, int direction, bool wrap = false)
    {
        var count = Count(setting);
        var next = IndexOf(settings, setting) + Math.Sign(direction);
        next = wrap ? (next + count) % count : Math.Max(0, Math.Min(count - 1, next));
        return With(settings, setting, next);
    }

    /// <summary>"85 %": a brightness as a percentage, written as the language writes one.</summary>
    public static string BrightnessLabel(float brightness) =>
        Strings.T("player.look.percent", ("percent", (int)Math.Round(brightness * 100, MidpointRounding.AwayFromZero)));

    /// <summary>
    /// Each channel of text subtitles' fill at <paramref name="brightness"/>: white times it, so
    /// 255 (#FFFFFF) at 100 %, 217 (#D9D9D9) at 85 %, 179 (#B3B3B3) at 70 %, 140 (#8C8C8C) at 55 %.
    /// The outline and the box stay as they are.
    /// </summary>
    public static byte Fill(float brightness) =>
        (byte)Math.Round(255 * Math.Max(0f, Math.Min(1f, float.IsNaN(brightness) ? 1f : brightness)), MidpointRounding.AwayFromZero);

    static int Nearest(IReadOnlyList<float> values, float value)
    {
        var best = 0;
        for (var i = 1; i < values.Count; i++)
            if (Math.Abs(values[i] - value) < Math.Abs(values[best] - value)) best = i;
        return best;
    }

    static int IndexIn<T>(IReadOnlyList<T> list, T value)
    {
        for (var i = 0; i < list.Count; i++)
            if (EqualityComparer<T>.Default.Equals(list[i], value)) return i;
        return -1;
    }
}
