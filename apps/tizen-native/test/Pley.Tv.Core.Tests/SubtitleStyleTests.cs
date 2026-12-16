using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Player;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>The subtitles' look as the Style panel and Settings step it: its brightness's colour, the TV's fonts and the words.</summary>
[Collection(LanguageShown.Name)]
public sealed class SubtitleStyleTests : IDisposable
{
    public void Dispose()
    {
        Strings.Reset();
        SubtitleFaces.MeasureWith(null);
    }

    /// <summary>A TV whose own sans, 900 wide, draws every family it has no face for, and Roboto 1000.</summary>
    static Func<string, float> Tv(params (string Family, float Width)[] faces) =>
        family => family == "Roboto" ? 1000 : faces.Where(f => f.Family == family).Select(f => f.Width).DefaultIfEmpty(900).First();

    [Fact]
    public void A_font_is_offered_only_where_the_tv_has_a_face_for_it()
    {
        // "serif", "monospace" and "cursive" are the TV's own sans too.
        Assert.Equal(new[] { (SubtitleFont.Sans, "Roboto") }, SubtitleFaces.Find(Tv()));
        // The first of a font's families the TV has; one as wide as Roboto is Roboto.
        Assert.Equal(
            new[] { (SubtitleFont.Sans, "Roboto"), (SubtitleFont.Serif, "Tizen Serif"), (SubtitleFont.Casual, "cursive") },
            SubtitleFaces.Find(Tv(("Noto Serif", 1000.5f), ("Tizen Serif", 1040), ("Georgia", 1100), ("cursive", 850))));
    }

    [Fact]
    public void A_tv_with_one_font_has_no_font_to_choose()
    {
        SubtitleFaces.MeasureWith(Tv());
        Assert.DoesNotContain(SubtitleStyleSetting.Font, SubtitleStyle.All);
        Assert.Equal(4, SubtitleStyle.All.Count);
        // One saved before, or on a TV that has it, is drawn and named as what shows.
        var casual = new Settings { SubtitleFont = SubtitleFont.Casual };
        Assert.Equal(("Roboto", "Sans serif"), (SubtitleFaces.Family(casual.SubtitleFont), SubtitleStyle.Value(casual, SubtitleStyleSetting.Font)));

        // Settings has no row for it either.
        var account = new FakeAccount();
        account.Me.Value = new User { Id = 7, Name = "Ann", Scope = "library play profiles" };
        var settings = new Ui.SettingsModel(account, new Ui.MeModel(account, new FakeScheduler()));
        Assert.DoesNotContain(settings.Items(Ui.SettingsCategory.Display), i => i.Key == "row-subtitle-font");

        SubtitleFaces.MeasureWith(Tv(("Roboto Serif", 1080)));
        Assert.Contains(settings.Items(Ui.SettingsCategory.Display), i => i.Key == "row-subtitle-font");
        Assert.Equal(5, SubtitleStyle.All.Count);
        Assert.Equal(new[] { SubtitleFont.Sans, SubtitleFont.Serif }, SubtitleStyle.Fonts);
        Assert.Equal("Roboto Serif", SubtitleFaces.Family(SubtitleFont.Serif));
    }

    [Fact]
    public void Brightness_dims_the_texts_white_only()
    {
        // The levels and their colours, as packages/tv's subtitle-brightness fixture has them.
        var levels = Fixtures.Load("subtitle-brightness").GetProperty("levels").EnumerateArray().ToList();
        Assert.Equal(levels.Select(l => l.GetProperty("level").GetInt32()), Settings.SubtitleBrightnesses.Select(b => (int)Math.Round(b * 100)));
        foreach (var l in levels)
        {
            var fill = SubtitleStyle.Fill(l.GetProperty("level").GetInt32() / 100f);
            Assert.Equal(l.GetProperty("color").GetString(), $"#{fill:x2}{fill:x2}{fill:x2}");
        }
        // Out of range, the nearest end; nothing, full.
        Assert.Equal((0xFF, 0x00, 0xFF), (SubtitleStyle.Fill(1.5f), SubtitleStyle.Fill(-1), SubtitleStyle.Fill(float.NaN)));
    }

