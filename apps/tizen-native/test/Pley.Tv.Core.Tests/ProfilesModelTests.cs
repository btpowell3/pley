using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using Pley.Tv.Core.Api;
using Pley.Tv.Core.Auth;
using Pley.Tv.Core.Net;
using Pley.Tv.Core.Ui;
using Xunit;

namespace Pley.Tv.Core.Tests;

/// <summary>
/// "Who's watching?" and the PIN pad: the Android app's ProfilesViewModelTest, as a TV. Its tiles
/// and what choosing one leads to are the web TV app's too (fixtures/profiles.json).
/// </summary>
public class ProfilesModelTests
{
    const string Server = "http://192.168.1.20:7539";

    sealed class FakeSource : IProfilesSource
    {
        public string? Server { get; set; } = ProfilesModelTests.Server;
        public User? Me { get; set; } = new User { Id = 1, Name = "Anna" };
        public List<HouseholdProfile> SavedList { get; } = new List<HouseholdProfile>();
        public List<HouseholdProfile> Household { get; set; } = HouseholdOf(currentId: 1);
        public bool Switchable { get; set; } = true;
        public List<(long Id, string? Pin)> Switches { get; } = new List<(long, string?)>();
        public List<(long Id, string Pin)> PinChecks { get; } = new List<(long, string)>();
        public Func<long, string?, Exception?> OnSwitch { get; set; } = (_, _) => null;
        /// <summary>The server's answer to a switch, while a test holds it back.</summary>
        public TaskCompletionSource<bool>? Answer { get; set; }
        public Func<long, string, Task<PinCheck>> OnPinCheck { get; set; } = (_, _) => Task.FromResult(PinCheck.Confirmed);

        public IReadOnlyList<HouseholdProfile> Saved() => SavedList;

        public bool CanSwitch() => Switchable;

        public Task<IReadOnlyList<HouseholdProfile>> Load()
        {
            SavedList.Clear();
            SavedList.AddRange(Household);
            return Task.FromResult<IReadOnlyList<HouseholdProfile>>(Household);
        }

        public Task SwitchTo(long id, string? pin)
        {
            Switches.Add((id, pin));
            if (Answer != null) return Answer.Task;
            var e = OnSwitch(id, pin);
            return e == null ? Task.CompletedTask : Task.FromException(e);
        }

        public Task<PinCheck> ConfirmPin(long id, string pin)
        {
            PinChecks.Add((id, pin));
            return OnPinCheck(id, pin);
        }
    }

    /// <summary>Anna (no PIN), Sam (a PIN), Robin (a password, a picture), Kids (locked).</summary>
    static List<HouseholdProfile> HouseholdOf(long currentId) => new List<HouseholdProfile>
    {
        new HouseholdProfile { Id = 1, Name = "Anna", Needs = "none", Current = currentId == 1 },
        new HouseholdProfile { Id = 2, Name = "Sam", Needs = "pin", Current = currentId == 2 },
        new HouseholdProfile { Id = 3, Name = "Robin", Needs = "password", AvatarUrl = "/api/users/3/avatar?v=1", Current = currentId == 3 },
        new HouseholdProfile { Id = 4, Name = "Kids", Needs = "locked", Current = currentId == 4 },
    };

    static TokenException Refusal(string reason, string description) =>
        new TokenException(400, new OAuthError("invalid_grant", description, reason));

    static async Task<(ProfilesModel Model, FakeSource Source)> Profiles(bool gate = false, Action<FakeSource>? setUp = null, bool pin = false)
    {
        var source = new FakeSource();
        setUp?.Invoke(source);
        var model = new ProfilesModel(source, gate, pin);
        await model.Load();
        return (model, source);
    }

    static async Task Type(ProfilesModel model, string digits)
    {
        foreach (var d in digits) model.Digit(d - '0');
        await Task.CompletedTask;
    }

    static ProfilesStep.Pin Pad(ProfilesModel model) => Assert.IsType<ProfilesStep.Pin>(model.State.Value.Step);

