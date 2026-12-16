import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import type { KeyValue } from "../../src/auth/tokens";
import { setLanguage } from "../../src/i18n";
import type { Platform } from "../../src/platform";
import type { PlaybackController, PlayerState } from "../../src/player/controller";
import { AppState } from "../../src/state";
import { brightnessColor, brightnessLabel, brightnessOf, SUBTITLE_BRIGHTNESS } from "../../src/subs/style";
import type { Cue } from "../../src/subs/vtt";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import type { Key } from "../../src/ui/keys";
import { forgetSubtitleSearch, PlayerPanels, type PlayerPanel } from "../../src/ui/player/panels";
import { TextSubtitles, textStyle } from "../../src/ui/player/subtitles";
import { AppContext } from "../../src/ui/screens/common";
import { SettingsScreen } from "../../src/ui/screens/settings";
import type { Entry } from "../../src/ui/shell/navigator";
// Shared with the native Samsung app's tests, which must answer the same.
import fixture from "../fixtures/subtitle-brightness.json";

/** Subtitles' look: brightness as kept and drawn, the Style row and panel in the player, and Settings' Brightness row. */

function memoryStore(): KeyValue {
  const kept = new Map<string, string>();
  return {
    get: (k) => kept.get(k) ?? null,
    set: (k, v) => void kept.set(k, v),
    remove: (k) => void kept.delete(k),
  };
}

/** The app as a TV starts it, with `store` as what it kept. */
function appOn(store: KeyValue): AppState {
  const platform = { name: "tizen", clientId: "test", storage: store } as unknown as Platform;
  return new AppState(platform, () => Promise.reject(new Error("no network in tests")));
}

let root: HTMLElement | null = null;
let detach: (() => void) | null = null;

afterEach(() => {
  setLanguage("en");
  forgetSubtitleSearch();
  detach?.();
  detach = null;
  if (root) act(() => render(null, root!));
  root = null;
});

/** A page with focus and the remote, as the shell sets them up. */
function page() {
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
    claim: (el: HTMLElement, _fid: string | null, initial: boolean) => {
      const current = focus.current;
      if (initial && focus.inScope(el) && !(current && current.isConnected && focus.inScope(current))) focus.focus(el);
    },
    nav: { restart: () => undefined, open: () => undefined },
    images: { url: (path: string) => path, ready: () => null, isMissing: () => false, load: () => () => undefined },
    toast: () => undefined,
    scale: 1,
    tier: "high",
    reducedMotion: true,
  } as unknown as Ui;
  const press = (key: Key) => {
    act(() => input.dispatch(key, "down", false));
    act(() => input.dispatch(key, "up", false));
  };
  return { root, focus, ui, press };
}

describe("subtitle brightness", () => {
  it("reads a saved level as the nearest offered, and anything else as full", () => {
    for (const c of fixture.saved) expect(brightnessOf(c.saved), JSON.stringify(c.saved)).toBe(c.level);
  });

  it("dims the text's fill only: white times the level", () => {
    expect(SUBTITLE_BRIGHTNESS).toEqual(fixture.levels.map((l) => l.level));
    for (const l of fixture.levels) expect(brightnessColor(l.level as 100), String(l.level)).toBe(l.color);
  });

  it("is written as the language writes a percentage", () => {
    expect(SUBTITLE_BRIGHTNESS.map(brightnessLabel)).toEqual(["100%", "85%", "70%", "55%"]);
    setLanguage("fr");
    // French puts a narrow space before the sign.
    expect(brightnessLabel(85)).toMatch(/^85\s%$/u);
  });

  it("is kept with the rest of the style, settings saved before it reading as full", () => {
    const store = memoryStore();
    store.set("pley.settings", JSON.stringify({ subtitleSize: "large", subtitleBox: true }));
    const app = appOn(store);
    expect(app.settings.value.subtitleBrightness).toBe(100);
    expect(app.settings.value.subtitleSize).toBe("large");
    app.updateSettings({ subtitleBrightness: 70 });
    expect(JSON.parse(store.get("pley.settings")!).subtitleBrightness).toBe(70);
    const again = appOn(store);
    expect(again.settings.value.subtitleBrightness).toBe(70);
    expect(again.settings.value.subtitleBox).toBe(true);
    store.set("pley.settings", JSON.stringify({ subtitleBrightness: "dim" }));
    expect(appOn(store).settings.value.subtitleBrightness).toBe(100);
    store.set("pley.settings", JSON.stringify({ subtitleBrightness: 60 }));
    expect(appOn(store).settings.value.subtitleBrightness).toBe(55);
  });

  it("colors the player's text, not its outline or box", () => {
    const host = document.createElement("div");
    const cue = { startMs: 0, endMs: 1_000, html: "Hello", line: null, snapToLines: true, align: "center" } as unknown as Cue;
    render(<TextSubtitles cues={[cue]} size="normal" box lifted={false} brightness={55} />, host);
    const box = host.querySelector<HTMLElement>(".subtitles")!;
    expect(box.style.color).toBe("rgb(140, 140, 140)");
    expect(host.querySelector(".cue")!.className).toBe("cue boxed");
    render(<TextSubtitles cues={[cue]} size="normal" box={false} lifted={false} />, host);
    expect(host.querySelector<HTMLElement>(".subtitles")!.style.color).toBe("rgb(255, 255, 255)");
  });
});

