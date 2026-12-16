#!/usr/bin/env bun
// Renders the pictures pley's Kodi screens are drawn with
// (apps/kodi/plugin.video.pley/resources/skins/default/media), in the
// Android TV app's look: its Lucide icons, read
// from the Android app's own set (PleyIcons.kt), its buttons, tile masks and
// focus ring, the backdrop's gradients and the artwork placeholders. Sizes
// are the Android TV app's dp doubled, as Kodi's 1080-line screens are
// twice its 540.
//
// The pictures are white, for Kodi to tint in the theme's colors
// (colordiffuse, from the Home properties themes.py fills): each part of a
// control in a color of its own is a picture of its own. Masks are drawn as
// `diffuse` over artwork, which keeps their opaque parts. The themes'
// backdrops (the web's --glow and --sidebar in apps/web/src/index.css) are
// pictures in their colors, as the Roku's are.
//
//   bun scripts/render-kodi-skin.mjs

import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { renderer } from "./svg-render.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "apps/kodi/plugin.video.pley/resources/skins/default/media");

const WHITE = "#ffffff";

/** Lucide's icons as the Android app has them: name → { filled, paths }. */
function lucide() {
  const source = readFileSync(join(root, "apps/android/core/designsystem/src/main/kotlin/app/pley/android/designsystem/icon/PleyIcons.kt"), "utf8");
  const icons = {};
  for (const m of source.matchAll(/PleyIcon\(\s*"([^"]+)",\s*(true|false),([\s\S]*?)\n\s*\)/g)) {
    icons[m[1]] = { filled: m[2] === "true", paths: [...m[3].matchAll(/"([^"]*)"/g)].map((p) => p[1]) };
  }
  return icons;
}

const ICONS = lucide();
// Lucide's icons the Kodi screens draw that the Android app's set doesn't
// have (yet): Live TV's `tv-minimal`, the web's.
const KODI_ONLY = {
  "tv-minimal": { filled: false, paths: ["M7 21h10", "M4 3h16a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-16a2 2 0 0 1 -2 -2v-10a2 2 0 0 1 2 -2z"] },
};
for (const [name, found] of Object.entries(KODI_ONLY)) ICONS[name] ??= found;

/** Icon [name], [size] px, in [color], with its top left at (x, y), as SVG elements. */
function icon(name, size, color, x = 0, y = 0) {
  const found = ICONS[name];
  if (!found) throw new Error(`no Lucide icon ${name} in PleyIcons.kt`);
  const fill = found.filled ? color : "none";
  const paths = found.paths.map((d) => `<path d="${d}"/>`).join("");
  return `<g transform="translate(${x} ${y}) scale(${size / 24})" fill="${fill}" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${paths}</g>`;
}

const svg = (width, height, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${body}</svg>`;

/** A rounded rectangle [width] × [height] of radius [r], filled, with an edge [stroke] px wide inside it. */
function box(width, height, r, fill, edge, stroke = 0) {
  const inset = stroke / 2;
  const body = `<rect width="${width}" height="${height}" rx="${r}" fill="${fill}"/>`;
  if (!edge || !stroke) return body;
  return body + `<rect x="${inset}" y="${inset}" width="${width - stroke}" height="${height - stroke}" rx="${r - inset}" fill="none" stroke="${edge}" stroke-width="${stroke}"/>`;
}

/** CSS's hsl() as #rrggbb. */
function hsl(h, s, l) {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hp = (h % 360) / 60;
  const x = c * (1 - Math.abs((hp % 2) - 1));
  const [r, g, b] = hp < 1 ? [c, x, 0] : hp < 2 ? [x, c, 0] : hp < 3 ? [0, c, x] : hp < 4 ? [0, x, c] : hp < 5 ? [x, 0, c] : [c, 0, x];
  const m = l - c / 2;
  return "#" + [r, g, b].map((v) => Math.round((v + m) * 255).toString(16).padStart(2, "0")).join("");
}

const pictures = [];
const add = (name, width, height, body) => pictures.push({ name, width, height, svg: svg(width, height, body) });

// Icons, white, as big as the screens draw them: 40 px (20 dp) in the rail,
// buttons and rows; the star of a rating 28; See all's arrow 48.
for (const name of [
  "search", "house", "clapperboard", "tv", "music", "image", "folder", "list-music", "layers", "settings",
  "play", "refresh-cw", "arrow-up-narrow-wide", "arrow-down-wide-narrow", "sliders-horizontal", "chevron-down",
  "check", "circle-check", "server", "log-out", "lock", "tv-minimal", "chevron-right", "book-headphones",
  "arrow-up-down", "rotate-ccw", "eye-off", "bookmark-plus", "bookmark-check", "list-plus", "film", "ellipsis",
  "info", "shuffle",
]) {
  add(`icon-${name}.png`, 40, 40, icon(name, 40, WHITE));
}
add("icon-star.png", 28, 28, icon("star", 28, WHITE));
add("icon-arrow-right.png", 48, 48, icon("arrow-right", 48, WHITE));

// Plain shapes to tint: corners of 4 (badges), 8 (tiles), 12 (controls);
// circles. A round button (TvRoundButton) is round12 in its fill, edge12 in
// the control color and its icon over them.
add("round4.png", 16, 16, box(16, 16, 4, WHITE));
add("round8.png", 32, 32, box(32, 32, 8, WHITE));
add("round12.png", 48, 48, box(48, 48, 12, WHITE));
add("circle.png", 128, 128, `<circle cx="64" cy="64" r="64" fill="${WHITE}"/>`);

// Edges, 2 px (1 dp) unless named: a control's (corners 12), a theme card's
// in use (4 px), the search field's at rest and focused (corners 8, 2 and
// 4 px), a badge's (corners 4) and a circle's (a swatch's, 40 px).
const edge = (width, height, r, stroke) => box(width, height, r, "none", WHITE, stroke);
add("edge12.png", 48, 48, edge(48, 48, 12, 2));
add("edge12-4.png", 48, 48, edge(48, 48, 12, 4));
add("edge8.png", 32, 32, edge(32, 32, 8, 2));
add("edge8-4.png", 32, 32, edge(32, 32, 8, 4));
add("edge4.png", 16, 16, edge(16, 16, 4, 2));
add("edge-circle.png", 40, 40, `<circle cx="20" cy="20" r="19" fill="none" stroke="${WHITE}" stroke-width="2"/>`);

// Pills (TvPillButton), 80 tall, cut as nine-slice pictures, tinted fg at
// rest: fg at 12 % with an edge at half (the control color's place: one
// tint colors the whole picture), and the focus is round12 in the accent.
// Kodi sizes a button to its label but gives it one picture, so a pill or
// a chip with an icon is two pieces side by side: a cap (96 wide: 40 of
// room, the icon, 16 more) and the label's button, whose picture is clear
// over its first 40 px, where it sits on the cap, rounded at the right.
const pill = (width, height, left, right) => {
  const r = 12;
  const x0 = left ? 0 : -r;
  const x1 = right ? width : width + r;
  const shape = `x="${x0 + 1}" y="1" width="${x1 - x0 - 2}" height="${height - 2}" rx="${r - 1}"`;
  return `<clipPath id="c"><rect width="${width}" height="${height}"/></clipPath><g clip-path="url(#c)"><rect x="${x0}" width="${x1 - x0}" height="${height}" rx="${r}" fill="${WHITE}" fill-opacity="0.12"/><rect ${shape} fill="none" stroke="${WHITE}" stroke-opacity="0.5" stroke-width="2"/></g>`;
};
const solid = (width, height, left, right) => {
  const r = 12;
  const x0 = left ? 0 : -r;
  const x1 = right ? width : width + r;
  return `<clipPath id="c"><rect width="${width}" height="${height}"/></clipPath><rect clip-path="url(#c)" x="${x0}" width="${x1 - x0}" height="${height}" rx="${r}" fill="${WHITE}"/>`;
};
add("pill.png", 48, 80, pill(48, 80, true, true));
add("cap-pill.png", 96, 80, pill(96, 80, true, false));
add("cap.png", 96, 80, solid(96, 80, true, false));
add("body-pill.png", 80, 80, `<g transform="translate(40 0)">${pill(40, 80, false, true)}</g>`);
add("body.png", 80, 80, `<g transform="translate(40 0)">${solid(40, 80, false, true)}</g>`);

// An accent chip on Appearance: a capsule 76 tall, its edge, and the focus
// ring 6 px out from it (nine-slice).
add("capsule.png", 152, 76, `<rect width="152" height="76" rx="38" fill="${WHITE}"/>`);
add("capsule-edge.png", 152, 76, `<rect x="1" y="1" width="150" height="74" rx="37" fill="none" stroke="${WHITE}" stroke-width="2"/>`);
add("capsule-ring.png", 176, 100, `<rect x="3" y="3" width="170" height="94" rx="47" fill="none" stroke="${WHITE}" stroke-width="6"/>`);

// Tile masks, exactly each tile's size, corners 8 (4 dp).
for (const [name, width, height] of [
  ["poster", 216, 324],
  ["landscape", 408, 230],
  ["episode", 368, 208],
  ["grid", 192, 288],
  ["square", 264, 264],
]) {
  add(`mask-${name}.png`, width, height, box(width, height, 8, "#ffffff"));
}
add("mask-circle.png", 192, 192, `<circle cx="96" cy="96" r="96" fill="#ffffff"/>`);

// The focus ring (design spec §1.4), tinted accent-bright: a 6 px stroke
// whose middle runs 9 px outside the tile, radii 14 inside and 20 outside;
// nine-slice, drawn 12 px out from the tile all round. People's is a circle.
add("ring.png", 64, 64, `<rect x="3" y="3" width="58" height="58" rx="17" fill="none" stroke="${WHITE}" stroke-width="6"/>`);
add("ring-circle.png", 216, 216, `<circle cx="108" cy="108" r="105" fill="none" stroke="${WHITE}" stroke-width="6"/>`);

// The watched tick's check, on round4 in bg at 80 %, tinted the accent.
add("tick-check.png", 40, 40, `<path d="M28 14 17 25l-5-5" fill="none" stroke="${WHITE}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>`);
// The line along a tile's inner edge: white at 6 %, tinted fg.
add("hairline.png", 32, 32, box(32, 32, 8, "none", "rgba(255,255,255,0.06)", 2));

// A theme's preview on Appearance (282 by 159): its corners, and its
// sidebar's, a quarter of it at its left.
add("mask-preview.png", 282, 159, box(282, 159, 8, WHITE));
add("mask-preview-side.png", 70, 159, `<clipPath id="c"><rect width="70" height="159"/></clipPath><rect clip-path="url(#c)" width="90" height="159" rx="8" fill="${WHITE}"/>`);

// Gradients, white with alpha, tinted bg by Kodi: the backdrop's scrim from
// the left (bg at 100 % at 0, 92 % at 600 px, 85 % at 1120, 0 at 1600),
// fades from clear to solid downwards and rightwards, and the open rail's
// shadow.
const stops = (pairs) => pairs.map(([at, alpha]) => `<stop offset="${at}" stop-color="#ffffff" stop-opacity="${alpha}"/>`).join("");
add("scrim-left.png", 800, 4, `<defs><linearGradient id="g">${stops([[0, 1], [0.375, 0.92], [0.7, 0.85], [1, 0]])}</linearGradient></defs><rect width="800" height="4" fill="url(#g)"/>`);
add("fade-down.png", 4, 256, `<defs><linearGradient id="g" x2="0" y2="1">${stops([[0, 0], [1, 1]])}</linearGradient></defs><rect width="4" height="256" fill="url(#g)"/>`);
add("fade-left.png", 64, 4, `<defs><linearGradient id="g">${stops([[0, 1], [1, 0]])}</linearGradient></defs><rect width="64" height="4" fill="url(#g)"/>`);
add("shadow.png", 48, 4, `<defs><linearGradient id="g">${stops([[0, 0.45], [1, 0]])}</linearGradient></defs><rect width="48" height="4" fill="url(#g)"/>`);

// What stands for a video behind Subtitle style's sample line: the Android
// app's dusk (ScreenCaptions.kt), dark above and light below, where the
// outline, the box and the brightness all tell. As big as it is shown:
// stretched, its steps would show as bands and its edge would fade.
add(
  "stage.png",
  1920,
  400,
  `<defs><linearGradient id="g" x2="0" y2="1"><stop offset="0" stop-color="#1d2733"/><stop offset="0.55" stop-color="#52606b"/><stop offset="1" stop-color="#b9ae9c"/></linearGradient></defs><rect width="1920" height="400" fill="url(#g)"/>`,
);

// The sign-in screen's: the logo (its tile and P, 80 px as the Android app
// draws it) and the brand's glow from the lower right (brandGlow: brand-deep
// at 18 % to nothing, 60 % of the width out), stretched over the screen.
pictures.push({ name: "logo.png", width: 80, height: 80, svg: readFileSync(join(root, "apps/web/public/favicon.svg"), "utf8") });
add(
  "glow.png",
  480,
  270,
  `<defs><radialGradient id="g" cx="480" cy="270" r="288" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#0284c7" stop-opacity="0.18"/><stop offset="1" stop-color="#0284c7" stop-opacity="0"/></radialGradient></defs><rect width="480" height="270" fill="url(#g)"/>`,
);

// Placeholders, as every app draws them (packages/placeholder): a gradient
// from the title's hue to one further round, h from a hash of the title.
// Kodi gets 24 of them, h every 15°, and the add-on picks the nearest.
const { gradient } = JSON.parse(readFileSync(join(root, "packages/placeholder/placeholder.json"), "utf8"));
for (let i = 0; i < 24; i++) {
  const h = i * 15;
  const from = hsl(h, gradient.from.saturation, gradient.from.lightness);
  const to = hsl((h + gradient.to.hueShift) % 360, gradient.to.saturation, gradient.to.lightness);
  add(
    `ph-${String(i).padStart(2, "0")}.png`,
    96,
    96,
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs><rect width="96" height="96" fill="url(#g)"/>`,
  );
}

// The themes' backdrops, as the web draws them behind its pages (--glow,
// on the theme's bg) and Sunshine's rainbow over its sidebar (--sidebar,
// clear, over the open rail): CSS drawn by the browser itself, at half the
// screen, which Kodi stretches. themes.py names the themes that have them.
const css = readFileSync(join(root, "apps/web/src/index.css"), "utf8");
const themes = JSON.parse(readFileSync(join(root, "packages/themes/themes.json"), "utf8")).themes;
// A theme's own block, as spec.ts finds it: the one whose selectors name it alone on a line.
const blocks = [...css.matchAll(/([^{}]*)\{([^{}]*)\}/g)].map(([, selector, body]) => ({ selector, body }));
const variable = (theme, name) => {
  const block = blocks.find(({ selector }) => new RegExp(`^\\s*\\[data-theme="${theme}"\\]\\s*,?\\s*$`, "m").test(selector));
  if (!block) throw new Error(`no block for ${theme} in index.css`);
  const value = new RegExp(`${name}:\\s*([^;]+);`).exec(block.body);
  return value ? value[1].trim() : "none";
};
const html = (width, height, background) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}"><foreignObject width="${width}" height="${height}"><div xmlns="http://www.w3.org/1999/xhtml" style="width:${width}px;height:${height}px;background:${background}"></div></foreignObject></svg>`;
for (const theme of themes) {
  const glow = variable(theme.id, "--glow");
  if (glow !== "none") pictures.push({ name: `backdrop-${theme.id}.png`, width: 960, height: 540, svg: html(960, 540, `${glow}, ${theme.colors.bg}`) });
  const sidebar = variable(theme.id, "--sidebar");
  if (sidebar !== "none") pictures.push({ name: `sidebar-${theme.id}.png`, width: 4, height: 540, svg: html(4, 540, sidebar) });
}

mkdirSync(out, { recursive: true });
// Pictures this script made before and no longer makes go; others stay (pley-white.png).
const made = new Set(pictures.map((p) => p.name));
for (const name of readdirSync(out)) {
  if (
    !made.has(name) &&
    /^(icon|button|pill|chip|round|circle|mask|ring|tick|hairline|badge|field|scrim|fade|shadow|ph|edge|cap|body|capsule|stage|backdrop|sidebar)-?/.test(name) &&
    name !== "pley-white.png"
  ) {
    rmSync(join(out, name));
  }
}
const r = await renderer();
try {
  for (const p of pictures) writeFileSync(join(out, p.name), await r.png(p.svg, p.width, p.height));
  console.log(`rendered ${pictures.length} pictures into ${out}`);
} finally {
  r.close();
}
