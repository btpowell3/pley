using System;
using System.Collections.Generic;
using System.Linq;

namespace Pley.Tv.Core.Player;

/// <summary>
/// The TV's faces for the subtitle fonts. Tizen draws a family it doesn't have in its own sans
/// serif, and takes "serif", "monospace" and "cursive" for that sans serif too, so a font is
/// offered only when one of its families measures unlike it and unlike the app's Roboto, as the web
/// TV app's <c>fontsHere</c> does. Sans serif, which is Roboto, always is.
/// </summary>
public static class SubtitleFaces
{
    public const string Sans = "Roboto";

    /// <summary>What the families are measured by: letters and digits whose widths tell faces apart.</summary>
    public const string Sample = "The quick brown fox jumps over the lazy dog 0123456789 WMwmil";

    /// <summary>A family no TV has: how wide the TV's stand-in for a missing one draws.</summary>
    const string Missing = "Pley asks for a missing font";

    /// <summary>Each font's families, the first one the TV has drawing it (the web TV app's stacks).</summary>
    static readonly IReadOnlyList<(SubtitleFont Font, string[] Families)> Families = new[]
    {
        (SubtitleFont.Serif, new[] { "Roboto Serif", "Noto Serif", "DejaVu Serif", "Tizen Serif", "Georgia", "serif" }),
        (SubtitleFont.Monospace, new[] { "Roboto Mono", "Noto Sans Mono", "DejaVu Sans Mono", "monospace" }),
        (SubtitleFont.Casual, new[] { "Comic Sans MS", "Comic Neue", "Coming Soon", "cursive" }),
    };

    static Func<string, float>? measure;
    static IReadOnlyList<(SubtitleFont Font, string Family)>? here;

    /// <summary>
    /// Says how wide <see cref="Sample"/> draws in a family, to find the TV's faces with, once, when
    /// they are first asked for. Without it every font is offered, in its generic family.
    /// </summary>
    public static void MeasureWith(Func<string, float>? width)
    {
        measure = width;
        here = null;
    }

    /// <summary>The fonts this TV draws, each with the family that draws it, in the order they are offered.</summary>
    public static IReadOnlyList<(SubtitleFont Font, string Family)> Here => here ??= measure != null
        ? Find(measure)
        : new[] { (SubtitleFont.Sans, Sans) }.Concat(Families.Select(f => (f.Font, f.Families.Last()))).ToList();

    /// <summary>The fonts offered on this TV, sans serif first.</summary>
    public static IReadOnlyList<SubtitleFont> Fonts => Here.Select(f => f.Font).ToList();

    /// <summary>The family <paramref name="font"/> is drawn in: sans serif's when the TV has no face for it.</summary>
    public static string Family(SubtitleFont font) => Here.FirstOrDefault(f => f.Font == font).Family ?? Sans;

    /// <summary>The fonts that <paramref name="width"/>, the width of <see cref="Sample"/> in a family, tells from Roboto and from a missing font.</summary>
    public static IReadOnlyList<(SubtitleFont Font, string Family)> Find(Func<string, float> width)
    {
        var plain = new[] { width(Sans), width(Missing) };
        var found = new List<(SubtitleFont, string)> { (SubtitleFont.Sans, Sans) };
        foreach (var (font, families) in Families)
        {
            var family = families.FirstOrDefault(f =>
            {
                var w = width(f);
                return plain.All(p => Math.Abs(w - p) > 1);
            });
            if (family != null) found.Add((font, family));
        }
        return found;
    }
}
