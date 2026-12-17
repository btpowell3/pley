using System;
using Pley.Tv.Core.Player;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>The player and the videos on a drive in French and Spanish; English is the other tests'.</summary>
[Collection(LanguageShown.Name)]
public sealed class PlayerWordsTests : IDisposable
{
    public void Dispose() => Strings.Reset();

    [Fact]
    public void The_players_controls_and_panels_read_in_French_and_Spanish()
    {
        Strings.Use("fr");
        Assert.Equal("Sous-titres", PlayerText.Subtitles);
        Assert.Equal("Vitesse", PlayerPanels.Build(PlayerPanelKind.Speed, new PlayerState(), 0, new Settings()).Title);
        Assert.Equal("Sous-titres : Anglais (SRT)", PlayerText.SubtitlesToast("Anglais (SRT)"));
        Assert.Equal("À suivre · S1 · É2", SessionText.UpNext("S1 · É2"));
        Assert.Equal("Lecture depuis un autre appareil", Casts.Banner(" "));
        Assert.Equal("8 Mbit/s 720p", SessionText.Quality(Qualities.ById("8m"), 720));
        Strings.Use("es");
        Assert.Equal("Subtítulos", PlayerText.Subtitles);
        Assert.Equal("Automática · 8 Mbps 1080p", SessionText.Automatic(SessionText.Quality(Qualities.ById("8m"))));
        Assert.Equal("Reproduciendo desde Salón", Casts.Banner("Salón"));
    }

    [Fact]
    public void The_player_reads_in_Polish_its_counts_in_their_forms_and_its_decimals_with_a_comma()
    {
        Strings.Use("pl");
        Assert.Equal("Napisy", PlayerText.Subtitles);
        Assert.Equal("Napisy: Angielski (SRT)", PlayerText.SubtitlesToast("Angielski (SRT)"));
        Assert.Equal("Następne · S1 · O2", SessionText.UpNext("S1 · O2"));
        Assert.Equal("Odtwarzanie z: inne urządzenie", Casts.Banner(" "));
        Assert.Equal("8 Mb/s 720p", SessionText.Quality(Qualities.ById("8m"), 720));
        Assert.Equal("1 godzina 2 minuty, łącznie 0 sekund", PlayerText.Position(3_720_000, 0));
        Assert.Equal("2 godziny 1 sekunda", PlayerText.Spoken(7_201_000));
        Assert.Equal("5 godzin 22 minuty 12 sekund", PlayerText.Spoken(19_332_000));
        Assert.Equal("+0,5 s", SubtitleSync.Label(500));
        Assert.Equal("1,25×", PlaybackSpeeds.Label(1.25));
    }

    [Fact]
    public void The_player_reads_in_German_its_counts_in_two_forms_and_its_decimals_with_a_comma()
    {
        Strings.Use("de");
        Assert.Equal("Untertitel", PlayerText.Subtitles);
        Assert.Equal("Untertitel: Englisch (SRT)", PlayerText.SubtitlesToast("Englisch (SRT)"));
        Assert.Equal("Als Nächstes · S1 · F2", SessionText.UpNext("S1 · F2"));
        Assert.Equal("Wiedergabe von: ein anderes Gerät", Casts.Banner(" "));
        Assert.Equal("1 Stunde 2 Minuten von 0 Sekunden", PlayerText.Position(3_720_000, 0));
        Assert.Equal("2 Stunden 1 Sekunde", PlayerText.Spoken(7_201_000));
        Assert.Equal("+0,5 s", SubtitleSync.Label(500));
        Assert.Equal("1,25×", PlaybackSpeeds.Label(1.25));
        Assert.Equal("Jetzt abspielen (7)", PlayerText.PlayNowIn(7));
    }

    [Fact]
    public void The_player_reads_in_Turkish_its_counts_in_two_forms_and_its_decimals_with_a_comma()
    {
        Strings.Use("tr");
        Assert.Equal("Altyazılar", PlayerText.Subtitles);
        Assert.Equal("Altyazı: İngilizce (SRT)", PlayerText.SubtitlesToast("İngilizce (SRT)"));
        Assert.Equal("Sıradaki · S1 · B2", SessionText.UpNext("S1 · B2"));
        Assert.Equal("Şu cihazdan oynatılıyor: başka bir cihaz", Casts.Banner(" "));
        Assert.Equal("1 saat 2 dakika, toplam 0 saniye", PlayerText.Position(3_720_000, 0));
        Assert.Equal("2 saat 1 saniye", PlayerText.Spoken(7_201_000));
        Assert.Equal("+0,5 sn", SubtitleSync.Label(500));
        Assert.Equal("1,25×", PlaybackSpeeds.Label(1.25));
        Assert.Equal("Şimdi oynat (7)", PlayerText.PlayNowIn(7));
        Assert.Equal("Sahne 3 · Soygun", PlayerText.ChapterLine(new ChapterMark("Soygun", 0, 1, null), 2));
        Assert.Equal("BÖLÜM 3", PlayerText.ChapterLine(new ChapterMark("BÖLÜM 3", 0, 1, null), 2));
    }

