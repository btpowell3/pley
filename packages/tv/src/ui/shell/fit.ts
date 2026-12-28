/** The canvas every screen is laid out on, in its own pixels. */
const WIDTH = 960;
const HEIGHT = 540;
/** The room left under a text field the keyboard would cover, in the canvas's pixels. */
const FIELD_MARGIN = 12;

/**
 * Draws the canvas `root` at the window's size: zoomed (2× on the TVs' 1920×1080 web layer), so
 * text and pictures are drawn at the screen's own pixels. A TV's window changes only as its
 * keyboard opens and closes over the lower half: the page keeps its size then, and moves up when
 * the field typed in would be under the keyboard. Returns the scale it is drawn at.
 */
export function fitPage(root: HTMLElement): number {
  const style = root.style as CSSStyleDeclaration & { zoom?: string };
  let drawn = { width: 0, height: 0, scale: 1 };
  const fit = () => {
    const width = window.innerWidth;
    const height = window.innerHeight;
    const field = document.activeElement;
    if (field instanceof HTMLInputElement && width === drawn.width && height < drawn.height) {
      window.scrollTo(0, Math.max(0, (bottomOf(field, root) + FIELD_MARGIN) * drawn.scale - height));
      return;
    }
    drawn = { width, height, scale: Math.max(0.25, Math.min(width / WIDTH, height / HEIGHT) || 2) };
    if ("zoom" in document.body.style) style.zoom = String(drawn.scale);
    else style.transform = `scale(${drawn.scale})`;
    window.scrollTo(0, 0);
  };
  fit();
  window.addEventListener("resize", fit);
  return drawn.scale;
}

/** Where `el` ends on the canvas. Engines measure inside a zoomed element in its own pixels or in the screen's: as a part of `root` it is the same. */
function bottomOf(el: HTMLElement, root: HTMLElement): number {
  const canvas = root.getBoundingClientRect();
  return ((el.getBoundingClientRect().bottom - canvas.top) / canvas.height) * HEIGHT || 0;
}
