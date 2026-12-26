#!/usr/bin/env bun
// Renders the icons the web app, the desktop app, the server, the transcoder,
// the Apple apps and the TV apps (Samsung, LG, Xbox, Kodi, Roku) ship from the logo
// (apps/web/public/favicon.svg, its mark the <g> on the tile), through a
// headless Chrome or Edge:
//
//   apps/web/public/icon-maskable-512.png   full bleed, the mark as big as the native
//                                           Android app's once Chrome masks it
//   apps/web/public/favicon-32.png          for browsers without SVG favicons
//   apps/web/public/icon-{192,512}.png      the logo, for the web app's manifest
//   apps/web/public/apple-touch-icon.png    180 px, full bleed and opaque: iOS
//                                           rounds the corners itself
//   apps/desktop/src-tauri/icons/{32x32,128x128,128x128@2x,icon}.png
//                                           the logo, for Linux
//   apps/desktop/src-tauri/icons/icon.ico   32 px first: Windows takes the first
//                                           for the window, the taskbar and Alt-Tab
//   apps/desktop/src-tauri/icons/icon.icns  on Apple's grid (an 824 plate in 1024,
//                                           a soft shadow), as macOS draws its apps;
//                                           the same as apps/server/assets/pley.icns,
//                                           PleyServer.app's
//   apps/apple/Pley/Assets.xcassets/AppIcon.appiconset/
//                                           iPhone's and iPad's 1024 px, full bleed and
//                                           opaque (the system rounds it), and the Mac's
//                                           sizes on Apple's grid, as icon.icns
//   apps/apple/tvOS/Assets.xcassets/App Icon & Top Shelf Image.brandassets/
//                                           Apple TV's icon in two layers, which part as
//                                           it's focused (the tile behind, the mark in
//                                           front), at 400×240 and the App Store's
//                                           1280×768; and the Top Shelf's pictures, the
//                                           banner, for when the app has no row to show
//   apps/tizen/assets/icon.png              Samsung's, 512 square, full bleed, as a
//                                           24-bit RGB PNG at 72 dpi (Samsung's spec),
//                                           marked WEB in blue: the web app beside the native one
//   apps/tizen-native/src/Pley.Tv.Tizen/shared/res/icon.png
//                                           the native Samsung app's, unmarked
//   apps/tizen-native/src/Pley.Tv.Tizen/icon-debug.png
//                                           the named icon with a yellow DEBUG ribbon across
//                                           its top right corner: a profiling build's (its
//                                           project packages it in the other's place)
//   apps/webos/assets/icon.png, largeIcon.png
//                                           LG's 80 and 130 px, the native Samsung
//                                           app's named icon, full bleed
//   apps/webos/assets/splash.png            LG's launch picture, 1920×1080
//   apps/xbox/package/pictures/             the Xbox app's tiles, small icons, Store logo and
//                                           launch picture, each at Windows' scales and the
//                                           small icon at its target sizes too
//   apps/kodi/plugin.video.pley/resources/icon.png
//                                           512 square, the tile's color out to the
//                                           corners: Kodi's add-on checker refuses
//                                           transparency
//   apps/kodi/plugin.video.pley/resources/fanart.jpg
//                                           1920×1080, the TV banner's picture
//   apps/roku/images/icon_focus_{fhd,hd}.png
//                                           540×405 and 290×218, Roku's home screen
//                                           tiles, the mark above the wordmark
//   apps/roku/images/splash_{fhd,hd,sd}.png the logo on the Roku app's background
//   apps/android/app/src/main/res/drawable-{xhdpi,xxhdpi,xxxhdpi}/tv_banner.png
//                                           the Android TV app's banner, 320×180 dp,
//                                           on Android TV's home screen
//   apps/{server,transcoder}/assets/pley.ico
//                                           the programs' and the installer's icon
//   apps/server/assets/tray-{32,64}.png     the tray icon on Windows and Linux
//   apps/server/assets/tray-template.png    macOS's menu bar icon: the mark in
//                                           black, which macOS tints
//   deploy/windows/setup-small-*.png        the logo in the corner of the Windows
//                                           installer's pages, inset in the square
//                                           Inno Setup gives it, one per DPI
//   deploy/stores/                          the stores' listing pictures (README.md
//                                           there): icons, Play's feature graphic,
//                                           the TV banner, Fire TV's background, the
//                                           Microsoft Store's poster, box art and
//                                           backgrounds
//
// Chrome comes from $CHROME, else the usual place on Windows, macOS or Linux
// (svg-render.mjs).
// The banner's wordmark is in the system's bold sans (Roboto, else Segoe UI).
//
//   bun scripts/render-icons.mjs

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync, inflateSync } from "node:zlib";
import { renderer } from "./svg-render.mjs";
import { broadcastSafe } from "../apps/roku/scripts/broadcast-safe.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const logo = readFileSync(join(root, "apps/web/public/favicon.svg"), "utf8");
const defs = logo.match(/<defs>[\s\S]*<\/defs>/)[0];
// The mark's paths, in the 64-unit logo's places: the favicon scales them up to fill a tab, and the
// pictures here place and scale them themselves.
const glyph = `<g>${logo.match(/<g[^>]*>([\s\S]*?)<\/g>/)[1]}</g>`;
const TILE = "#0a1622";
// The mark in the Android app's icon's colors (ic_launcher_foreground.xml), the TV apps' and Apple's:
// the back poster darker than the favicon's, which a browser tab may show on white.
const tvGlyph = glyph.replace('fill="#0369a1"', 'fill="#0c4a6e"');
if (tvGlyph === glyph) throw new Error("the favicon's back poster isn't #0369a1 any more");