describe("subtitles on a dark box", () => {
  it("sets lines whole pixels apart, the box behind each as tall, so the boxes meet", () => {
    for (const size of ["small", "normal", "large", "largest"] as const) {
      const style = document.createElement("div").style;
      style.cssText = textStyle(size, "serif", 100, true);
      expect(style.lineHeight).toMatch(/^\d+px$/);
      expect(style.getPropertyValue("--cue-line")).toBe(style.lineHeight);
    }
    // The outline alone keeps the stylesheet's.
    expect(textStyle("normal")).not.toContain("line");
  });
});

describe("the player's Subtitles and Style panels", () => {
  function setup(o: { styled: boolean; sync?: boolean; panel?: PlayerPanel }) {
    const p = page();
    const store = memoryStore();
    const app = appOn(store);
    const state = {
      subtitles: [
        { index: null, label: "Off", selected: !o.styled, burnIn: false },
        { index: 3, label: "English (SRT)", selected: o.styled, burnIn: false },
      ],
      subtitleSync: o.sync ?? o.styled,
      subtitleStyled: o.styled,
      subtitleOffsetMs: 0,
    } as unknown as PlayerState;
    const controller = {
      setSubtitleOffset: () => undefined,
      selectSubtitle: () => undefined,
      findSubtitles: () => new Promise(() => undefined),
      playingItem: { id: 1, title: "A film", kind: "movie", backdrop_url: "/api/items/1/images/backdrop" },
    } as unknown as PlaybackController;
    const events: string[] = [];
    let panel: PlayerPanel = o.panel ?? "subtitles";
    let from: PlayerPanel | null = null;
    const draw = () =>
      act(() =>
        render(
          <AppContext.Provider value={app}>
            <UiContext.Provider value={p.ui}>
              <PlayerPanels
                panel={panel}
                from={from}
                state={state}
                controller={controller}
                positionMs={0}
                onClose={() => events.push("close")}
                onOpen={(next) => {
                  events.push(`open ${next}`);
                  from = panel;
                  panel = next;
                  draw();
                }}
                stats={() => null}
                engineName="Fake"
              />
            </UiContext.Provider>
          </AppContext.Provider>,
          p.root,
        ),
      );
    draw();
    const rows = () => Array.from(p.root.querySelectorAll<HTMLElement>("[data-f]")).map((r) => r.getAttribute("data-fid") ?? r.textContent);
    const focused = () => p.focus.current?.getAttribute("data-fid") ?? p.focus.current?.textContent;
    const value = (fid: string) => p.root.querySelector(`[data-fid="${fid}"] .step-value`)!.textContent;
    const sample = () => p.root.querySelector<HTMLElement>(".style-preview .subtitles")!;
    return { ...p, app, store, events, rows, focused, value, sample };
  }

  it("has Style under Sync for text subtitles, saying the size", () => {
    const t = setup({ styled: true });
    expect(t.rows().slice(0, 2)).toEqual(["SyncOK resets0.0 s", "subtitle-style"]);
    const row = t.root.querySelector('[data-fid="subtitle-style"]')!;
    expect(row.textContent).toBe("StyleNormal");
    act(() => t.app.updateSettings({ subtitleSize: "largest" }));
    expect(row.textContent).toBe("StyleHuge");
  });

  it("has no Style for picture subtitles or with subtitles off", () => {
    // Pictures sync where drawn here, and keep their own look.
    const t = setup({ styled: false, sync: true });
    expect(t.rows()).not.toContain("subtitle-style");
    expect(t.rows()[0]).toBe("SyncOK resets0.0 s");
    act(() => render(null, t.root));
    const off = setup({ styled: false });
    expect(off.rows()).not.toContain("subtitle-style");
  });

  it("opens Style from its row, with a preview and a row for each choice", () => {
    const t = setup({ styled: true });
    // Focus starts on the subtitles playing, under Off and Style.
    expect(t.focused()).toBe("English (SRT)");
    t.press("up");
    t.press("up");
    expect(t.focused()).toBe("subtitle-style");
    t.press("ok");
    expect(t.events).toEqual(["open style"]);
    expect(t.root.querySelector(".panel-title")!.textContent).toBe("Style");
    expect(t.root.querySelector(".style-preview .cue")!.textContent).toBe("Subtitles will look like this.");
    // jsdom can't measure fonts: only the default is here, and no Font row.
    expect(t.rows()).toEqual(["style-size", "style-background", "style-position", "style-brightness"]);
    expect(t.focused()).toBe("style-size");
    expect([t.value("style-size"), t.value("style-background"), t.value("style-position"), t.value("style-brightness")]).toEqual(["Normal", "None", "Bottom", "100%"]);
  });

  it("steps with Left and Right, stopping at the ends, and with OK round again; each step is saved and shows", () => {
    const t = setup({ styled: true, panel: "style" });
    const fontSize = () => t.sample().style.fontSize;
    expect(fontSize()).toBe("25.9px");
    t.press("right");
    expect(t.app.settings.value.subtitleSize).toBe("large");
    expect(t.value("style-size")).toBe("Large");
    expect(fontSize()).toBe("32.4px");
    t.press("right");
    t.press("right");
    expect(t.app.settings.value.subtitleSize).toBe("largest");
    t.press("ok");
    expect(t.app.settings.value.subtitleSize).toBe("small");
    t.press("left");
    expect(t.app.settings.value.subtitleSize).toBe("small");

    t.press("down");
    t.press("ok");
    expect(t.app.settings.value.subtitleBox).toBe(true);
    expect(t.sample().querySelector(".cue")!.className).toBe("cue boxed");

    t.press("down");
    const under = () => parseFloat(t.sample().style.paddingBottom);
    expect(under()).toBe(15);
    t.press("right");
    t.press("right");
    t.press("right");
    expect(t.app.settings.value.subtitlePosition).toBe("highest");
    // Raised 16 % of the screen, in a box that stands for it.
    expect(under()).toBe(48);

    t.press("down");
    expect(t.focused()).toBe("style-brightness");
    t.press("right");
    t.press("right");
    t.press("right");
    t.press("right");
    expect(t.app.settings.value.subtitleBrightness).toBe(55);
    expect(t.value("style-brightness")).toBe("55%");
    expect(t.sample().style.color).toBe("rgb(140, 140, 140)");
    // Saved as Settings keeps it.
    expect(JSON.parse(t.store.get("pley.settings")!)).toMatchObject({ subtitleSize: "small", subtitleBox: true, subtitlePosition: "highest", subtitleBrightness: 55 });
  });

  it("goes back to Subtitles with Back, on the Style row", () => {
    const t = setup({ styled: true });
    t.press("up");
    t.press("up");
    t.press("ok");
    t.press("down");
    t.press("back");
    expect(t.events).toEqual(["open style", "open subtitles"]);
    expect(t.root.querySelector(".panel-title")!.textContent).toBe("Subtitles");
    expect(t.focused()).toBe("subtitle-style");
  });
});

