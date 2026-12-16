import { signal } from "@preact/signals";
import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../../src/api/client";
import type { PlaybackController, PlayerClock, PlayerState, TrackChoice } from "../../src/player/controller";
import type { AppState } from "../../src/state";
import { NOTHING_SHOWN } from "../../src/subs/presenter";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import type { Key } from "../../src/ui/keys";
import { forgetSubtitleSearch } from "../../src/ui/player/panels";
import { PlayerView } from "../../src/ui/player/player";
import { AppContext } from "../../src/ui/screens/common";

/**
 * The control row's names: a button's shows under it while it has focus, but
 * Previous, Play/Pause and Next have none to show: their icons say what they
 * are. Every button is still named for a screen reader.
 */

let root: HTMLElement | null = null;
let detach: (() => void) | null = null;

const EPISODE: PlayerState = {
  phase: { kind: "playing" },
  itemId: 70,
  title: "Show",
  subtitle: "S1 E1",
  audio: [],
  subtitles: [],
  quality: "Original",
  qualities: [],
  method: "Direct play",
  methodKind: "direct",
  note: null,
  canPlayOriginal: false,
  suggestLowerQuality: false,
  skipLabel: null,
  skipAlone: false,
  markers: [],
  chapters: [],
  trickplay: null,
  upNext: null,
  details: null,
  notice: null,
  remoteNotice: null,
  remoteNoticeId: 0,
  pausedByRemote: false,
  subtitleOffsetMs: 0,
  subtitleSync: false,
  subtitleStyled: false,
  subtitleSearch: true,
  speed: 1,
  speeds: [],
  stoppedByServer: false,
  reconnecting: false,
  firstFrameMs: null,
  stalls: 0,
  switching: false,
};

function show(over: Partial<PlayerState> = {}) {
  document.body.innerHTML = "";
  root = document.createElement("div");
  document.body.appendChild(root);
  const focus = new FocusManager();
  focus.setPage(root);
  const input = new Input(focus);
  detach = input.attach(document);
  const ui = {
    focus,
    input,
    nav: { pop: () => true },
    images: { url: (u: string) => u, load: () => () => undefined },
    scale: 1,
    reducedMotion: false,
    claim: () => undefined,
  } as unknown as Ui;
  const app = {
    me: signal(null),
    settings: signal({ playbackDetails: false }),
    platform: { keepAwake: () => undefined, clock24: () => true },
    clock24: () => true,
  } as unknown as AppState;
  const state = signal<PlayerState>({ ...EPISODE, ...over });
  let refuse: (e: Error) => void = () => undefined;
  const controller = {
    state,
    clock: signal<PlayerClock>({ positionMs: 90_000, durationMs: 2_700_000, bufferedMs: 0 }),
    subs: signal(NOTHING_SHOWN),
    engine: null,
    wantsToPlay: true,
    livePositionMs: () => 90_000,
    close: () => undefined,
    findSubtitles: () => new Promise((_, reject) => (refuse = reject)),
  } as unknown as PlaybackController;
  act(() =>
    render(
      <AppContext.Provider value={app}>
        <UiContext.Provider value={ui}>
          <PlayerView controller={controller} host={{ current: null }} queued={false} />
        </UiContext.Provider>
      </AppContext.Provider>,
      root!,
    ),
  );
  act(() => void vi.advanceTimersByTime(1));
  return { state, focus, input, refuse: (e: Error) => refuse(e) };
}

/** The name drawn under the row's button `fid`, or null when it has none. */
function nameUnder(fid: string): string | null {
  const button = root!.querySelector(`.pbtn[data-fid="${fid}"]`);
  expect(button, fid).not.toBeNull();
  return button!.parentElement!.querySelector(".pbtn-label")?.textContent ?? null;
}

beforeEach(() => {
  forgetSubtitleSearch();
  vi.useFakeTimers();
});
afterEach(() => {
  detach?.();
  detach = null;
  if (root) act(() => render(null, root!));
  root = null;
  vi.useRealTimers();
});