/** The mark alone on the tile's color to the edges, scaled [s] about the 64-unit logo's center. */
function maskable(size, s, mark = glyph) {
  const t = size / 2 - 32 * s;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}">${defs}<rect width="${size}" height="${size}" fill="${TILE}"/><g transform="translate(${t} ${t}) scale(${s})">${mark}</g></svg>`;
}

/** The mark on the tile's color to the edges of a width × height picture, the 64-unit logo at [s] with its top left at (x, y). */
function onTile(width, height, s, x, y) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}<rect width="${width}" height="${height}" fill="${TILE}"/><g transform="translate(${x} ${y}) scale(${s})">${glyph}</g></svg>`;
}

/**
 * The mark on the tile's color above a band saying [label] in [ink] on [fill], a width × height picture:
 * which of Pley's Samsung apps it is, told apart on a TV that has more than one.
 */
function labelled(width, height, label, fill, ink) {
  const band = Math.round(height * 0.22);
  const s = 330 / 64;
  // The mark (40 × 33 of the logo's 64, about its center) centered in what the band leaves.
  const x = width / 2 - 32 * s;
  const y = (height - band) / 2 - 32 * s;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}<rect width="${width}" height="${height}" fill="${TILE}"/>
  <g transform="translate(${x} ${y}) scale(${s})">${tvGlyph}</g>
  <rect y="${height - band}" width="${width}" height="${band}" fill="${fill}"/>
  <text x="${width / 2}" y="${height - band / 2}" dominant-baseline="central" text-anchor="middle" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="${Math.round(band * 0.6)}" font-weight="700" letter-spacing="2" fill="${ink}">${label}</text></svg>`;
}

/**
 * A large TV tile that is square or nearly, a width × height picture: the mark above the wordmark, in the
 * Android app's icon's colors, flat to the edges, as the other apps' tiles there show their names
 * (Samsung's apps bar, Roku's home screen). The stack is drawn in a square as tall as the picture, in its
 * middle.
 */