    /// <summary>
    /// A saved brightness as the web TV app reads its own (packages/tv's subtitle-brightness
    /// fixture, in percent where this app keeps a share): the nearest level, the brighter of two as
    /// near, and 100 % for what isn't a number. The rest of the settings stay.
    /// </summary>
    public static IEnumerable<object[]> SavedCases =>
        Fixtures.Load("subtitle-brightness").GetProperty("saved").EnumerateArray()
            .Select(c => new object[] { c.GetProperty("saved").GetRawText(), c.GetProperty("level").GetInt32() });

    [Theory]
    [MemberData(nameof(SavedCases))]
    public void A_saved_brightness_reads_as_the_nearest_level(string saved, int level)
    {
        var json = double.TryParse(saved, NumberStyles.Float, CultureInfo.InvariantCulture, out var percent)
            ? (percent / 100).ToString(CultureInfo.InvariantCulture)
            : saved;
        var store = new MemoryKeyValue();
        store.Set("pley.settings", "{\"quality\":\"original\",\"subtitleBrightness\":" + json + "}");
        var settings = new AppState(new AppPlatform("tizen", "client", store), new FakeServer().Transport,
            (_, _, _, _, _) => Task.FromResult(new EventEnd(0, false)), new FakeScheduler()).Settings.Value;
        Assert.Equal((level, "original"), ((int)Math.Round(settings.SubtitleBrightness * 100), settings.Quality));
    }

    [Fact]
    public void Steps_stop_at_the_ends_and_ok_goes_round()
    {
        var full = new Settings();
        Assert.Equal(full, SubtitleStyle.Step(full, SubtitleStyleSetting.Brightness, -1));
        Assert.Equal(0.85f, SubtitleStyle.Step(full, SubtitleStyleSetting.Brightness, 1).SubtitleBrightness);
        var dim = full with { SubtitleBrightness = 0.55f };
        Assert.Equal(dim, SubtitleStyle.Step(dim, SubtitleStyleSetting.Brightness, 1));
        Assert.Equal(1f, SubtitleStyle.Step(dim, SubtitleStyleSetting.Brightness, 1, wrap: true).SubtitleBrightness);
        var casual = full with { SubtitleFont = SubtitleFont.Casual };
        Assert.Equal(SubtitleFont.Sans, SubtitleStyle.Step(casual, SubtitleStyleSetting.Font, 1, wrap: true).SubtitleFont);
        // A size saved between two offered steps from the nearest.
        Assert.Equal(0.06f, SubtitleStyle.Step(full with { SubtitleSize = 0.05f }, SubtitleStyleSetting.Size, 1).SubtitleSize);
    }

    [Fact]
    public void The_words_in_every_language_percentages_as_each_writes_them()
    {
        Assert.Equal(("Style", "Subtitles will look like this.", "Brightness", "85%"),
            (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.Brightness, SubtitleStyle.BrightnessLabel(0.85f)));
        Strings.Use("fr");
        Assert.Equal(("Style", "Les sous-titres ressembleront à ceci.", "Luminosité", "85\u00a0%"),
            (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.Brightness, SubtitleStyle.BrightnessLabel(0.85f)));
        Assert.Equal("Luminosité des sous-titres", Ui.SettingsText.SubtitleBrightness);
        Strings.Use("de");
        Assert.Equal(("Stil", "So sehen die Untertitel aus.", "55\u00a0%"), (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.BrightnessLabel(0.55f)));
        Strings.Use("es");
        Assert.Equal(("Estilo", "Así se verán los subtítulos.", "70\u00a0%"), (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.BrightnessLabel(0.7f)));
        Strings.Use("pl");
        Assert.Equal(("Styl", "Tak będą wyglądać napisy.", "Jasność", "100%"),
            (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.Brightness, SubtitleStyle.BrightnessLabel(1f)));
        Strings.Use("zh-CN");
        Assert.Equal(("样式", "字幕将显示成这样。", "亮度"), (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.Brightness));
        Strings.Use("zh-TW");
        Assert.Equal(("樣式", "字幕將顯示成這樣。", "亮度"), (SubtitleStyle.Title, SubtitleStyle.Sample, SubtitleStyle.Brightness));
    }
}
