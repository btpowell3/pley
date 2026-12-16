using System;
using System.Collections.Generic;
using System.Linq;

namespace Pley.Tv.Core.Player;

/// <summary>A line of a cue as it is drawn: its spans, and its width and height in the subtitles' font.</summary>
public sealed record CueLine(IReadOnlyList<CueSpan> Spans, float Width, float Height);

/// <summary>
/// A cue broken into the lines it is drawn in. The TV breaks a long line itself but doesn't say
/// where, and the dark box behind the text is as wide as each line's words, so with a box the app
/// breaks it.
/// </summary>
public static class CueLines
{
    /// <summary>Closing marks, small kana and the like: no line of Chinese or Japanese starts with one.</summary>
    const string NeverFirst = "、。，．,.・：；:;？！?!゛゜ヽヾゝゞ々ー’”)）]］}｝〉》」』】〕…‥％%ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ";

    /// <summary>Opening marks: no line of Chinese or Japanese ends with one.</summary>
    const string NeverLast = "‘“(（[［{｛〈《「『【〔";

    /// <summary>
    /// <paramref name="lines"/> with each one wider than <paramref name="room"/> broken where its
    /// language breaks it: between words, between Chinese or Japanese characters, and inside a word
    /// only when the word alone is too wide. <paramref name="measure"/> says how wide and tall
    /// spans draw on one line.
    /// </summary>
    public static IReadOnlyList<CueLine> Wrap(IReadOnlyList<IReadOnlyList<CueSpan>> lines, float room, Func<IReadOnlyList<CueSpan>, (float Width, float Height)> measure)
    {
        var drawn = new List<CueLine>();
        foreach (var line in lines)
        {
            var text = string.Concat(line.Select(s => s.Text));
            var start = 0;
            while (true)
            {
                var rest = Measured(start, text.Length);
                if (rest.Width <= room || text.Length - start < 2)
                {
                    drawn.Add(rest);
                    break;
                }
                var ends = Enumerable.Range(start + 1, text.Length - start - 1);
                var (fits, end) = Longest(start, ends.Where(i => Breaks(text, i)).ToList());
                if (fits == null) (fits, end) = Longest(start, ends.Where(i => !char.IsLowSurrogate(text[i])).ToList());
                if (fits == null)
                {
                    // Not even one character fits: the rest goes as it is.
                    drawn.Add(rest);
                    break;
                }
                drawn.Add(fits);
                start = end;
            }

            CueLine Measured(int from, int to)
            {
                var spans = Slice(line, from, to);
                var (width, height) = measure(spans);
                return new CueLine(spans, width, height);
            }

            // The last of `ends` a line from `from` may end at and still fit, found by halves: each try lays text out.
            (CueLine?, int) Longest(int from, IReadOnlyList<int> ends)
            {
                CueLine? best = null;
                int at = from, low = 0, high = ends.Count - 1;
                while (low <= high)
                {
                    var middle = (low + high) / 2;
                    var candidate = Measured(from, ends[middle]);
                    if (candidate.Width <= room)
                    {
                        (best, at) = (candidate, ends[middle]);
                        low = middle + 1;
                    }
                    else high = middle - 1;
                }
                return (best, at);
            }
        }
        return drawn;
    }

    /// <summary>Whether a line may end before character <paramref name="i"/> of <paramref name="text"/>.</summary>
    static bool Breaks(string text, int i)
    {
        char before = text[i - 1], after = text[i];
        if (IsSpace(after)) return false;
        if (IsSpace(before)) return true;
        if (before == '-' && i > 1 && char.IsLetter(text[i - 2])) return char.IsLetter(after);
        return (IsIdeographic(before) || IsIdeographic(after)) && NeverFirst.IndexOf(after) < 0 && NeverLast.IndexOf(before) < 0;
    }

    /// <summary>A space a line may break at: not a no-break one.</summary>
    static bool IsSpace(char c) => char.IsWhiteSpace(c) && c != '\u00a0' && c != '\u2007' && c != '\u202f';

    /// <summary>Chinese characters, kana and their full-width punctuation. Korean breaks at its spaces.</summary>
    static bool IsIdeographic(char c) => c is >= '\u2e80' and <= '\u30ff' or >= '\u31f0' and <= '\u9fff' or >= '\uf900' and <= '\ufaff' or >= '\uff00' and <= '\uffef';

    /// <summary>Characters <paramref name="from"/> to <paramref name="to"/> of <paramref name="line"/> in their styles, without the spaces at either end.</summary>
    static IReadOnlyList<CueSpan> Slice(IReadOnlyList<CueSpan> line, int from, int to)
    {
        var text = string.Concat(line.Select(s => s.Text));
        while (from < to && IsSpace(text[from])) from++;
        while (to > from && IsSpace(text[to - 1])) to--;
        var spans = new List<CueSpan>();
        var at = 0;
        foreach (var span in line)
        {
            int first = Math.Max(from, at), last = Math.Min(to, at + span.Text.Length);
            if (first < last) spans.Add(span with { Text = span.Text.Substring(first - at, last - first) });
            at += span.Text.Length;
        }
        return spans;
    }
}
