using System;
using System.Globalization;
using System.Linq;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Live;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Requests;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>Live TV, requests and Discover in French and Spanish; English is the other tests'.</summary>
[Collection(LanguageShown.Name)]
public sealed class LiveAndRequestsWordsTests : IDisposable
{
    const long Now = 1_761_825_600, Day = 86_400; // 30 Oct 2025, 12:00 UTC
    readonly RequestText texts = new RequestText(() => Now, TimeZoneInfo.Utc);

    public void Dispose() => Strings.Reset();

    [Fact]
    public void Live_TV_reads_in_French()
    {
        Strings.Use("fr");
        Assert.Equal("TV en direct", LiveText.Title);
        Assert.Equal("Il reste 12 min", LiveText.TimeLeft(FakeLive.Program(1, 0, 720, ""), 0));
        Assert.Equal("Il reste 1 h 5 min", LiveText.TimeLeft(FakeLive.Program(1, 0, 3900, ""), 0));
        Assert.Equal("Sa seule connexion diffuse :", LiveText.ConnectionsWatching(1));
        Assert.Equal("Ses 2 connexions diffusent :", LiveText.ConnectionsWatching(2));
        Assert.Equal("3 personnes", LiveText.Holders(new BusyConnection { People = 3 }));
        Assert.Equal("TF1 est indisponible", LiveText.TroubleTitle(new LiveTrouble(LiveTroubleKind.Unavailable, ""), "TF1"));
        Assert.Equal("Cette chaîne n’est plus regardée.", LiveTrouble.Stopped(null).Message);
        Assert.Equal("S2 É14", new LiveProgram { Season = 2, Episode = 14 }.EpisodeLabel);
        var clock = new LiveClock(CultureInfo.GetCultureInfo("fr-FR"), TimeZoneInfo.Utc);
        Assert.Equal("Aujourd’hui", clock.Day(Now + 3600, Now));
        Assert.Equal("À suivre 12:00 · Le Journal", clock.Next(FakeLive.Program(1, Now, Now + 1, "Le Journal")));
        // Playback details, in the film player's words.
        var hevc = new LivePlan { VideoCodec = "hevc", Interlaced = true, AudioCodec = "dts", AudioChannels = 2, Video = "libx264", Audio = "aac", Kbps = 4_500 };
        Assert.Equal(new[]
        {
            ("Lecture", "Transcodage"),
            ("Pourquoi", "La vidéo entrelacée est convertie en progressif."),
            ("Vidéo", "HEVC · entrelacé → H.264"),
            ("Audio", "DTS 2.0 → AAC 2.0"),
            ("Débit", "4,5 Mbit/s"),
            ("Encodeur", "x264"),
        }, LiveDetails.Facts(false, hevc, ClientCaps.Of(TizenCaps.Of(new TizenFacts()))).Select(f => (f.Label, f.Value)));
        Assert.Equal("Cet appareil ne lit pas la vidéo AV1.", LiveText.WhyVideo("AV1"));
        Assert.Equal("Cet appareil ne lit pas l’audio DTS.", LiveText.WhyAudio("DTS"));
    }

    [Theory]
    [InlineData("zh-CN")]
    [InlineData("zh-TW")]
    public void Chinese_days_put_the_month_first_as_item_pages_do(string language)
    {
        Strings.Use(language);
        var weekday = new DateTime(2025, 11, 1).ToString("ddd", Strings.Culture);
        Assert.Equal($"{weekday} 11月 1", new LiveClock(null, TimeZoneInfo.Utc).Day(Now + 2 * Day, Now));
        Assert.Equal("11月 4", texts.DayOf(1_762_257_600));
        Assert.Equal("11月 4, 2026", texts.DayOf(1_793_793_600));
        Assert.Equal("4月 1, 2023", Ui.ItemFormat.Date("2023-04-01"));
    }

