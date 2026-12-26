// bun test ./scripts: the Xbox app's Store listing (deploy/stores/xbox), held to what Partner Center takes.

import { describe, expect, test } from "bun:test";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "./version.mjs";

const stores = join(ROOT, "deploy", "stores");
const read = (...path) => readFileSync(join(ROOT, ...path), "utf8");

/** A listing's sections by their headings, each its lines without the blank ones and the list markers. */
function listing(language) {
  const [, ...parts] = read("deploy", "stores", "xbox", "listing", `${language}.md`).split(/^## /m);
  return Object.fromEntries(
    parts.map((part) => {
      const [heading, ...lines] = part.split("\n").filter(Boolean);
      return [heading, lines.map((line) => line.replace(/^(- |\d+\. )/, ""))];
    }),
  );
}

/** A PNG's width and height. */
const size = (file) => [16, 20].map((at) => readFileSync(file).readUInt32BE(at));

const languages = [...read("apps", "xbox", "package", "AppxManifest.xml").matchAll(/<Resource Language="([^"]+)"/g)].map(
  (match) => match[1],
);
const screenshots = readdirSync(join(stores, "screenshots")).filter((file) => file.startsWith("xbox-"));

describe("the Xbox app's Store listing", () => {
  test("is there in each of the app's languages, and in no other", () => {
    const files = readdirSync(join(stores, "xbox", "listing")).map((file) => file.replace(/\.md$/, ""));
    expect(files.sort()).toEqual([...languages].sort());
  });

  test.each(languages)("fits the Store in %s", (language) => {
    const texts = listing(language);
    expect(Object.keys(texts)).toEqual(["Short description", "Description", "Features", "Screenshots"]);
    const [short, ...more] = texts["Short description"];
    expect(more).toEqual([]);
    expect(short.length).toBeLessThan(270);
    expect(texts.Description.join("\n\n").length).toBeLessThan(10_000);
    expect(texts.Features.length).toBe(listing("en").Features.length);
    expect(texts.Features.length).toBeLessThanOrEqual(20);
    for (const line of [...texts.Features, ...texts.Screenshots]) expect(line.length).toBeLessThanOrEqual(200);
    expect(texts.Screenshots.length).toBe(screenshots.length);
    // The Store takes no addresses in a description: the website has its own field.
    expect(texts.Description.join("\n")).not.toMatch(/https?:|www\./);
    // Its first line says that the app needs a server, and its last where the source code is.
    expect(texts.Description[0]).toMatch(/Pley.*Docker/);
    expect(texts.Description.at(-1)).toMatch(/AGPL.*pley-media-server\/pley/);
  });

  test("has pictures of the sizes their names and the Store say", () => {
    for (const file of readdirSync(join(stores, "xbox")).filter((name) => name.endsWith(".png")))
      expect(`${file} ${size(join(stores, "xbox", file)).join("x")}`).toBe(`${file} ${file.match(/(\d+x\d+)\.png$/)[1]}`);
    expect(screenshots.length).toBeGreaterThanOrEqual(4);
    for (const file of screenshots) expect(size(join(stores, "screenshots", file))).toEqual([1920, 1080]);
  });
});
