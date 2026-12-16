using System.Collections.Generic;
using System.Linq;
using Pley.Tv.Core.Player;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>The lines a cue is drawn in with a box behind each, in a font where every character is 10 wide and 12 tall.</summary>
public class CueLinesTests
{
    static IReadOnlyList<CueLine> Wrap(float room, params CueSpan[][] lines) =>
        CueLines.Wrap(lines, room, spans => (spans.Sum(s => s.Text.Length) * 10, 12));

    static string[] Text(float room, params string[] lines) =>
        Wrap(room, lines.Select(l => new[] { new CueSpan(l) }).ToArray()).Select(l => string.Concat(l.Spans.Select(s => s.Text))).ToArray();

    [Fact]
    public void Lines_that_fit_stay_each_as_wide_as_its_words()
    {
        var lines = Wrap(200, new[] { new CueSpan("- Who's there?") }, new[] { new CueSpan("- Me.") });
        Assert.Equal(new[] { (140f, 12f), (50f, 12f) }, lines.Select(l => (l.Width, l.Height)));
    }

    [Fact]
    public void A_long_line_breaks_between_words_without_the_space_it_breaks_at()
    {
        Assert.Equal(new[] { "Nobody", "remembers", "a thing" }, Text(90, "Nobody remembers a thing"));
        // As wide as the room still fits; the cue's own lines are kept apart.
        Assert.Equal(new[] { "one two", "three" }, Text(70, "one two", "three"));
        // A hyphen inside a word breaks after it, a dash before one doesn't.
        Assert.Equal(new[] { "well-", "known" }, Text(60, "well-known"));
        Assert.Equal(new[] { "to", "-5" }, Text(40, "to -5"));
    }

    [Fact]
    public void A_no_break_space_holds_its_words_together()
    {
        Assert.Equal(new[] { "Vous", "venez\u00a0?" }, Text(70, "Vous venez\u00a0?"));
    }

    [Fact]
    public void A_word_too_wide_for_the_room_breaks_inside_but_never_inside_a_character()
    {
        Assert.Equal(new[] { "abcde", "fgh" }, Text(50, "abcdefgh"));
        Assert.Equal(new[] { "a\U0001F3B5", "\U0001F3B5b" }, Text(40, "a\U0001F3B5\U0001F3B5b"));
        // Not even one fits: it is drawn whole rather than lost.
        Assert.Equal(new[] { "ab" }, Text(5, "ab"));
    }

    [Fact]
    public void Chinese_and_japanese_break_between_characters_but_not_before_a_closing_mark_or_after_an_opening_one()
    {
        Assert.Equal(new[] { "字幕将显", "示成这样" }, Text(40, "字幕将显示成这样"));
        Assert.Equal(new[] { "字幕はこ", "う見えま", "す。" }, Text(40, "字幕はこう見えます。"));
        // The fifth character is a full stop: the one before it goes down with it.
        Assert.Equal(new[] { "見えま", "す。" }, Text(40, "見えます。"));
        // The third is an opening mark: it goes down with what it opens.
        Assert.Equal(new[] { "彼は", "「犬」" }, Text(30, "彼は「犬」"));
        // Korean breaks at its spaces.
        Assert.Equal(new[] { "자막은", "이렇게" }, Text(50, "자막은 이렇게"));
    }

    [Fact]
    public void Each_part_keeps_its_style()
    {
        var lines = Wrap(90, new[] { new CueSpan("- "), new CueSpan("Somebody must", Italic: true), new CueSpan(" have") });
        Assert.Equal(new[] { new CueSpan("-") }, lines[0].Spans);
        Assert.Equal(new[] { new CueSpan("Somebody", Italic: true) }, lines[1].Spans);
        Assert.Equal(new[] { new CueSpan("must", Italic: true), new CueSpan(" have") }, lines[2].Spans);
    }

    [Fact]
    public void An_empty_line_stays_one()
    {
        Assert.Equal(new[] { "a", "", "b" }, Text(50, "a", "", "b"));
    }
}
