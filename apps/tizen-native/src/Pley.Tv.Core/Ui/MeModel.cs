using System;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Auth;

namespace Pley.Tv.Core.Ui;

/// <summary>Who the app acts as, as the Me page shows it (GET /api/auth/me).</summary>
/// <param name="AvatarUrl">The picture's full address; null without one.</param>
/// <param name="AvatarColor">"#38bdf8", the circle behind the initial.</param>
/// <param name="Managed">A managed profile (no password, reached by switching from a home member).</param>
/// <param name="CanSwitch">The sign-in may switch profiles (the "profiles" scope).</param>
/// <param name="Server">The server's address, "http://192.168.1.20:7539".</param>
public sealed record MeProfile(long Id, string Name, string? AvatarUrl, string? AvatarColor, bool Managed, bool CanSwitch, string Server)
{
    /// <summary>The line under the name: "Managed profile · 192.168.1.20:7539"; an account needs no word for what it is.</summary>
    public string Line => string.Join(" · ", new[] { Managed ? SettingsText.RoleManaged : null, SettingsText.HostPort(Server) }.Where(s => s != null));
}

/// <summary>The profile's audio and subtitle defaults; the mode is "off", "forced", "foreign" or "always".</summary>
public sealed record TrackDefaults(string? AudioLanguage, string? SubtitleLanguage, string SubtitleMode);

/// <summary>The profile's track defaults and whether this app may change them.</summary>
/// <param name="Editable">False: shown read-only, to change on the web (an older server, or no "play" scope).</param>
public sealed record TrackDefaultsState(TrackDefaults Defaults, bool Editable, bool Saving = false)
{
    /// <summary>Subtitles that need a language to read: "When the audio is in another language" and "Always".</summary>
    public bool ReadsSubtitles => Defaults.SubtitleMode is "foreign" or "always";
}

/// <summary>The language the profile chose for Pley, and whether this app may change it.</summary>
/// <param name="Code">"en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja" or "ko"; null: Automatic.</param>
/// <param name="Editable">False: shown read-only, to change on the web (no "play" scope).</param>
/// <param name="OnDevice">
/// The server keeps no account's language (a Pley from before languages): the row is this TV's, as
/// the globe picks it, and <paramref name="Code"/> is the one picked there.
/// </param>
public sealed record LanguageState(string? Code, bool Editable, bool Saving = false, bool OnDevice = false);

public sealed record MeState(MeProfile? Profile = null, TrackDefaultsState? TrackDefaults = null, bool SigningOut = false, LanguageState? Language = null);

/// <summary>Which track default a change was of.</summary>
public enum TrackField
{
    AudioLanguage,
    SubtitleMode,
    SubtitleLanguage,
}

/// <summary>What the Me page tells its screen once.</summary>
public abstract record MeEvent
{
    /// <summary>"Saved".</summary>
    public sealed record Saved(TrackField Field) : MeEvent;

    /// <summary>The server doesn't let the app change track defaults: they show read-only now.</summary>
    public sealed record ReadOnly : MeEvent;

    /// <summary>The profile's language was saved: "Saved", which shows unless the app changes to the language and is drawn again.</summary>
    public sealed record LanguageSaved : MeEvent;

    public sealed record Failed(Exception Error) : MeEvent;

    /// <summary>Signed out of <paramref name="Server"/>: back to signing in to it (its link page), or choosing one.</summary>
    public sealed record SignedOut(string? Server) : MeEvent;
}

/// <summary>What the Me page reads and changes: the app's state, or a fake in tests.</summary>
public interface IMeSource
{
    /// <summary>The server signed in to.</summary>
    string? Server { get; }

    /// <summary>Who is watching; null until known.</summary>
    Signal<User?> Me { get; }

    /// <summary>PUT /api/me/track-defaults: the profile as the server has it after.</summary>
    Task<User> SaveTrackDefaults(TrackDefaults defaults);

    /// <summary>PUT /api/me/language ("en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja", "ko", or null for the server's): the profile as the server has it after.</summary>
    Task<User> SaveLanguage(string? language);

    /// <summary>The server keeps an account's language; false for a Pley from before languages (<see cref="AppState.KeepsLanguage"/>).</summary>
    bool KeepsLanguage { get; }

    /// <summary>The server answered a choice of language 404 (or 405): it keeps none (<see cref="AppState.LanguageRouteMissing"/>).</summary>
    void LanguageRouteMissing();