describe("Settings' Brightness row", () => {
  it("is with the subtitles' look, and saves the level picked", () => {
    const p = page();
    const store = memoryStore();
    const app = appOn(store);
    const entry = { id: 1, key: { name: "settings" }, state: { category: "display" } } as unknown as Entry;
    act(() =>
      render(
        <AppContext.Provider value={app}>
          <UiContext.Provider value={p.ui}>
            <SettingsScreen entry={entry} />
          </UiContext.Provider>
        </AppContext.Provider>,
        p.root,
      ),
    );
    const fids = Array.from(p.root.querySelectorAll("[data-fid^='row-']")).map((r) => r.getAttribute("data-fid"));
    expect(fids.slice(fids.indexOf("row-size"), fids.indexOf("row-size") + 6)).toEqual(["row-size", "row-box", "row-font", "row-position", "row-brightness", "row-motion"]);
    // An icon of its own on each.
    const icons = ["row-size", "row-box", "row-font", "row-position", "row-brightness"].map((f) => p.root.querySelector(`[data-fid="${f}"] svg`)!.innerHTML);
    expect(new Set(icons).size).toBe(icons.length);
    const row = () => p.root.querySelector('[data-fid="row-brightness"]')!;
    expect(row().querySelector(".row-label")!.textContent).toBe("Subtitle brightness");
    expect(row().querySelector(".row-value")!.textContent).toBe("100%");
    act(() => void p.focus.focus(row() as HTMLElement));
    p.press("ok");
    const choices = Array.from(p.root.querySelectorAll(".side-panel .panel-row")).map((r) => r.textContent);
    expect(choices).toEqual(["100%", "85%", "70%", "55%"]);
    p.press("down");
    p.press("down");
    p.press("ok");
    expect(app.settings.value.subtitleBrightness).toBe(70);
    expect(JSON.parse(store.get("pley.settings")!).subtitleBrightness).toBe(70);
    expect(row().querySelector(".row-value")!.textContent).toBe("70%");
  });
});