    [Fact]
    public async Task The_saved_household_shows_first_then_the_servers_with_focus_on_the_one_in_use()
    {
        var shown = new List<int>();
        var source = new FakeSource();
        source.SavedList.Add(new HouseholdProfile { Id = 1, Name = "Anna", Needs = "none", Current = true });
        var model = new ProfilesModel(source, gate: false);
        model.State.Changed += s => shown.Add(s.Profiles.Count);
        await model.Load();
        Assert.Contains(1, shown);
        var state = model.State.Value;
        Assert.Equal(new[] { "Anna", "Sam", "Robin", "Kids" }, state.Profiles.Select(p => p.Name));
        Assert.Equal(1L, state.Focus);
        Assert.True(state.Profiles[0].Current);
        Assert.True(state.Profiles[1].Locked);
        Assert.Equal(Server + "/api/users/3/avatar?v=1", state.Profiles[2].AvatarUrl);
        Assert.Equal(4, source.SavedList.Count);
    }

    [Fact]
    public async Task A_profile_without_a_PIN_switches_at_once()
    {
        var (model, source) = await Profiles(setUp: s =>
        {
            s.Household = HouseholdOf(currentId: 2);
            s.Me = new User { Id = 2, Name = "Sam", HasPin = true };
        });
        var done = false;
        model.Done += () => done = true;
        await model.Pick(1);
        Assert.Equal(new[] { (1L, (string?)null) }, source.Switches);
        Assert.True(done);
    }

    [Fact]
    public async Task A_PIN_profile_takes_four_to_eight_digits_then_OK()
    {
        var (model, source) = await Profiles();
        var done = false;
        model.Done += () => done = true;
        await model.Pick(2);
        Assert.Equal("Sam", Pad(model).Profile.Name);
        await Type(model, "123");
        await model.Submit();
        // Three digits: OK does nothing.
        Assert.Empty(source.Switches);
        await Type(model, "456789");
        Assert.Equal(8, Pad(model).Digits);
        for (var i = 0; i < 4; i++) model.Delete();
        Assert.Equal(4, Pad(model).Digits);
        await model.Submit();
        Assert.Equal(new[] { (2L, (string?)"1234") }, source.Switches);
        Assert.True(done);
    }

    [Fact]
    public async Task A_wrong_PIN_clears_the_dots_shows_the_sentence_and_is_never_retried()
    {
        var (model, source) = await Profiles(setUp: s => s.OnSwitch = (_, _) => Refusal("wrong_pin", "wrong PIN"));
        await model.Pick(2);
        await Type(model, "9999");
        await model.Submit();
        var pad = Pad(model);
        Assert.Equal("Wrong PIN.", pad.Error);
        Assert.Equal(0, pad.Digits);
        Assert.Equal(1, pad.Shakes);
        Assert.False(pad.LockedOut);
        Assert.Single(source.Switches);
        // The next OK sends once more.
        await Type(model, "1234");
        await model.Submit();
        Assert.Equal(2, source.Switches.Count);
        Assert.Equal(2, Pad(model).Shakes);
    }

    [Fact]
    public async Task Throttled_shows_the_servers_wait()
    {
        var (model, _) = await Profiles(setUp: s => s.OnSwitch = (_, _) => Refusal("throttled", "too many tries: try again in 5 minutes"));
        await model.Pick(2);
        await Type(model, "1234");
        await model.Submit();
        Assert.Equal("Too many tries: try again in 5 minutes.", Pad(model).Error);
    }

    [Fact]
    public async Task A_locked_PIN_dims_the_pad()
    {
        var (model, _) = await Profiles(setUp: s => s.OnSwitch = (_, _) => Refusal("pin_locked", "locked"));
        await model.Pick(2);
        await Type(model, "1234");
        await model.Submit();
        var pad = Pad(model);
        Assert.True(pad.LockedOut);
        Assert.StartsWith("This profile's PIN is locked", pad.Error);
        // The keys do nothing now.
        await Type(model, "1234");
        Assert.Equal(0, Pad(model).Digits);
        model.BackToPick();
        Assert.IsType<ProfilesStep.Pick>(model.State.Value.Step);
    }