    /// <summary>The language picked on this TV, as the globe picks it; null: Automatic, the TV's own.</summary>
    string? DeviceLanguage { get; }

    /// <summary>Picks this TV's language, kept on the TV, as the globe does (<see cref="AppState.ChooseDeviceLanguage"/>).</summary>
    void ChooseDeviceLanguage(string? language);

    /// <summary>The track defaults changed: item details kept name the tracks they started with before.</summary>
    void TracksChanged();

    /// <summary>Ends the sign-in on the server (what plays ends first, the music too) and forgets what was saved from it.</summary>
    Task SignOut();
}

/// <summary>
/// The Me page, Settings' Profile (the Android app's MeViewModel): who is signed in, the
/// profile's audio and subtitle defaults (PUT /api/me/track-defaults), its language (PUT
/// /api/me/language; on a Pley from before languages, this TV's), and signing out, which ends
/// the sign-in on the server, deletes what was saved from it and stops the music. Profiles are
/// switched on "Who's watching?" (<see cref="ProfilesModel"/>).
/// </summary>
public sealed class MeModel : IDisposable
{
    readonly IMeSource source;
    readonly IScheduler scheduler;
    readonly IDisposable watch;
    bool readOnly, saving, signingOut, gone, languageReadOnly, savingLanguage;

    public MeModel(IMeSource source, IScheduler scheduler)
    {
        this.source = source;
        this.scheduler = scheduler;
        watch = source.Me.Watch(_ => Compute());
    }

    public Signal<MeState> State { get; } = new Signal<MeState>(new MeState());

    public event Action<MeEvent>? Told;

    public void SetAudioLanguage(string? code) => Save(TrackField.AudioLanguage, d => d with { AudioLanguage = code });

    /// <summary>"off", "forced", "foreign" or "always".</summary>
    public void SetSubtitleMode(string mode) => Save(TrackField.SubtitleMode, d => d with { SubtitleMode = mode });

    public void SetSubtitleLanguage(string? code) => Save(TrackField.SubtitleLanguage, d => d with { SubtitleLanguage = code });

    /// <summary>
    /// The profile's language ("en", "fr", "es", "de", "pl", "tr", "zh-CN", "zh-TW", "ja" or "ko"; null: the server's), on all its devices. The
    /// profile the server answers is the app's from then on, so the app shows the language once
    /// the server has it: a refusal leaves everything as it was. A Pley from before languages
    /// keeps none (its GET /api/server names none, and the route answers 404 or 405): there the
    /// choice is this TV's, as the globe picks it, and shows at once. One change at a time, as on
    /// Android: while a choice is on its way, the row takes no other, even once it is the TV's.
    /// </summary>
    public void SetLanguage(string? code)
    {
        var current = State.Value.Language;
        if (current == null || !current.Editable || current.Saving || current.Code == code) return;
        if (current.OnDevice)
        {
            source.ChooseDeviceLanguage(code);
            Compute();
            return;
        }
        var who = source.Me.Value?.Id;
        var server = source.Server;
        savingLanguage = true;
        Compute();
        Plays.When(scheduler, () => source.SaveLanguage(code), me =>
        {
            savingLanguage = false;
            // Another profile since: the answer was the one before's.
            if (source.Me.Value is { } now && now.Id == who) source.Me.Value = me.Id > 0 ? me : now with { Language = code };
            Compute();
            Told?.Invoke(new MeEvent.LanguageSaved());
        }, e =>
        {
            savingLanguage = false;
            if (e is ApiException { Status: 404 or 405 })
            {
                // No route for it, a Pley from before languages: the choice is this TV's, with no word.
                // Another server since: the answer was the one before's.
                if (source.Server == server)
                {
                    source.LanguageRouteMissing();
                    source.ChooseDeviceLanguage(code);
                }
                Compute();
                return;
            }
            if (e is ApiException { Status: 403 })
            {
                languageReadOnly = true;
                Compute();
                Told?.Invoke(new MeEvent.ReadOnly());
                return;
            }
            Compute();
            Told?.Invoke(new MeEvent.Failed(e));
        });
    }

    /// <summary>Signs out of the server: the music stops, the sign-in ends there, what was saved from it goes.</summary>
    public void SignOut()
    {
        if (signingOut) return;
        signingOut = true;
        Compute();
        var server = source.Server;
        Plays.When(scheduler, source.SignOut, () =>
        {
            signingOut = false;
            Compute();
            Told?.Invoke(new MeEvent.SignedOut(server));
        }, e =>
        {
            signingOut = false;
            Compute();
            Told?.Invoke(new MeEvent.Failed(e));
        });
    }

