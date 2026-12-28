import "./polyfills";
import "./ui/theme.css";
import "./ui/screens.css";
import { render } from "preact";
import { effect } from "@preact/signals";
import type { Platform } from "./platform";
import { AppState } from "./state";
import { App } from "./ui/shell/app";
import { fitPage } from "./ui/shell/fit";
import { applyTheme } from "./ui/themes";

export type { Platform, DeviceFacts, FoundServer } from "./platform";
export { AppState } from "./state";

/** Draws the app into `#app`, the canvas `fitPage` sizes to the screen. */
export function startApp(platform: Platform): AppState {
  const root = document.getElementById("app")!;
  const scale = fitPage(root);
  const state = new AppState(platform);
  // The profile's theme on this TV (Midnight outside a profile), before the first frame; a pick redraws every color
  // in the next one.
  effect(() => {
    const drawn = state.drawn();
    applyTheme(drawn.theme, drawn.accent);
  });
  render(<App state={state} scale={scale} />, root);
  return state;
}
