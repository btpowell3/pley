import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fitPage } from "../../src/ui/shell/fit";

let root: HTMLElement;
let field: HTMLInputElement;

/** The window becomes `width`×`height`, as the TV's keyboard makes it. */
function resize(width: number, height: number) {
  vi.stubGlobal("innerWidth", width);
  vi.stubGlobal("innerHeight", height);
  window.dispatchEvent(new Event("resize"));
}

/** How large the page is drawn: zoomed, or scaled in an engine without zoom. */
function drawn(): number {
  const style = root.style as CSSStyleDeclaration & { zoom?: string };
  return Number(style.zoom || /scale\((.*)\)/.exec(style.transform)?.[1]);
}

beforeEach(() => {
  root = document.createElement("div");
  field = document.createElement("input");
  root.appendChild(field);
  document.body.appendChild(root);
  vi.stubGlobal("scrollTo", vi.fn());
  vi.stubGlobal("innerWidth", 1920);
  vi.stubGlobal("innerHeight", 1080);
});

afterEach(() => root.remove());

describe("the page's size", () => {
  it("is the screen's", () => {
    expect(fitPage(root)).toBe(2);
    expect(drawn()).toBe(2);
    // A browser's window, in development.
    resize(1440, 810);
    expect(drawn()).toBe(1.5);
  });

  it("stays as it is while the TV's keyboard covers the lower half", () => {
    fitPage(root);
    field.focus();
    resize(1920, 568);
    expect(drawn()).toBe(2);
    expect(window.scrollTo).toHaveBeenLastCalledWith(0, 0);
    field.blur();
    resize(1920, 1080);
    expect(drawn()).toBe(2);
  });

  // An engine measures inside the zoomed page in the screen's pixels, an older one in the page's own.
  it.each([2, 1])("moves up when the field typed in is under the keyboard, and back once it closes (measured at %d×)", (measured) => {
    fitPage(root);
    vi.spyOn(root, "getBoundingClientRect").mockReturnValue({ top: 0, height: 540 * measured } as DOMRect);
    vi.spyOn(field, "getBoundingClientRect").mockReturnValue({ bottom: 300 * measured } as DOMRect);
    field.focus();
    resize(1920, 568);
    expect(drawn()).toBe(2);
    expect(window.scrollTo).toHaveBeenLastCalledWith(0, 56);
    field.blur();
    resize(1920, 1080);
    expect(window.scrollTo).toHaveBeenLastCalledWith(0, 0);
  });
});