    [Fact]
    public async Task Back_goes_to_the_picker_then_to_what_is_under_it()
    {
        var (model, _) = await Profiles();
        await model.Pick(2);
        await Type(model, "12");
        Assert.True(model.Back());
        Assert.IsType<ProfilesStep.Pick>(model.State.Value.Step);
        // On the picker it isn't taken: the page Switch profile was opened from, or leaving the app.
        Assert.False(model.Back());
        await model.Pick(3);
        Assert.True(model.Back());
        Assert.False(model.Back());
    }

    [Fact]
    public async Task Back_waits_while_a_switch_is_under_way()
    {
        var (model, source) = await Profiles();
        var done = 0;
        model.Done += () => done++;
        // From the picker, the pages under it are still the profile's before.
        source.Answer = new TaskCompletionSource<bool>();
        source.Household = HouseholdOf(currentId: 2);
        source.Me = new User { Id = 2, Name = "Sam", HasPin = true };
        await model.Reload();
        var switching = model.Pick(1);
        Assert.True(model.Back());
        Assert.Equal(1, model.State.Value.Busy);
        source.Answer.SetResult(true);
        await switching;
        Assert.Equal(1, done);

        // From the pad, which stays.
        (model, source) = await Profiles(setUp: s => s.Answer = new TaskCompletionSource<bool>());
        await model.Pick(2);
        await Type(model, "1234");
        switching = model.Submit();
        Assert.True(model.Back());
        Assert.True(Pad(model).Busy);
        source.Answer!.SetException(Refusal("wrong_pin", "wrong"));
        await switching;
        Assert.True(model.Back());
        Assert.IsType<ProfilesStep.Pick>(model.State.Value.Step);
    }

    [Fact]
    public async Task Back_waits_while_the_PIN_of_the_profile_in_use_is_checked()
    {
        var answer = new TaskCompletionSource<PinCheck>();
        var (model, _) = await Profiles(gate: true, setUp: s =>
        {
            s.Me = new User { Id = 1, Name = "Anna", HasPin = true };
            s.OnPinCheck = (_, _) => answer.Task;
        });
        await model.Pick(1);
        await Type(model, "1234");
        var checking = model.Submit();
        Assert.True(model.Back());
        Assert.True(Pad(model).Busy);
        answer.SetResult(PinCheck.Confirmed);
        await checking;
    }

    [Fact]
    public async Task A_password_profile_is_approved_on_a_phone()
    {
        var (model, source) = await Profiles();
        await model.Pick(3);
        Assert.Equal("Robin", Assert.IsType<ProfilesStep.Approve>(model.State.Value.Step).Profile.Name);
        Assert.Empty(source.Switches);
    }

    [Fact]
    public async Task The_server_sending_to_the_browser_means_the_password_way()
    {
        var (model, _) = await Profiles(setUp: s =>
        {
            s.Household = HouseholdOf(1).Select(p => p.Id == 3 ? p with { Needs = "none" } : p).ToList();
            s.OnSwitch = (_, _) => Refusal("browser", "this profile needs its password: sign in again");
        });
        await model.Pick(3);
        Assert.IsType<ProfilesStep.Approve>(model.State.Value.Step);
    }

    [Fact]
    public async Task A_locked_profile_says_why()
    {
        var (model, _) = await Profiles();
        await model.Pick(4);
        var pad = Pad(model);
        Assert.True(pad.LockedOut);
        Assert.Equal("This profile can't be used from the app.", pad.Error);
    }