    [Fact]
    public void Live_TV_reads_in_Spanish()
    {
        Strings.Use("es");
        Assert.Equal("TV en vivo", LiveText.Title);
        Assert.Equal("Queda 1 min", LiveText.TimeLeft(FakeLive.Program(1, 0, 10, ""), 0));
        Assert.Equal("Quedan 12 min", LiveText.TimeLeft(FakeLive.Program(1, 0, 720, ""), 0));
        Assert.Equal("3 personas", LiveText.Holders(new BusyConnection { People = 3 }));
        Assert.Equal("No hay canal 9", LiveText.NoChannel("9"));
        Assert.Equal("El video entrelazado se convierte a progresivo.", LiveText.WhyInterlaced);
        Assert.Equal("Este dispositivo no reproduce el video HEVC 10 bits.", LiveText.WhyVideo("HEVC 10 bits"));
        Assert.Equal("Este dispositivo no reproduce el audio DTS.", LiveText.WhyAudio("DTS"));
        Assert.Equal("T2 E14", new LiveProgram { Season = 2, Episode = 14 }.EpisodeLabel);
        // The server's words go in as they are.
        Assert.Equal("No se guardó el favorito: No.", LiveText.FavoriteFailed(new ApiException(500, "internal", "no")));
    }

    [Fact]
    public void Requests_read_in_French()
    {
        Strings.Use("fr");
        Assert.Equal("Saisons 1–2 et épisodes spéciaux", RequestText.Seasons(new[] { 0, 1, 2 }));
        Assert.Equal("Téléchargement 42 % · dans 20 min", texts.Pill(new StagePill.Downloading(0.42f, Now + 20 * 60, DownloadState.Downloading)));
        Assert.Equal("dans 3 heures", texts.Until(Now + 3 * 3_600));
        // The TV's clock, here the language's where it doesn't say: 24 hours in French.
        Assert.Equal("aujourd’hui à 21:00", texts.DayOf(Now + 9 * 3_600));
        // The day before the month, in French words.
        Assert.Equal($"Sortie : {new DateTime(2025, 11, 4).ToString("d MMM", Strings.Culture)}", texts.Pill(new StagePill.Waiting(false, 1_762_257_600)));
        Assert.Equal(new[] { "Vous pouvez encore demander 2 films et 5 saisons.", "Limites : 3 films et 10 saisons sur 7 jours." },
            texts.Allowance(new Allowance(2, 5, 3, 10, null, null)));
        Assert.Equal("Saison 2 de « Severance » est prête à regarder.",
            RequestText.Notice(new RequestNotice.Ready(2, 47, "Severance", TitleKind.Show, 201, new[] { 2 }, false)));
        Assert.Equal("Demander 1 saison", RequestText.PickerButton(new SeasonPicker(Array.Empty<PickerSeason>(), new[] { 3 }, null)));
        Assert.Equal("1 épisode sur 10 dans la bibliothèque",
            RequestText.SeasonState(new DiscoverSeason { Number = 1, Episodes = 10, InLibrary = 1, State = SeasonState.Partial }));
        Assert.Equal("3 demandes vous attendent, 1 n’a pas pu être envoyée", RequestText.Count(new RequestsEntry(Requests: true, Manage: true, Badge: 3, Failed: 1)));
    }

    [Fact]
    public void Requests_read_in_German()
    {
        Strings.Use("de");
        Assert.Equal("Staffeln 1–2 und Specials", RequestText.Seasons(new[] { 0, 1, 2 }));
        Assert.Equal("in 3 Stunden", texts.Until(Now + 3 * 3_600));
        Assert.Equal($"heute um {new DateTime(2025, 10, 30, 21, 0, 0).ToString("t", Strings.Culture)}", texts.DayOf(Now + 9 * 3_600));
        // The day with its period, before the month in German words.
        Assert.Equal($"Erscheint: {new DateTime(2025, 11, 4).ToString("d. MMM", Strings.Culture)}", texts.Pill(new StagePill.Waiting(false, 1_762_257_600)));
        Assert.StartsWith("4. ", texts.DayOf(1_762_257_600));
        Assert.Equal(new DateTime(2026, 1, 2).ToString("d. MMM yyyy", Strings.Culture), texts.DayOf(1_767_355_200));
        Assert.Equal(new[] { "Du kannst 2 weitere Filme und 5 weitere Staffeln anfragen.", "Limits: 3 Filme und 10 Staffeln pro 7 Tage." },
            texts.Allowance(new Allowance(2, 5, 3, 10, null, null)));
        Assert.Equal("Staffel 2 von „Severance“ ist bereit zum Ansehen.",
            RequestText.Notice(new RequestNotice.Ready(2, 47, "Severance", TitleKind.Show, 201, new[] { 2 }, false)));
    }

