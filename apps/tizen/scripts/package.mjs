// Packs dist/ into out/pley.wgt with Samsung's Tizen CLI, signed with a
// security profile: PLEY_TIZEN_PROFILE (default "pley-dev"). A TV in
// developer mode, and Samsung's TV emulator, install only packages signed
// with a Samsung certificate (made in Tizen's Certificate Manager with a
// Samsung account); a generic Tizen author certificate packages it for
// everything else. The CLI is found on PATH, or in TIZEN_STUDIO.
// --unsigned zips dist/ into out/pley-unsigned.wgt with no signature: the
// release's package, which whoever installs it signs with their own Samsung
// certificate, as the native app's is. It needs no Tizen CLI.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, sep } from "node:path";
import { crc32, deflateRawSync } from "node:zlib";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(root, "dist");
const out = join(root, "out");
const profile = process.env.PLEY_TIZEN_PROFILE ?? "pley-dev";
const unsigned = process.argv.includes("--unsigned");
const win = process.platform === "win32";
const studio = process.env.TIZEN_STUDIO;
const cli = studio ? join(studio, "tools", "ide", "bin", win ? "tizen.bat" : "tizen") : win ? "tizen.bat" : "tizen";
if (!unsigned && studio && !existsSync(cli)) {
  console.error(`No Tizen CLI at ${cli}`);
  process.exit(1);
}
mkdirSync(out, { recursive: true });
// A package from an earlier run would end up inside this one.
for (const f of readdirSync(dist)) if (f.endsWith(".wgt")) rmSync(join(dist, f));

if (unsigned) {
  writeFileSync(join(out, "pley-unsigned.wgt"), zip(dist));
  console.log("out/pley-unsigned.wgt (not signed)");
  process.exit(0);
}

const args = ["package", "-t", "wgt", "-s", profile, "--", dist];
// Windows runs the CLI's .bat through cmd.
if (win) execFileSync("cmd.exe", ["/d", "/c", cli].concat(args), { stdio: "inherit" });
else execFileSync(cli, args, { stdio: "inherit" });
// The CLI writes the package into dist/; it goes to out/ as pley.wgt.
const wgt = readdirSync(dist)
  .filter((f) => f.endsWith(".wgt"))
  .map((f) => join(dist, f))
  .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!wgt) {
  console.error("The Tizen CLI made no .wgt");
  process.exit(1);
}
copyFileSync(wgt, join(out, "pley.wgt"));
console.log(`out/pley.wgt (signed with the "${profile}" profile)`);

// A .wgt is a zip of the app's folder. Its files go in sorted, dated
// 1980-01-01, so the same dist/ always makes the same package.
function zip(dir) {
  const names = readdirSync(dir, { recursive: true })
    .map(String)
    .filter((f) => statSync(join(dir, f)).isFile())
    .map((f) => f.split(sep).join("/"))
    .sort();
  const date = (0 << 9) | (1 << 5) | 1;
  const parts = [];
  const central = [];
  let offset = 0;
  for (const name of names) {
    const data = readFileSync(join(dir, name));
    const packed = deflateRawSync(data, { level: 9 });
    const path = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4); // version needed: deflate
    local.writeUInt16LE(0x0800, 6); // names are UTF-8
    local.writeUInt16LE(8, 8); // deflate
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(date, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(packed.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(path.length, 26);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4); // made by: MS-DOS attributes
    entry.writeUInt16LE(20, 6);
    entry.writeUInt16LE(0x0800, 8);
    entry.writeUInt16LE(8, 10);
    entry.writeUInt16LE(0, 12);
    entry.writeUInt16LE(date, 14);
    entry.writeUInt32LE(crc, 16);
    entry.writeUInt32LE(packed.length, 20);
    entry.writeUInt32LE(data.length, 24);
    entry.writeUInt16LE(path.length, 28);
    entry.writeUInt32LE(offset, 42);
    parts.push(local, path, packed);
    central.push(entry, path);
    offset += local.length + path.length + packed.length;
  }
  const size = central.reduce((n, b) => n + b.length, 0);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(names.length, 8);
  end.writeUInt16LE(names.length, 10);
  end.writeUInt32LE(size, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, ...central, end]);
}