    [Fact]
    public async Task A_TV_starting_as_a_PIN_profile_asks_its_PIN()
    {
        var (model, source) = await Profiles(gate: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        var done = false;
        model.Done += () => done = true;
        await model.Pick(1);
        Assert.True(Pad(model).Confirm);
        source.OnPinCheck = (_, _) => Task.FromException<PinCheck>(Refusal("wrong_pin", "wrong PIN"));
        await Type(model, "0000");
        await model.Submit();
        Assert.Equal("Wrong PIN.", Pad(model).Error);
        source.OnPinCheck = (_, _) => Task.FromResult(PinCheck.Confirmed);
        await Type(model, "1234");
        await model.Submit();
        Assert.Equal(new[] { (1L, "0000"), (1L, "1234") }, source.PinChecks);
        Assert.True(done);
        Assert.Empty(source.Switches);
    }

    [Fact]
    public async Task A_server_out_of_reach_is_no_wrong_PIN()
    {
        var (model, source) = await Profiles(gate: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        await model.Pick(1);
        source.OnPinCheck = (_, _) => Task.FromException<PinCheck>(new NetworkException(NetworkFailure.NoAnswerInTime));
        await Type(model, "1234");
        await model.Submit();
        var pad = Pad(model);
        Assert.Equal("Can't reach your server: no answer in time.", pad.Error);
        Assert.Equal(0, pad.Shakes);
        Assert.False(pad.LockedOut);
    }

    [Fact]
    public async Task A_PIN_check_that_goes_wrong_says_so_and_Back_works_again()
    {
        var (model, source) = await Profiles(gate: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        await model.Pick(1);
        source.OnPinCheck = (_, _) => Task.FromException<PinCheck>(new AuthException("The server's answer can't be read."));
        await Type(model, "1234");
        await model.Submit();
        var pad = Pad(model);
        Assert.False(pad.Busy);
        Assert.Equal("The server's answer can't be read.", pad.Error);
        Assert.True(model.Back());
        Assert.IsType<ProfilesStep.Pick>(model.State.Value.Step);
    }

    [Fact]
    public async Task Servers_that_cant_check_the_PIN_let_it_through()
    {
        var (model, _) = await Profiles(gate: true, setUp: s =>
        {
            s.Me = new User { Id = 1, Name = "Anna", HasPin = true };
            s.OnPinCheck = (_, _) => Task.FromResult(PinCheck.Unsupported);
        });
        var done = false;
        model.Done += () => done = true;
        await model.Pick(1);
        await Type(model, "1234");
        await model.Submit();
        Assert.True(done);
    }

    [Fact]
    public async Task A_TV_starting_as_a_PIN_profile_with_Always_start_as_opens_on_its_pad()
    {
        var shown = new List<ProfilesStep>();
        var source = new FakeSource { Me = new User { Id = 1, Name = "Anna", HasPin = true } };
        source.SavedList.AddRange(HouseholdOf(currentId: 1));
        var model = new ProfilesModel(source, gate: true, pin: true);
        model.State.Changed += s => shown.Add(s.Step);
        var done = false;
        model.Done += () => done = true;
        await model.Load();
        // From what was saved, before the server answers; once.
        var pad = Pad(model);
        Assert.Equal((1L, true), (pad.Profile.Id, pad.Confirm));
        Assert.Single(shown.OfType<ProfilesStep.Pin>().Select(p => p.Profile.Id).Distinct());
        // Back shows the profiles, and the list loading again leaves them.
        model.BackToPick();
        await model.Reload();
        Assert.IsType<ProfilesStep.Pick>(model.State.Value.Step);
        await model.Pick(1);
        await Type(model, "1234");
        await model.Submit();
        Assert.Equal(new[] { (1L, "1234") }, source.PinChecks);
        Assert.True(done);
    }

    [Fact]
    public async Task Its_pad_comes_first_only_at_a_start_and_for_a_profile_with_a_PIN()
    {
        var (noPin, _) = await Profiles(gate: true, pin: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna" });
        Assert.IsType<ProfilesStep.Pick>(noPin.State.Value.Step);
        var (answered, _) = await Profiles(gate: false, pin: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        Assert.IsType<ProfilesStep.Pick>(answered.State.Value.Step);
        var (asked, _) = await Profiles(gate: true, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        Assert.IsType<ProfilesStep.Pick>(asked.State.Value.Step);
    }

    [Fact]
    public async Task The_profile_in_use_continues_without_a_PIN_outside_the_cold_start()
    {
        var (model, source) = await Profiles(gate: false, setUp: s => s.Me = new User { Id = 1, Name = "Anna", HasPin = true });
        var done = false;
        model.Done += () => done = true;
        await model.Pick(1);
        Assert.True(done);
        Assert.Empty(source.PinChecks);
    }

    public static IEnumerable<object[]> TileCases => Indexes("tiles");
    public static IEnumerable<object[]> ChoiceCases => Indexes("choice");

    static IEnumerable<object[]> Indexes(string rule) =>
        Enumerable.Range(0, Fixtures.Load("profiles").GetProperty(rule).GetArrayLength()).Select(i => new object[] { i });

    /// <summary>A case of fixtures/profiles.json: its household and who the app is.</summary>
    static (JsonElement In, Action<FakeSource> SetUp) FixtureCase(string rule, int i)
    {
        var input = Fixtures.Load("profiles").GetProperty(rule)[i].GetProperty("in");
        return (input, s =>
        {
            s.Household = input.GetProperty("household").EnumerateArray().Select(p => new HouseholdProfile
            {
                Id = p.GetProperty("id").GetInt64(),
                Name = p.GetProperty("name").GetString()!,
                Current = p.GetProperty("current").GetBoolean(),
                Needs = p.GetProperty("needs").GetString()!,
            }).ToList();
            var me = input.GetProperty("me");
            s.Me = me.ValueKind == JsonValueKind.Null ? null : new User { Id = me.GetProperty("id").GetInt64(), HasPin = me.GetProperty("has_pin").GetBoolean() };
        });
    }

    static string Expected(string rule, int i) => Fixtures.Normalize(Fixtures.Load("profiles").GetProperty(rule)[i].GetProperty("out").GetRawText());

    [Theory, MemberData(nameof(TileCases))]
    public async Task Tiles_are_the_web_TV_apps(int i)
    {
        var (_, setUp) = FixtureCase("tiles", i);
        var (model, _) = await Profiles(setUp: setUp);
        var tiles = model.State.Value.Profiles.Select(t => new Dictionary<string, object> { ["id"] = t.Id, ["current"] = t.Current, ["needs"] = t.Needs });
        Assert.Equal(Expected("tiles", i), Fixtures.Json(tiles));
    }

    [Theory, MemberData(nameof(ChoiceCases))]
    public async Task Choosing_a_profile_is_the_web_TV_apps(int i)
    {
        var (input, setUp) = FixtureCase("choice", i);
        var (model, source) = await Profiles(gate: input.GetProperty("gate").GetBoolean(), setUp: setUp);
        var done = false;
        model.Done += () => done = true;
        await model.Pick(input.GetProperty("picked").GetInt64());
        var choice = model.State.Value.Step switch
        {
            ProfilesStep.Pin { Confirm: true } => "confirm",
            ProfilesStep.Pin { LockedOut: true } => "locked",
            ProfilesStep.Pin => "pin",
            ProfilesStep.Approve => "approve",
            _ when source.Switches.Count > 0 => "switch",
            _ when done => "done",
            _ => "nothing",
        };
        Assert.Equal(Expected("choice", i), Fixtures.Json(choice));
    }

    public static IEnumerable<object[]> StartCases => Indexes("start");

    [Theory, MemberData(nameof(StartCases))]
    public void The_first_screen_is_the_web_TV_apps(int i)
    {
        var input = Fixtures.Load("profiles").GetProperty("start")[i].GetProperty("in");
        var me = input.GetProperty("me");
        var always = input.GetProperty("alwaysStartAs");
        var page = AppState.StartOf(
            input.GetProperty("server").ValueKind != JsonValueKind.Null,
            input.GetProperty("signedIn").GetBoolean(),
            input.GetProperty("household").GetInt32(),
            always.ValueKind == JsonValueKind.Null ? null : always.GetInt64(),
            me.ValueKind == JsonValueKind.Null ? null : new User { Id = me.GetProperty("id").GetInt64(), HasPin = me.GetProperty("has_pin").GetBoolean() });
        Assert.Equal(Expected("start", i), Fixtures.Json(page.ToString().ToLowerInvariant()));
    }

    public static IEnumerable<object[]> RefusalCases => Indexes("refusal");

    [Theory, MemberData(nameof(RefusalCases))]
    public async Task A_refusal_leads_where_the_web_TV_apps_does(int i)
    {
        var input = Fixtures.Load("profiles").GetProperty("refusal")[i].GetProperty("in");
        var where = input.GetProperty("where").GetString();
        var o = input.GetProperty("oauth");
        string? Text(string name) => o.GetProperty(name).ValueKind == JsonValueKind.Null ? null : o.GetProperty(name).GetString();
        var refusal = new TokenException(400, new OAuthError(Text("error")!, Text("description"), Text("reason")));
        // Anna (current, a PIN) and Sam (a PIN, or nothing when the list was made, for "pick").
        var (model, source) = await Profiles(gate: where == "confirm", setUp: s =>
        {
            s.Me = new User { Id = 1, Name = "Anna", HasPin = true };
            s.Household = new List<HouseholdProfile>
            {
                new HouseholdProfile { Id = 1, Name = "Anna", Needs = "none", Current = true },
                new HouseholdProfile { Id = 2, Name = "Sam", Needs = where == "pick" ? "none" : "pin" },
            };
            s.OnSwitch = (_, _) => refusal;
            // As AppProfilesSource.ConfirmPin reads the server's answer.
            s.OnPinCheck = (_, _) => refusal.OAuth is { Error: "invalid_request", Reason: null }
                ? Task.FromResult(PinCheck.Unsupported)
                : Task.FromException<PinCheck>(refusal);
        });
        var done = false;
        model.Done += () => done = true;
        await model.Pick(where == "confirm" ? 1 : 2);
        if (where != "pick")
        {
            await Type(model, "1234");
            await model.Submit();
        }
        var state = model.State.Value;
        var outcome = state.Step switch
        {
            _ when done => new { step = "done", message = (string?)null, locked = false, shake = false },
            ProfilesStep.Pin pad => new { step = "pad", message = pad.Error, locked = pad.LockedOut, shake = pad.Shakes > 0 },
            ProfilesStep.Approve => new { step = "approve", message = (string?)null, locked = false, shake = false },
            _ => new { step = "pick", message = state.Error, locked = false, shake = false },
        };
        Assert.Equal(Expected("refusal", i), Fixtures.Json(outcome));
    }

    [Fact]
    public async Task Without_the_profiles_scope_it_offers_signing_in_as_another()
    {
        var (model, _) = await Profiles(setUp: s => s.Switchable = false);
        Assert.False(model.State.Value.CanSwitch);
        model.SignInAgain();
        Assert.Equal(0, Assert.IsType<ProfilesStep.Approve>(model.State.Value.Step).Profile.Id);
    }

    [Fact]
    public void PIN_entry_keeps_four_to_eight_digits()
    {
        var entry = new PinEntry();
        for (var i = 0; i < 3; i++) Assert.True(entry.Add(i));
        Assert.False(entry.Complete);
        for (var i = 0; i < 5; i++) Assert.True(entry.Add(i));
        Assert.False(entry.Add(9));
        Assert.False(entry.Add(10));
        Assert.Equal("01201234", entry.Take());
        Assert.Equal(0, entry.Length);
        Assert.Equal("PinEntry(0 digits)", entry.ToString());
    }
}