    [Fact]
    public void Live_TV_and_requests_read_in_Turkish()
    {
        Strings.Use("tr");
        Assert.Equal("Canlı TV", LiveText.Title);
        Assert.Equal("12 dk kaldı", LiveText.TimeLeft(FakeLive.Program(1, 0, 720, ""), 0));
        Assert.Equal("1 sa 5 dk kaldı", LiveText.TimeLeft(FakeLive.Program(1, 0, 3900, ""), 0));
        Assert.Equal("2 bağlantıyı kullananlar:", LiveText.ConnectionsWatching(2));
        Assert.Equal("TRT 1 oynatılmıyor", LiveText.TroubleTitle(new LiveTrouble(LiveTroubleKind.Unavailable, ""), "TRT 1"));
        Assert.Equal("9 numaralı kanal yok", LiveText.NoChannel("9"));
        Assert.Equal("S2 B14", new LiveProgram { Season = 2, Episode = 14 }.EpisodeLabel);
        // The weekday last, as Turkish writes it.
        var clock = new LiveClock(CultureInfo.GetCultureInfo("tr-TR"), TimeZoneInfo.Utc);
        Assert.Equal("Bugün", clock.Day(Now + 3600, Now));
        Assert.Equal("1 Kas Cmt", clock.Day(Now + 2 * Day, Now));

        Assert.Equal("Sezonlar 1–2 ve özel bölümler", RequestText.Seasons(new[] { 0, 1, 2 }));
        // The percent sign before the number.
        Assert.Equal("İndiriliyor %42 · 20 dk sonra", texts.Pill(new StagePill.Downloading(0.42f, Now + 20 * 60, DownloadState.Downloading)));
        Assert.Equal("3 saat sonra", texts.Until(Now + 3 * 3_600));
        Assert.Equal("bugün saat 21:00", texts.DayOf(Now + 9 * 3_600));
        Assert.Equal("Çıkış tarihi: 4 Kas", texts.Pill(new StagePill.Waiting(false, 1_762_257_600)));
        Assert.Equal("2 Oca 2026", texts.DayOf(1_767_355_200));
        Assert.Equal(new[] { "2 film daha ve 5 sezon daha isteyebilirsiniz.", "Sınırlar: 7 günde 3 film ve 10 sezon." },
            texts.Allowance(new Allowance(2, 5, 3, 10, null, null)));
        Assert.Equal("“Severance”: Sezon 2 izlemeye hazır.",
            RequestText.Notice(new RequestNotice.Ready(2, 47, "Severance", TitleKind.Show, 201, new[] { 2 }, false)));
        Assert.Equal("Reddedildi: “Bize göre değil”. 12 gün sonra yeniden isteyebilirsiniz.",
            texts.Declined(new MainAction.Declined("Bize göre değil", Now + 12 * Day)));
        Assert.Equal("3 istek işlem bekliyor, 1 tanesi gönderilemedi", RequestText.Count(new RequestsEntry(Requests: true, Manage: true, Badge: 3, Failed: 1)));
    }

