/** WebKit's full screen for a video element alone, the only one the iPhone's browsers have. */
type WebkitVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void };

/**
 * Full screen is the video element's own player only (the iPhone's
 * browsers): it shows the video alone, so nothing Pley draws over it shows.
 */
export function videoOnlyFullscreen(): boolean {
  return typeof document.documentElement.requestFullscreen !== "function" && "webkitEnterFullscreen" in HTMLVideoElement.prototype;
}

/**
 * Puts a player in full screen with its controls, or, where the browser has
 * full screen only for a video, the video in the browser's own player.
 * Where the browser refuses, the player stays as it is.
 */
export function enterFullscreen(player: HTMLElement, video: WebkitVideo | null): void {
  if (player.requestFullscreen) {
    void player.requestFullscreen().catch(() => undefined);
    return;
  }
  try {
    video?.webkitEnterFullscreen?.();
  } catch {
    // WebKit throws where it refuses, with no video loaded yet, say.
  }
}