describe("The control row's names", () => {
  it("leaves Previous, Play/Pause and Next without one, and names the others", () => {
    show();
    expect(["previous", "playpause", "next"].map(nameUnder)).toEqual([null, null, null]);
    expect(["subtitles", "info"].map(nameUnder)).toEqual(["Subtitles", "Info"]);
  });

  it("still names Previous, Play/Pause and Next for a screen reader", () => {
    show();
    const heard = (fid: string) => root!.querySelector(`.pbtn[data-fid="${fid}"]`)!.getAttribute("aria-label");
    expect(["previous", "playpause", "next"].map(heard)).toEqual(["Previous", "Pause", "Next"]);
  });
});

describe("The Subtitles button", () => {
  const ENGLISH: TrackChoice[] = [
    { index: null, label: "Off", selected: true, burnIn: false },
    { index: 2, label: "English", selected: false, burnIn: false },
  ];
  const there = () => !!root!.querySelector('.pbtn[data-fid="subtitles"]');
  /** Time for focus to move, and effects to run. */
  const pass = () => act(() => void vi.advanceTimersByTime(50));

  it("is there without subtitles only where some can be found", () => {
    show({ subtitleSearch: true });
    expect(there()).toBe(true);
    show({ subtitleSearch: false });
    expect(there()).toBe(false);
    // An older server doesn't say: its search does.
    show({ subtitleSearch: null });
    expect(there()).toBe(true);
  });

  it("is there for a title's own subtitles whatever the server can search", () => {
    show({ subtitleSearch: false, subtitles: ENGLISH });
    expect(there()).toBe(true);
  });

  /** The controls up, focus on the Subtitles button. */
  function onSubtitles(over: Partial<PlayerState>) {
    const t = show(over);
    const press = (key: Key) => {
      act(() => t.input.dispatch(key, "down", false));
      act(() => t.input.dispatch(key, "up", false));
      pass();
    };
    press("up");
    act(() => void t.focus.focus(root!.querySelector<HTMLElement>('[data-fid="subtitles"]')!));
    pass();
    return { ...t, press, focused: () => t.focus.current?.getAttribute("data-fid") };
  }

  it("leaves focus to the scrubber when it goes", () => {
    const t = onSubtitles({ subtitleSearch: true });
    expect(t.focused()).toBe("subtitles");
    act(() => void (t.state.value = { ...t.state.value, subtitleSearch: false }));
    pass();
    expect([there(), t.focused()]).toEqual([false, "scrubber"]);
  });

  it("closes its panel when it goes, focus on the scrubber", () => {
    const t = onSubtitles({ subtitleSearch: true });
    t.press("ok");
    expect(root!.querySelector('[data-fid="find-subtitles"]')).not.toBeNull();
    act(() => void (t.state.value = { ...t.state.value, subtitleSearch: false }));
    pass();
    expect(root!.querySelector(".panel-title")).toBeNull();
    expect([there(), t.focused()]).toEqual([false, "scrubber"]);
  });

  it("goes once an older server's search says it can't, focus on the scrubber after Back", async () => {
    const refused = new ApiError(503, "unavailable", "no key", { code: "unavailable", setup: false });
    const t = onSubtitles({ subtitleSearch: null });
    t.press("ok");
    act(() => void t.focus.focus(root!.querySelector<HTMLElement>('[data-fid="find-subtitles"]')!));
    t.press("ok");
    expect(root!.querySelector(".panel-title")?.textContent).toBe("Find subtitles");
    await act(async () => t.refuse(refused));
    expect(root!.querySelector(".panel-note")?.textContent).toBe("Subtitle search isn't set up on this server.");
    t.press("back");
    expect(root!.querySelector(".panel-title")).toBeNull();
    expect([there(), t.focused()]).toEqual([false, "scrubber"]);
  });
});