    [Fact]
    public void Live_TV_and_requests_read_in_Korean()
    {
        Strings.Use("ko");
        Assert.Equal("실시간 TV", LiveText.Title);
        Assert.Equal("12분 남음", LiveText.TimeLeft(FakeLive.Program(1, 0, 720, ""), 0));
        Assert.Equal("1시간 5분 남음", LiveText.TimeLeft(FakeLive.Program(1, 0, 3900, ""), 0));
        Assert.Equal("연결 2개에서 시청 중:", LiveText.ConnectionsWatching(2));
        Assert.Equal("KBS 1 채널이 재생되지 않습니다", LiveText.TroubleTitle(new LiveTrouble(LiveTroubleKind.Unavailable, ""), "KBS 1"));
        Assert.Equal("9번 채널이 없습니다", LiveText.NoChannel("9"));
        Assert.Equal("S2 E14", new LiveProgram { Season = 2, Episode = 14 }.EpisodeLabel);
        // The weekday after the day, in brackets, as Korean writes it.
        var clock = new LiveClock(CultureInfo.GetCultureInfo("ko-KR"), TimeZoneInfo.Utc);
        Assert.Equal("오늘", clock.Day(Now + 3600, Now));
        Assert.Equal("11월 1일 (토)", clock.Day(Now + 2 * Day, Now));

        Assert.Equal("시즌 1–2 및 스페셜", RequestText.Seasons(new[] { 0, 1, 2 }));
        Assert.Equal("다운로드 중 42% · 20분 후", texts.Pill(new StagePill.Downloading(0.42f, Now + 20 * 60, DownloadState.Downloading)));
        Assert.Equal("3시간 후", texts.Until(Now + 3 * 3_600));
        Assert.Equal("11월 4일 공개", texts.Pill(new StagePill.Waiting(false, 1_762_257_600)));
        Assert.Equal("2026년 1월 2일", texts.DayOf(1_767_355_200));
        Assert.Equal(new[] { "영화 2편 및 시즌 5개 더 요청할 수 있습니다.", "한도: 7일마다 영화 3편 및 시즌 10개." },
            texts.Allowance(new Allowance(2, 5, 3, 10, null, null)));
        Assert.Equal("“Severance”의 시즌 2 시청 준비가 되었습니다.",
            RequestText.Notice(new RequestNotice.Ready(2, 47, "Severance", TitleKind.Show, 201, new[] { 2 }, false)));
        Assert.Equal("거절됨: “우리 취향이 아닙니다”. 12일 후 다시 요청할 수 있습니다.",
            texts.Declined(new MainAction.Declined("우리 취향이 아닙니다", Now + 12 * Day)));
        Assert.Equal("확인이 필요한 요청 3개, 1개는 보내지 못함", RequestText.Count(new RequestsEntry(Requests: true, Manage: true, Badge: 3, Failed: 1)));
    }

    [Fact]
    public void Requests_read_in_Spanish()
    {
        Strings.Use("es");
        Assert.Equal("Temporada 3 y especiales", RequestText.Seasons(new[] { 3, 0 }));
        Assert.Equal("mañana", texts.Until(Now + Day));
        Assert.Equal("en 12 días", texts.Until(Now + 12 * Day));
        // A 24-hour time has its hours in two digits, as every app writes it ("9:00" is Spanish's own).
        Assert.Equal("mañana a las 09:00", texts.DayOf(Now + 21 * 3_600));
        Assert.Equal("Rechazado: “No es para nosotros”. Podrás volver a solicitarlo en 12 días.",
            texts.Declined(new MainAction.Declined("No es para nosotros", Now + 12 * Day)));
        var request = new MediaRequest { Id = 60, Kind = TitleKind.Movie, TmdbId = 1, Title = "Arrival", Status = RequestStatus.Pending };
        Assert.Equal("Solicitaste “Arrival”: un administrador decidirá.", RequestText.Asked(new Asked(request, true), "Arrival"));
        Assert.Equal("1 de tus solicitudes tiene novedades", RequestText.Notice(new RequestNotice.News(10, 1)));
        Assert.Equal("1 episodio", RequestText.SeasonState(new DiscoverSeason { Number = 3, Episodes = 1, State = SeasonState.Missing }));
        Assert.Equal("Serie", RequestText.Kind(TitleKind.Show));
    }
}