function named(width, height = width, over = "") {
  const s = height / 512;
  const g = 6; // in the 512 square: the mark (40 × 33 of the logo's 64, from (12, 15.5)) 240 wide, from (136, 72)
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}
  <rect width="${width}" height="${height}" fill="${TILE}"/>
  <g transform="translate(${(width - height) / 2} 0) scale(${s})">
    <g transform="translate(${136 - 12 * g} ${72 - 15.5 * g}) scale(${g})">${tvGlyph}</g>
    <text x="256" y="410" text-anchor="middle" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="128" font-weight="700" letter-spacing="-2" fill="#e9ebef">Pley</text>${over}
  </g></svg>`;
}

/**
 * A band saying [label] in [ink] on [fill] across the top right corner of the 512 square, as a ribbon over
 * a named icon: its middle line from 220 left of the corner to 220 below it. The TV's apps bar rounds the
 * icon's corners, by about a quarter of its width, so the band sits in from the corner: its ends meet the
 * straight edges and the label stays whole, over the back of the mark.
 */
function ribbon(label, fill, ink) {
  const a = 220;
  const band = 76;
  return `
    <g transform="translate(${512 - a / 2} ${a / 2}) rotate(45)">
      <rect x="-300" y="${-band / 2}" width="600" height="${band}" fill="${fill}"/>
      <text x="0" y="0" dominant-baseline="central" text-anchor="middle" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="46" font-weight="700" letter-spacing="3" fill="${ink}">${label}</text>
    </g>`;
}

/**
 * A wide TV tile, as the Android TV app's banner (320 × 180) and the Amazon Appstore's Fire TV icon: the
 * mark in its colors beside the wordmark, centered and about four fifths of the width, as the other apps'
 * tiles fill theirs, on the tile's color with the brand's deep blue glowing from the lower right corner.
 * Other sizes get the same picture scaled to fit, the colors out to the edges.
 */
function banner(width, height) {
  const s = Math.min(width / 320, height / 180);
  const g = 1.75; // the mark (40 × 33 of the logo's 64, from (12, 15.5)) 70 wide, from (70, 56)
  // The lockup, the wordmark from 152: it spans 70 to about 274 across, centered at 172; down, the mark and
  // the wordmark's capitals span 56 to 114, centered at 85 (the y's tail hangs below). Scaled [k] to 250 of
  // the 320, its middle in the middle.
  const k = 250 / 204;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}
  <radialGradient id="corner" cx="${width}" cy="${height}" r="${width * 0.52}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#0369a1" stop-opacity="0.3"/><stop offset="1" stop-color="#0369a1" stop-opacity="0"/>
  </radialGradient>
  <rect width="${width}" height="${height}" fill="${TILE}"/><rect width="${width}" height="${height}" fill="url(#corner)"/>
  <g transform="translate(${(width - 320 * s) / 2} ${(height - 180 * s) / 2}) scale(${s})">
    <g transform="translate(${160 - 172 * k} ${90 - 85 * k}) scale(${k})">
      <g transform="translate(${70 - 12 * g} ${56 - 15.5 * g}) scale(${g})">${tvGlyph}</g>
      <text x="152" y="107" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="63" font-weight="700" letter-spacing="-1" fill="#e9ebef">Pley</text>
    </g>
  </g></svg>`;
}

/**
 * The Amazon Appstore's Fire TV background, 1920 × 1080: the store's words and buttons cover its left
 * and bottom, so the mark stands alone in the top right (the 882 × 448 Amazon keeps clear), on the banner's
 * colors.
 */
function fireTvBackground() {
  const s = 300 / 40; // the mark 300 wide, its middle (32, 32) at (1480, 260)
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080">${defs}
  <radialGradient id="corner" cx="1920" cy="0" r="1100" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#0369a1" stop-opacity="0.3"/><stop offset="1" stop-color="#0369a1" stop-opacity="0"/>
  </radialGradient>
  <rect width="1920" height="1080" fill="${TILE}"/><rect width="1920" height="1080" fill="url(#corner)"/>
  <g transform="translate(${1480 - 32 * s} ${260 - 32 * s}) scale(${s})">${glyph}</g></svg>`;
}

/**
 * The Microsoft Store's pictures for an Xbox app, on the banner's colors: the mark in the middle of the
 * upper two thirds, since the Store may write over the lower one, above the name where it asks for the name
 * (as named()'s, half as large again) and larger without it where it asks for no words.
 */
function xboxStore(width, height, name) {
  const s = 1.5;
  const mark = (g, y) => `<g transform="translate(${-32 * g} ${y - 32 * g}) scale(${g})">${tvGlyph}</g>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}
  <radialGradient id="corner" cx="${width}" cy="${height}" r="${Math.max(width, height) * 0.6}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#0369a1" stop-opacity="0.3"/><stop offset="1" stop-color="#0369a1" stop-opacity="0"/>
  </radialGradient>
  <rect width="${width}" height="${height}" fill="${TILE}"/><rect width="${width}" height="${height}" fill="url(#corner)"/>
  <g transform="translate(${width / 2} ${height / 3}) scale(${s})">${
    name
      ? `${mark(6, -84)}<text y="155" text-anchor="middle" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="128" font-weight="700" letter-spacing="-2" fill="#e9ebef">Pley</text>`
      : mark(8, 0)
  }</g></svg>`;
}

/** Apple TV's icon's back layer, width × height: the banner's colors, without the mark. */
function tvBack(width, height) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">
  <radialGradient id="corner" cx="${width}" cy="${height}" r="${width * 0.52}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#0369a1" stop-opacity="0.3"/><stop offset="1" stop-color="#0369a1" stop-opacity="0"/>
  </radialGradient>
  <rect width="${width}" height="${height}" fill="${TILE}"/><rect width="${width}" height="${height}" fill="url(#corner)"/></svg>`;
}

