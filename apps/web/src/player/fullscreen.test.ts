import { afterEach, describe, expect, it, vi } from "vitest";
import { enterFullscreen } from "./fullscreen";

describe("enterFullscreen", () => {
  afterEach(() => {
    Reflect.deleteProperty(HTMLVideoElement.prototype, "webkitEnterFullscreen");
  });

  it("leaves the player as it is where the iPhone refuses its video's full screen", () => {
    const enter = vi.fn(() => {
      throw new DOMException("No video loaded", "InvalidStateError");
    });
    Object.defineProperty(HTMLVideoElement.prototype, "webkitEnterFullscreen", { configurable: true, value: enter });
    const player = document.createElement("div");
    const video = player.appendChild(document.createElement("video"));
    expect(() => enterFullscreen(player, video)).not.toThrow();
    expect(enter).toHaveBeenCalledTimes(1);
  });
});