    [Fact]
    public void The_player_reads_in_Korean_its_counts_in_one_form()
    {
        Strings.Use("ko");
        Assert.Equal("자막", PlayerText.Subtitles);
        Assert.Equal("자막: 영어 (SRT)", PlayerText.SubtitlesToast("영어 (SRT)"));
        Assert.Equal("다음 재생 · 시즌 1 · 2화", SessionText.UpNext("시즌 1 · 2화"));
        Assert.Equal("다른 기기에서 재생 중", Casts.Banner(" "));
        Assert.Equal("전체 0초 중 1시간 2분", PlayerText.Position(3_720_000, 0));
        Assert.Equal("2시간 1초", PlayerText.Spoken(7_201_000));
        Assert.Equal("+0.5초", SubtitleSync.Label(500));
        Assert.Equal("1.25×", PlaybackSpeeds.Label(1.25));
        Assert.Equal("지금 재생(7)", PlayerText.PlayNowIn(7));
        Assert.Equal("챕터 3 · 강도", PlayerText.ChapterLine(new ChapterMark("강도", 0, 1, null), 2));
        Assert.Equal("챕터 3", PlayerText.ChapterLine(new ChapterMark("챕터 3", 0, 1, null), 2));
    }

    [Fact]
    public void Counts_and_numbers_are_the_languages_own()
    {
        Strings.Use("fr");
        Assert.Equal("1 heure 2 minutes sur 0 seconde", PlayerText.Position(3_720_000, 0));
        Assert.Equal("+0,5 s", SubtitleSync.Label(500));
        Assert.Equal("1,25×", PlaybackSpeeds.Label(1.25));
        Assert.Equal("−1,5 s", AudioDelays.Label(-1_500));
        Strings.Use("es");
        Assert.Equal("2 horas 1 segundo", PlayerText.Spoken(7_201_000));
        Assert.Equal("+30 s", PlayerText.Badge(30_000));
    }

    [Fact]
    public void Play_now_counts_down_in_every_language_in_its_own_words_for_play_now()
    {
        foreach (var language in Languages.All)
        {
            Strings.Use(language);
            Assert.StartsWith(PlayerText.PlayNow, PlayerText.PlayNowLabel(7, reduced: false));
            Assert.Contains("7", PlayerText.PlayNowLabel(7, reduced: false));
            Assert.Equal(PlayerText.PlayNow, PlayerText.PlayNowLabel(null, reduced: false));
            Assert.Equal(PlayerText.NextIn(7), PlayerText.PlayNowLabel(7, reduced: true));
        }
        Strings.Use("es");
        Assert.Equal("Reproducir ahora (7)", PlayerText.PlayNowIn(7));
        Strings.Use("fr");
        Assert.Equal("Lire maintenant (7)", PlayerText.PlayNowIn(7));
        Strings.Use("zh-CN");
        Assert.Equal("立即播放（7）", PlayerText.PlayNowIn(7));
        Strings.Use("zh-TW");
        Assert.Equal("立即播放（7）", PlayerText.PlayNowIn(7));
        Strings.Use("pl");
        Assert.Equal("Odtwórz teraz (7)", PlayerText.PlayNowIn(7));
    }

    [Fact]
    public void Chapters_name_themselves_in_English_or_in_the_language_shown()
    {
        Strings.Use("fr");
        Assert.Equal("Chapitre 2", PlayerText.ChapterTitle(new ChapterMark("00:06:19.212", 0, 1, null), 1));
        Assert.Equal("Chapitre 3 · Le casse", PlayerText.ChapterLine(new ChapterMark("Le casse", 0, 1, null), 2));
        Assert.Equal("Chapitre 3", PlayerText.ChapterLine(new ChapterMark("Chapitre 3", 0, 1, null), 2));
        Assert.Equal("Chapter 3", PlayerText.ChapterLine(new ChapterMark("Chapter 3", 0, 1, null), 2));
    }

    [Fact]
    public void Playback_errors_read_in_French_and_Spanish()
    {
        Strings.Use("fr");
        Assert.Equal("La lecture a échoué (ERROR_CODE_DECODING_FAILED).", SessionText.Failure(Failure.Engine, "ERROR_CODE_DECODING_FAILED: boom"));
        Assert.Equal("Pas de réponse à temps. Vérifiez que le serveur est allumé et que cet appareil est sur son réseau.", SessionText.Unreachable("pas de réponse à temps"));
        Assert.Equal("Impossible de lire cet élément", PlayerPhase.Error("x", canRetry: false).Title);
        Strings.Use("es");
        Assert.Equal("El administrador del servidor detuvo la reproducción.\nNos vemos mañana", SessionText.Stopped(" Nos vemos mañana ", byAdmin: true));
        Assert.Equal("Este servidor es demasiado antiguo para reproducir en esta TV: actualízalo.", Strings.T("player.errors.serverTooOld"));
    }

    [Fact]
    public void The_drive_page_reads_in_French_and_Spanish()
    {
        Strings.Use("fr");
        Assert.Equal("12 Go libres sur 64 Go", Strings.T("storage.space", ("free", "12 Go"), ("total", "64 Go")));
        Assert.Equal("MKV · Reprise à 42:10", Strings.T("storage.resumesAt", ("kind", "MKV"), ("time", PlayerText.Time(2_530_000))));
        Strings.Use("es");
        Assert.Equal("No hay ningún dispositivo USB", Strings.T("storage.noDrive.title"));
        Assert.StartsWith("Esta TV no reproduce este archivo:", SessionText.LocalStuck, StringComparison.Ordinal);
    }
}