/**
 * Apple TV's icon's front layer, width × height: the mark alone (33 of the logo's 64 high, about its
 * center) half the height, transparent around it, well inside what the focus effect crops.
 */
function tvFront(width, height) {
  const s = (height * 0.5) / 33;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">${defs}<g transform="translate(${width / 2 - 32 * s} ${height / 2 - 32 * s}) scale(${s})">${tvGlyph}</g></svg>`;
}

/**
 * Apple TV's Top Shelf, width × height: the iPhone app's icon ([icon], its PNG) with the corners iOS gives it,
 * half the height, and the wordmark beside it, the two centered on the banner's colors.
 */
function topShelf(width, height, icon) {
  const side = height * 0.64;
  const font = height * 0.31;
  // The icon's tile is the background's color, so the mark (192 to 832 of the icon's 1024 across) is what
  // shows: the mark and the wordmark (about 1.86 em wide in the system's bold sans), close together, are
  // centered together.
  const mark = side * 0.625;
  const gap = side * 0.09;
  const left = (width - (mark + gap + font * 1.86)) / 2;
  const x = left - side * 0.1875;
  const y = (height - side) / 2;
  return `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 ${width} ${height}">
  <radialGradient id="corner" cx="${width}" cy="${height}" r="${width * 0.52}" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#0369a1" stop-opacity="0.3"/><stop offset="1" stop-color="#0369a1" stop-opacity="0"/>
  </radialGradient>
  <clipPath id="ios"><rect x="${x}" y="${y}" width="${side}" height="${side}" rx="${side * 0.2237}"/></clipPath>
  <rect width="${width}" height="${height}" fill="${TILE}"/><rect width="${width}" height="${height}" fill="url(#corner)"/>
  <image x="${x}" y="${y}" width="${side}" height="${side}" clip-path="url(#ios)" href="data:image/png;base64,${icon.toString("base64")}"/>  <text x="${left + mark + gap}" y="${height / 2 + font * 0.35}" font-family="Roboto, 'Segoe UI', system-ui, sans-serif" font-size="${font}" font-weight="700" letter-spacing="${-font / 63}" fill="#e9ebef">Pley</text></svg>`;
}

/** The logo [inset] of a [size] square's side, in its middle, transparent around it. */
function inset(size, inset) {
  const side = size * inset;
  const placed = logo.replace("<svg", `<svg x="${(size - side) / 2}" y="${(size - side) / 2}" width="${side}" height="${side}"`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}">${placed}</svg>`;
}

/** A splash screen: the logo, a fifth of the height, in the middle of the app's background [bg]. */
function splash(width, height, bg) {
  const size = height / 5;
  const placed = logo.replace("<svg", `<svg x="${(width - size) / 2}" y="${(height - size) / 2}" width="${size}" height="${size}"`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}"><rect width="${width}" height="${height}" fill="${bg}"/>${placed}</svg>`;
}

/** The mark alone in black, [s] of the 64-unit logo about its center, transparent around it: macOS tints it for the menu bar. */
function template(size, s) {
  const t = size / 2 - 32 * s;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}"><g transform="translate(${t} ${t}) scale(${s})">${glyph.replace(/fill="[^"]*"/g, 'fill="#000"')}</g></svg>`;
}

/** Apple's macOS grid: the plate 824 of 1024 at (100, 100), corners about 185, a shadow 10 down. */
const MAC = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">${defs}
  <filter id="shadow" x="-10%" y="-10%" width="120%" height="125%"><feDropShadow dx="0" dy="10" stdDeviation="10" flood-color="#000" flood-opacity="0.3"/></filter>
  <g filter="url(#shadow)"><g transform="translate(100 100) scale(12.875)"><rect width="64" height="64" rx="14.4" fill="${TILE}"/>${tvGlyph}</g></g></svg>`;