    public void Dispose()
    {
        gone = true;
        watch.Dispose();
    }

    void Save(TrackField field, Func<TrackDefaults, TrackDefaults> change)
    {
        var current = State.Value.TrackDefaults;
        if (current == null || !current.Editable || saving) return;
        var next = change(current.Defaults);
        if (next == current.Defaults) return;
        var before = source.Me.Value;
        saving = true;
        // At once on screen; put back if the server refuses.
        if (before != null) source.Me.Value = before with { AudioLanguage = next.AudioLanguage, SubtitleLanguage = next.SubtitleLanguage, SubtitleMode = next.SubtitleMode };
        Compute();
        Plays.When(scheduler, () => source.SaveTrackDefaults(next), me =>
        {
            saving = false;
            if (!gone && me.Id > 0) source.Me.Value = me;
            source.TracksChanged();
            Compute();
            Told?.Invoke(new MeEvent.Saved(field));
        }, e =>
        {
            saving = false;
            source.Me.Value = before;
            if (e is ApiException { Status: 403 or 404 or 405 })
            {
                readOnly = true;
                Compute();
                Told?.Invoke(new MeEvent.ReadOnly());
                return;
            }
            Compute();
            Told?.Invoke(new MeEvent.Failed(e));
        });
    }

    void Compute()
    {
        if (gone) return;
        var me = source.Me.Value;
        var server = (source.Server ?? "").TrimEnd('/');
        var scopes = (me?.Scope ?? "").Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
        // On a server that keeps no account's language, the TV's: a choice needs nothing of the server. One
        // still on its way to it keeps the row busy, as its 404 makes that choice the TV's.
        var language = me == null ? null
            : !source.KeepsLanguage ? new LanguageState(source.DeviceLanguage, true, savingLanguage, OnDevice: true)
            : new LanguageState(Languages.Supported(me.Language), !languageReadOnly && MayChange(scopes), savingLanguage);
        State.Value = new MeState(
            me == null ? null : new MeProfile(
                me.Id,
                me.Name,
                string.IsNullOrEmpty(me.AvatarUrl) ? null : Artwork.Absolute(me.AvatarUrl!, server),
                me.AvatarColor,
                me.Managed == true,
                scopes.Contains("profiles"),
                server),
            me == null ? null : new TrackDefaultsState(new TrackDefaults(me.AudioLanguage, me.SubtitleLanguage, me.SubtitleMode), !readOnly && MayChange(scopes), saving),
            signingOut,
            language);
    }

    /// <summary>Changing track defaults and the language needs the "play" scope; a sign-in whose scopes aren't known may try.</summary>
    static bool MayChange(string[] scopes) => scopes.Length == 0 || scopes.Contains("play");
}

/// <summary>The Me page's source in the app: <see cref="AppState"/> and its API.</summary>
public sealed class AppMeSource : IMeSource
{
    readonly AppState app;

    public AppMeSource(AppState app) => this.app = app;

    public string? Server => app.Server.Value;

    public Signal<User?> Me => app.Me;

    public async Task<User> SaveTrackDefaults(TrackDefaults defaults)
    {
        var api = app.Api.Value ?? throw new SignedOutException();
        // The profile as the server has it now; an answer without one keeps the change made here.
        return Profile(await api.SetTrackDefaults(defaults.AudioLanguage, defaults.SubtitleLanguage, defaults.SubtitleMode));
    }

    public async Task<User> SaveLanguage(string? language)
    {
        var api = app.Api.Value ?? throw new SignedOutException();
        return Profile(await api.SetLanguage(language));
    }

    public bool KeepsLanguage => app.KeepsLanguage;

    public void LanguageRouteMissing() => app.LanguageRouteMissing();

    public string? DeviceLanguage => app.DeviceLanguage;

    public void ChooseDeviceLanguage(string? language) => app.ChooseDeviceLanguage(language);

    /// <summary>The profile a change answers; an answer without one (Id 0) keeps the change made here.</summary>
    static User Profile(JsonElement? answer)
    {
        try
        {
            return answer is { ValueKind: JsonValueKind.Object } o ? JsonSerializer.Deserialize<User>(o.GetRawText(), ApiJson.Options) ?? new User() : new User();
        }
        catch (JsonException)
        {
            return new User();
        }
    }

    public void TracksChanged() => app.TracksChanged(null);

    public Task SignOut() => app.SignOutNow();
}
