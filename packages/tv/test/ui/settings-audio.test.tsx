import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import type { KeyValue } from "../../src/auth/tokens";
import type { CapsOverrides, Platform } from "../../src/platform";
import { AppState } from "../../src/state";
import { UiContext, type Ui } from "../../src/ui/context";
import { FocusManager } from "../../src/ui/focus";
import { Input } from "../../src/ui/input";
import { AppContext } from "../../src/ui/screens/common";
import { SettingsScreen } from "../../src/ui/screens/settings";
import type { Entry } from "../../src/ui/shell/navigator";

/** Settings › Audio: surround sound in streams, on the TVs that ask for it. */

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

/** Settings open on Audio, on a TV that asks (`asks`) or doesn't; what each probe was told. */
function show(asks: boolean | undefined, store = memoryStore()) {
  const probed: CapsOverrides[] = [];
  const platform = {
    name: "tizen",
    clientId: "test",
    storage: store,
    probe: (o: CapsOverrides) => {
      probed.push(o);
      return Promise.resolve({ caps: {}, lines: [] });
    },
    ...(asks === undefined ? {} : { asksStreamSurround: () => asks }),
  } as unknown as Platform;
  const app = new AppState(platform, () => Promise.reject(new Error("no network in tests")));
  close();
  root = document.createElement("div");
  document.body.appendChild(root);
  const focus = new FocusManager();
  focus.setPage(root);
  const input = new Input(focus);
  detach = input.attach(document);
  const ui = { focus, input, claim: () => undefined, nav: {}, api: null, toast: () => undefined, scale: 1, reducedMotion: true } as unknown as Ui;
  const entry = { id: 1, key: { name: "settings" }, state: { category: "audio" } } as unknown as Entry;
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
  const row = () => root!.querySelector<HTMLElement>('[data-fid="row-stream-surround"]');
  const press = () => {
    focus.focus(row()!);
    act(() => input.dispatch("ok", "down", false));
    act(() => input.dispatch("ok", "up", false));
  };
  return { app, store, row, press, probed };
}

describe("surround sound in converted videos", () => {
  it("is offered only on a TV that asks", () => {
    expect(show(true).row()!.textContent).toContain("Surround sound in converted videos");
    expect(show(false).row()).toBeNull();
    expect(show(undefined).row()).toBeNull();
  });

  it("is on until turned off, also on a TV whose settings were saved before it, and the next video asks with it", async () => {
    const store = memoryStore();
    store.set("pley.settings", JSON.stringify({ passthroughDts: true }));
    const { app, press, probed } = show(true, store);
    await app.caps();
    expect(probed).toEqual([{ truehd: false, dts: true, streamSurround: true }]);
    press();
    expect(app.settings.value.streamSurround).toBe(false);
    await app.caps();
    expect(probed[1]).toEqual({ truehd: false, dts: true, streamSurround: false });
    expect(show(true, store).app.settings.value.streamSurround).toBe(false);
  });
});