/** A .ico of PNG entries, in the order given. */
function ico(images) {
  const head = Buffer.alloc(6 + 16 * images.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(images.length, 4);
  let offset = head.length;
  images.forEach(({ size, png }, i) => {
    const at = 6 + 16 * i;
    head.writeUInt8(size >= 256 ? 0 : size, at);
    head.writeUInt8(size >= 256 ? 0 : size, at + 1);
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(png.length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += png.length;
  });
  return Buffer.concat([head, ...images.map((i) => i.png)]);
}

/** A .icns of PNG chunks. */
function icns(chunks) {
  const parts = chunks.map(({ type, png }) => {
    const head = Buffer.alloc(8);
    head.write(type, 0, "ascii");
    head.writeUInt32BE(png.length + 8, 4);
    return Buffer.concat([head, png]);
  });
  const body = Buffer.concat(parts);
  const head = Buffer.alloc(8);
  head.write("icns", 0, "ascii");
  head.writeUInt32BE(body.length + 8, 4);
  return Buffer.concat([head, body]);
}

/**
 * A pixel's color within Roku's broadcast-safe range, which Roku's
 * certification (6.4) asks of its store artwork and splash screen
 * (apps/roku/scripts/broadcast-safe.mjs): [r, g, b] in, [r, g, b] out.
 */
const safeColors = new Map();
function broadcastSafePixel(r, g, b) {
  const hex = "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("");
  if (!safeColors.has(hex)) {
    const safe = broadcastSafe(hex);
    safeColors.set(hex, [1, 3, 5].map((at) => parseInt(safe.slice(at, at + 2), 16)));
  }
  return safeColors.get(hex);
}

/**
 * An opaque PNG from the browser (8-bit RGB or RGBA) again as a 24-bit RGB
 * PNG marked 72 dpi, as Samsung asks for its icons. Refuses a picture with
 * any pixel that isn't opaque, rather than dropping it. With [pixel], each
 * pixel's color goes through it (Roku's broadcastSafePixel).
 */
function rgb72(png, pixel = null) {
  let at = 8;
  let width = 0;
  let height = 0;
  let channels = 0;
  const data = [];
  while (at < png.length) {
    const length = png.readUInt32BE(at);
    const type = png.toString("ascii", at + 4, at + 8);
    const body = png.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      if (body[8] !== 8 || body[12] !== 0 || (body[9] !== 2 && body[9] !== 6)) throw new Error("expected an 8-bit RGB or RGBA PNG, not interlaced");
      channels = body[9] === 6 ? 4 : 3;
    }
    if (type === "IDAT") data.push(body);
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(data));
  const stride = width * channels;
  const pixels = Buffer.alloc(stride * height);
  // Each row undoes its filter (PNG has five), from the rows above it.
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const left = x >= channels ? pixels[y * stride + x - channels] : 0;
      const up = y > 0 ? pixels[(y - 1) * stride + x] : 0;
      const corner = x >= channels && y > 0 ? pixels[(y - 1) * stride + x - channels] : 0;
      const p = left + up - corner;
      const [dl, du, dc] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - corner)];
      const paeth = dl <= du && dl <= dc ? left : du <= dc ? up : corner;
      const predicted = [0, left, up, (left + up) >> 1, paeth][filter];
      pixels[y * stride + x] = (raw[y * (stride + 1) + 1 + x] + predicted) & 255;
    }
  }
  if (channels === 4) {
    for (let i = 3; i < pixels.length; i += 4) if (pixels[i] !== 255) throw new Error("a picture meant to be opaque has see-through pixels");
  }
  if (pixel) {
    for (let i = 0; i < width * height; i++) {
      const at = i * channels;
      const [r, g, b] = pixel(pixels[at], pixels[at + 1], pixels[at + 2]);
      pixels[at] = r;
      pixels[at + 1] = g;
      pixels[at + 2] = b;
    }
  }
  // RGB rows, each as differences from the pixel on its left (filter 1), which suits flat color.
  const rowBytes = width * 3 + 1;
  const rows = Buffer.alloc(rowBytes * height);
  for (let y = 0; y < height; y++) {
    rows[y * rowBytes] = 1;
    for (let x = 0; x < width; x++) {
      for (let c = 0; c < 3; c++) {
        const v = pixels[y * stride + x * channels + c];
        const left = x > 0 ? pixels[y * stride + (x - 1) * channels + c] : 0;
        rows[y * rowBytes + 1 + x * 3 + c] = (v - left) & 255;
      }
    }
  }
  const chunk = (type, body) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(body.length, 0);
    head.write(type, 4, "ascii");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), body])), 0);
    return Buffer.concat([head, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  // 72 dpi: 2835 pixels a meter.
  const phys = Buffer.alloc(9);
  phys.writeUInt32BE(2835, 0);
  phys.writeUInt32BE(2835, 4);
  phys[8] = 1;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("pHYs", phys),
    chunk("IDAT", deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const r = await renderer();
try {
  const web = join(root, "apps/web/public");
  // Chrome fits the 80 % safe circle to Android's 66 dp safe zone: at 7.449 the mark is the native app's.
  writeFileSync(join(web, "icon-maskable-512.png"), await r.png(maskable(512, 7.449), 512));
  writeFileSync(join(web, "favicon-32.png"), await r.png(logo, 32));
  for (const size of [192, 512]) writeFileSync(join(web, `icon-${size}.png`), await r.png(logo, size));
  writeFileSync(join(web, "apple-touch-icon.png"), rgb72(await r.png(maskable(180, 180 / 64), 180)));

  const icons = join(root, "apps/desktop/src-tauri/icons");
  const windows = [];
  for (const size of [32, 16, 20, 24, 40, 48, 64, 128, 256]) windows.push({ size, png: await r.png(logo, size) });
  writeFileSync(join(icons, "icon.ico"), ico(windows));
  for (const [name, size] of [["32x32.png", 32], ["128x128.png", 128], ["128x128@2x.png", 256], ["icon.png", 512]]) {
    writeFileSync(join(icons, name), await r.png(logo, size));
  }

  // The server's and the transcoder's programs (and the installer's), smallest first; the tray's.
  const programs = [];
  for (const size of [16, 20, 24, 32, 40, 48, 64, 128, 256]) programs.push({ size, png: await r.png(logo, size) });
  for (const app of ["server", "transcoder"]) writeFileSync(join(root, `apps/${app}/assets/pley.ico`), ico(programs));
  const tray = join(root, "apps/server/assets");
  for (const size of [32, 64]) writeFileSync(join(tray, `tray-${size}.png`), await r.png(logo, size));
  writeFileSync(join(tray, "tray-template.png"), await r.png(template(64, 1.5), 64));

  const mac = {};
  for (const size of [16, 32, 64, 128, 256, 512, 1024]) mac[size] = await r.png(MAC, size);
  const macIcon = icns([
    { type: "icp4", png: mac[16] },
    { type: "icp5", png: mac[32] },
    { type: "icp6", png: mac[64] },
    { type: "ic07", png: mac[128] },
    { type: "ic08", png: mac[256] },
    { type: "ic09", png: mac[512] },
    { type: "ic10", png: mac[1024] },
    { type: "ic11", png: mac[32] },
    { type: "ic12", png: mac[64] },
    { type: "ic13", png: mac[256] },
    { type: "ic14", png: mac[512] },
  ]);
  writeFileSync(join(icons, "icon.icns"), macIcon);
  writeFileSync(join(root, "apps/server/assets/pley.icns"), macIcon);

  // Apple's: iPhone and iPad round the full-bleed picture themselves, as the web app's apple-touch-icon;
  // the Mac's are icon.icns's, one file for each size and scale the asset catalog names.
  const apple = join(root, "apps/apple");
  const appIcon = join(apple, "Pley/Assets.xcassets/AppIcon.appiconset");
  writeFileSync(join(appIcon, "icon-1024.png"), rgb72(await r.png(maskable(1024, 1024 / 64, tvGlyph), 1024)));
  for (const size of [16, 32, 128, 256, 512]) {
    writeFileSync(join(appIcon, `mac-${size}.png`), mac[size]);
    writeFileSync(join(appIcon, `mac-${size}@2x.png`), mac[size * 2]);
  }
  // Apple TV's: the layers at each size the brand assets ask for, the back opaque; the Top Shelf's the iPhone
  // icon beside the wordmark.
  const iphoneIcon = readFileSync(join(appIcon, "icon-1024.png"));
  const tv = join(apple, "tvOS/Assets.xcassets/App Icon & Top Shelf Image.brandassets");
  for (const [stack, sizes] of [["App Icon", [[400, 240, ""], [800, 480, "@2x"]]], ["App Icon - App Store", [[1280, 768, ""]]]]) {
    for (const [width, height, scale] of sizes) {
      const layer = (name) => join(tv, `${stack}.imagestack`, `${name}.imagestacklayer`, "Content.imageset");
      writeFileSync(join(layer("Back"), `back${scale}.png`), rgb72(await r.png(tvBack(width, height), width, height)));
      writeFileSync(join(layer("Front"), `front${scale}.png`), await r.png(tvFront(width, height), width, height));
    }
  }
  for (const [set, width] of [["Top Shelf Image", 1920], ["Top Shelf Image Wide", 2320]]) {
    for (const scale of [1, 2]) {
      const [w, h] = [width * scale, 720 * scale];
      writeFileSync(join(tv, `${set}.imageset`, `top-shelf${scale === 2 ? "@2x" : ""}.png`), rgb72(await r.png(topShelf(w, h, iphoneIcon), w, h)));
    }
  }

  // Samsung's, square as the TV's apps bar draws its other apps. The native app's with the name, as
  // theirs have it; the web app's and a native profiling build's marked, as all three may be on one TV.
  const tizen = join(root, "apps/tizen/assets");
  writeFileSync(join(tizen, "icon.png"), rgb72(await r.png(labelled(512, 512, "WEB", "#0284c7", "#ffffff"), 512, 512)));
  const native = join(root, "apps/tizen-native/src/Pley.Tv.Tizen");
  writeFileSync(join(native, "shared/res/icon.png"), rgb72(await r.png(named(512), 512, 512)));
  writeFileSync(join(native, "icon-debug.png"), rgb72(await r.png(named(512, 512, ribbon("DEBUG", "#facc15", "#0a1622")), 512, 512)));

  // LG's: the native Samsung app's icon, the mark above the name, as the TV's apps bar shows the
  // others' names; and the launch picture with the mark's middle (32, 32 of the logo's 64) in the
  // middle, 200 px wide.
  const webos = join(root, "apps/webos/assets");
  writeFileSync(join(webos, "icon.png"), rgb72(await r.png(named(80), 80, 80)));
  writeFileSync(join(webos, "largeIcon.png"), rgb72(await r.png(named(130), 130, 130)));
  writeFileSync(join(webos, "splash.png"), rgb72(await r.png(onTile(1920, 1080, 5, 960 - 32 * 5, 540 - 32 * 5), 1920, 1080)));

  // The Xbox app's, named as Windows picks them by (docs/XBOX.md): the tiles with the name as the TVs'
  // icons have it, the ones too small for it with the mark alone, and LG's launch picture, its mark 100
  // of the 960 units across that a TV is. A computer shows the small icon unplated in its taskbar.
  const xbox = join(root, "apps/xbox/package/pictures");
  mkdirSync(xbox, { recursive: true });
  const xboxPictures = [
    ["StoreLogo", 50, 50, (w) => maskable(w, w / 64, tvGlyph)],
    ["Square44x44Logo", 44, 44, (w) => maskable(w, w / 64, tvGlyph)],
    ["Square71x71Logo", 71, 71, (w) => maskable(w, w / 64, tvGlyph)],
    ["Square150x150Logo", 150, 150, (w) => named(w)],
    ["Square310x310Logo", 310, 310, (w) => named(w)],
    ["Wide310x150Logo", 310, 150, (w, h) => banner(w, h)],
    ["SplashScreen", 620, 300, (w, h) => onTile(w, h, w / 248, w / 2 - (32 * w) / 248, h / 2 - (32 * w) / 248)],
  ];
  for (const [name, width, height, draw] of xboxPictures) {
    for (const scale of [100, 125, 150, 200, 400]) {
      const [w, h] = [width, height].map((side) => Math.round((side * scale) / 100));
      writeFileSync(join(xbox, `${name}.scale-${scale}.png`), rgb72(await r.png(draw(w, h), w, h)));
    }
  }
  for (const size of [16, 24, 32, 48, 256]) {
    const small = join(xbox, `Square44x44Logo.targetsize-${size}`);
    writeFileSync(`${small}.png`, rgb72(await r.png(maskable(size, size / 64, tvGlyph), size)));
    writeFileSync(`${small}_altform-unplated.png`, await r.png(logo, size));
  }

  // Kodi's: the favicon's mark where it is, in the Android icon's colors, without the rounded corners; the fanart a JPEG (Kodi's
  // checker takes up to 1000 KB).
  const kodi = join(root, "apps/kodi/plugin.video.pley/resources");
  writeFileSync(join(kodi, "icon.png"), rgb72(await r.png(maskable(512, 8, tvGlyph), 512)));
  writeFileSync(join(kodi, "fanart.jpg"), await r.jpeg(banner(1920, 1080), 1920, 1080, 90));

  // Roku's home screen tiles (its store artwork) and splash screens on Midnight's background, as the
  // manifest's splash_color: every pixel within the broadcast-safe range Roku's certification asks of
  // them (broadcastSafePixel), which apps/roku/scripts/broadcast-check.mjs holds them to.
  const roku = join(root, "apps/roku/images");
  writeFileSync(join(roku, "icon_focus_fhd.png"), rgb72(await r.png(named(540, 405), 540, 405), broadcastSafePixel));
  writeFileSync(join(roku, "icon_focus_hd.png"), rgb72(await r.png(named(290, 218), 290, 218), broadcastSafePixel));
  for (const [name, width, height] of [["splash_fhd.png", 1920, 1080], ["splash_hd.png", 1280, 720], ["splash_sd.png", 720, 480]]) {
    writeFileSync(join(roku, name), rgb72(await r.png(splash(width, height, "#0b0d10"), width, height), broadcastSafePixel));
  }
  // The Android TV app's banner, sharp on a 4K TV's home screen too.
  const res = join(root, "apps/android/app/src/main/res");
  for (const [density, scale] of [["xhdpi", 1], ["xxhdpi", 1.5], ["xxxhdpi", 2]]) {
    const [width, height] = [320 * scale, 180 * scale];
    mkdirSync(join(res, `drawable-${density}`), { recursive: true });
    writeFileSync(join(res, `drawable-${density}`, "tv_banner.png"), rgb72(await r.png(banner(width, height), width, height)));
  }
  // The stores': Google Play rounds the square icon's corners itself, so the mark sits as on the
  // Android app's adaptive icon; the feature graphic and TV banner are the banner, opaque.
  const stores = join(root, "deploy/stores");
  writeFileSync(join(stores, "icon-512.png"), await r.png(maskable(512, 7.449), 512));
  writeFileSync(join(stores, "icon-114.png"), rgb72(await r.png(maskable(114, (114 / 512) * 7.449), 114)));
  writeFileSync(join(stores, "feature-graphic-1024x500.png"), rgb72(await r.png(banner(1024, 500), 1024, 500)));
  writeFileSync(join(stores, "tv-banner-1280x720.png"), rgb72(await r.png(banner(1280, 720), 1280, 720)));
  writeFileSync(join(stores, "fire-tv-background-1920x1080.jpg"), await r.jpeg(fireTvBackground(), 1920, 1080, 90));
  // The Microsoft Store's, PNGs all: Partner Center's names for them are in deploy/stores/README.md.
  const microsoft = join(stores, "xbox");
  mkdirSync(microsoft, { recursive: true });
  writeFileSync(join(microsoft, "tile-300x300.png"), rgb72(await r.png(maskable(300, 300 / 64, tvGlyph), 300)));
  for (const [picture, width, height, name] of [
    ["poster", 720, 1080, true],
    ["box-art", 1080, 1080, true],
    ["titled-hero", 1920, 1080, true],
    ["hero", 1920, 1080, false],
    ["square", 1080, 1080, false],
  ]) {
    const file = join(microsoft, `${picture}-${width}x${height}.png`);
    writeFileSync(file, rgb72(await r.png(xboxStore(width, height, name), width, height)));
  }
  // Inno Setup's square in the top right of the installer's pages, at 100 to 250 % (its help's
  // WizardSmallImageFile): the logo flush in it would touch the window's edge, so it's inset.
  const setup = join(root, "deploy/windows");
  for (const size of [58, 77, 97, 116, 124, 143, 159]) writeFileSync(join(setup, `setup-small-${size}.png`), await r.png(inset(size, 0.7), size));
  console.log("rendered the web's icons and PNG favicon, the desktop's PNGs, .ico and .icns, the server's and transcoder's .ico and the tray's, the Apple apps' icons and Top Shelf pictures, the Samsung and LG apps' icons and LG's splash, the Xbox app's pictures, Kodi's icon and fanart, Roku's icons and splash screens, the Android TV banner, the stores' pictures, and the Windows installer's");
} finally {
  r.close();
}
