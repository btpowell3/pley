import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import type { KeyValue } from "../../src/auth/tokens";
import type { Platform } from "../../src/platform";
import { AppState } from "../../src/state";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import { AppContext } from "../../src/ui/screens/common";
import { SettingsScreen } from "../../src/ui/screens/settings";
import type { Entry } from "../../src/ui/shell/navigator";

/** Settings › Playback: the automatic buffer, beside Player. */

function memoryStore(): KeyValue {
  const kept = new Map<string, string>();
  return {
    get: (k) => kept.get(k) ?? null,
    set: (k, v) => void kept.set(k, v),
    remove: (k) => void kept.delete(k),
  };
}

let root: HTMLElement | null = null;
let detach: (() => void) | null = null;
function close() {
  if (root) render(null, root);
  detach?.();
  root = null;
  detach = null;
  document.body.innerHTML = "";
}
afterEach(close);

function show(store: KeyValue) {
  const platform = { name: "tizen", clientId: "test", storage: store } as unknown as Platform;
  const app = new AppState(platform, () => Promise.reject(new Error("no network in tests")));
  close();
  root = document.createElement("div");
  document.body.appendChild(root);
  const focus = new FocusManager();
  focus.setPage(root);
  const input = new Input(focus);
  detach = input.attach(document);
  const ui = { focus, input, claim: () => undefined, nav: {}, api: null, toast: () => undefined, scale: 1, reducedMotion: true } as unknown as Ui;
  const entry = { id: 1, key: { name: "settings" }, state: { category: "playback" } } as unknown as Entry;
  act(() =>
    render(
      <AppContext.Provider value={app}>
        <UiContext.Provider value={ui}>
          <SettingsScreen entry={entry} />
        </UiContext.Provider>
      </AppContext.Provider>,
      root!,
    ),
  );
  const rows = () => Array.from(root!.querySelectorAll<HTMLElement>("[data-fid^=row-]")).map((r) => r.dataset.fid);
  const press = () => {
    focus.focus(root!.querySelector<HTMLElement>('[data-fid="row-buffer"]')!);
    act(() => input.dispatch("ok", "down", false));
    act(() => input.dispatch("ok", "up", false));
  };
  return { app, rows, press };
}

describe("the automatic buffer", () => {
  it("is right after Player, off until turned on, and kept", () => {
    const store = memoryStore();
    // Saved before the setting was there.
    store.set("pley.settings", JSON.stringify({ player: "avplay" }));
    const { app, rows, press } = show(store);
    expect(rows().slice(-2)).toEqual(["row-player", "row-buffer"]);
    expect(app.settings.value.automaticBuffer).toBe(false);
    press();
    expect(app.settings.value.automaticBuffer).toBe(true);
    expect(show(store).app.settings.value.automaticBuffer).toBe(true);
  });
});
