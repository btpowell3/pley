#!/usr/bin/env bun
// Pley's HTTP API as one OpenAPI description, joined from the files in
// apps/server/openapi: openapi.yaml, what every area shares, and a file for
// each area. The website's API pages are made from the joined file.
//
//   bun scripts/openapi.mjs openapi.json               writes the joined description
//   bun scripts/openapi.mjs --check                    lists what is wrong with the files, and fails if anything
//   bun scripts/openapi.mjs --check --only live.yaml   ...with one file, while others are unfinished
//
// The check reads the routes and who may call them from the server's sources
// and needs no build. Whether the server answers what the files say is for its
// tests (apps/server/tests/openapi.rs).

import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT, versionOf } from "./version.mjs";

const FOLDER = "apps/server/openapi";
const SHARED = "openapi.yaml";
/** The files, in the order their paths and schemas are joined. */
const FILES = [
  SHARED,
  "account.yaml",
  "oauth.yaml",
  "users.yaml",
  "libraries.yaml",
  "collections.yaml",
  "items.yaml",
  "browse.yaml",
  "playlists.yaml",
  "requests.yaml",
  "playback.yaml",
  "sessions.yaml",
  "live.yaml",
  "system.yaml",
  "import.yaml",
];
const ROUTES = "apps/server/src/api/mod.rs";
const SCOPES = "apps/server/src/auth/scopes.rs";
const CLASSES = "apps/server/tests/app_tokens.rs";

/** Described though it isn't under /api. */
const METADATA = "GET /.well-known/oauth-authorization-server";
/** The one `server` route that isn't for administrators alone. */
const SERVER_FOR_EVERYONE = "GET /api/ratings/systems";

const METHODS = ["get", "post", "put", "patch", "delete"];
const TYPES = ["string", "integer", "number", "boolean", "array", "object", "null"];
const KEYWORDS = [
  "$ref", "type", "properties", "required", "items", "enum", "const", "allOf", "oneOf", "discriminator", "additionalProperties",
  "minimum", "maximum", "description", "title", "format", "default", "deprecated", "examples",
];
/** What to write instead of a keyword the server's tests don't know. */
const INSTEAD = {
  anyOf: "oneOf",
  example: "examples, a list",
  nullable: 'type: [string, "null"]',
  minLength: "the description",
  maxLength: "the description",
  pattern: "the description",
  minItems: "the description",
  maxItems: "the description",
  uniqueItems: "the description",
};

const read = (path) => readFileSync(join(ROOT, path), "utf8");
const isMap = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
const entries = (value) => (isMap(value) ? Object.entries(value) : []);

// ------------------------------------------------------------------ the files

const problems = [];
const files = new Map();

/**
 * Notes what is wrong at `path` (the keys that lead to it) in `file`;
 * `later`: a file that isn't finished yet may put it right.
 */
function report(file, path, text, later = false) {
  const lines = files.get(file)?.lines;
  let line = 1;
  for (let end = path.length; lines && end > 0; end--) {
    const found = lines.get(path.slice(0, end).join("\n"));
    if (found) {
      line = found;
      break;
    }
  }
  problems.push({ file, line, text, later });
}

/**
 * The line of every key of a YAML file, by the keys that lead to it. On the
 * way, what the parser lets through and shouldn't: a key a mapping has twice
 * (it takes the last), and words other tools read as something else.
 */
function scan(file, text) {
  const lines = new Map();
  const found = [];
  const open = []; // the mappings and lists around a line, each with its column
  let block = -1; // the column of the key whose block of text is running
  for (const [i, line] of text.split("\n").entries()) {
    let column = line.search(/\S/);
    if (column < 0 || line[column] === "#" || (block >= 0 && column > block)) continue;
    block = -1;
    let rest = line.slice(column);
    const item = rest.startsWith("- ");
    /** The container at this column: the one open there, or a new one below the last key. */
    const container = (list) => {
      while (open.length && open.at(-1).column > column) open.pop();
      if (!list && open.at(-1)?.column === column && open.at(-1).list) open.pop();
      const top = open.at(-1);
      if (top?.column !== column || top.list !== list) {
        open.push({ column, list, path: top ? [...top.path, top.last] : [], last: -1, seen: new Set() });
      }
      return open.at(-1);
    };
    while (/^-(\s|$)/.test(rest)) {
      const list = container(true);
      list.last++;
      lines.set([...list.path, list.last].join("\n"), i + 1);
      block = column;
      const next = rest.slice(1).search(/\S/);
      if (next < 0) break;
      column += next + 1;
      rest = rest.slice(next + 1);
    }
    const key = rest.match(/^("(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[^\s"'#[\]{},&*!|>%@`-].*?):(?=\s|$)/);
    let value = rest;
    if (key) {
      const map = container(false);
      map.last = key[1].replace(/^(["'])(.*)\1$/, "$2");
      const path = [...map.path, map.last].join("\n");
      if (map.seen.has(map.last)) found.push([i + 1, `\`${map.last}\` is here twice`]);
      map.seen.add(map.last);
      if (!lines.has(path)) lines.set(path, i + 1);
      block = column;
      value = rest.slice(key[0].length).trim();
    }
    if (!/^[|>][+-]?\d?\s*$/.test(value)) block = -1;
    if (key && /^[^"'[{|>].*\s#/.test(value)) found.push([i + 1, "the text after ` #` is a comment: quote all of it"]);
    if (!key && !item) continue;
    const bare = value.replace(/"(?:[^"\\]|\\.)*"|'(?:[^']|'')*'/g, '""');
    const word = bare.match(/^(on|off|yes|no)$/i) ?? (/^[[{]/.test(bare) && bare.match(/[[{,:]\s*(on|off|yes|no)\s*(?=[,\]}])/i));
    if (word) found.push([i + 1, `quote "${word[1]}": some tools read it as true or false`]);
  }
  for (const [line, text] of found) problems.push({ file, line, text, later: false });
  return lines;
}

/** The parser doesn't say where a mistake is: after the longest start of the file that it reads. */
function lineOfMistake(text) {
  const lines = text.split("\n");
  for (let end = lines.length - 1; end > 0; end--) {
    try {
      Bun.YAML.parse(lines.slice(0, end).join("\n"));
      return end + 1;
    } catch {}
  }
  return 1;
}

function readFiles() {
  for (const name of FILES) {
    let text;
    try {
      text = read(`${FOLDER}/${name}`);
    } catch {
      problems.push({ file: name, line: 1, text: "there is no such file", later: false });
      continue;
    }
    let doc;
    try {
      doc = Bun.YAML.parse(text);
    } catch (err) {
      problems.push({ file: name, line: lineOfMistake(text), text: err.message, later: false });
      continue;
    }
    if (!isMap(doc)) {
      problems.push({ file: name, line: 1, text: "it isn't one mapping", later: false });
      continue;
    }
    files.set(name, { doc, lines: scan(name, text) });
  }
  for (const name of readdirSync(join(ROOT, FOLDER))) {
    if (!FILES.includes(name)) problems.push({ file: name, line: 1, text: "scripts/openapi.mjs doesn't list this file", later: false });
  }
}

/** Every path and shared part by name, with its file; a name two files have is a problem. */
const paths = new Map();
const components = { schemas: new Map(), responses: new Map(), parameters: new Map() };

function collect() {
  const add = (map, file, path, name, value) => {
    const other = map.get(name);
    if (other) report(file, path, `\`${name}\` is in ${other.file} too`);
    else map.set(name, { file, value });
  };
  for (const [file, { doc }] of files) {
    for (const key of Object.keys(doc)) {
      if (file !== SHARED && key !== "paths" && key !== "components") report(file, [key], `\`${key}\` goes in ${SHARED}`);
    }
    for (const key of Object.keys(doc.components ?? {})) {
      if (file !== SHARED && key !== "schemas") report(file, ["components", key], `\`components.${key}\` goes in ${SHARED}`);
    }
    for (const [path, value] of entries(doc.paths)) add(paths, file, ["paths", path], path, value);
    for (const kind of Object.keys(components)) {
      for (const [name, value] of entries(doc.components?.[kind])) add(components[kind], file, ["components", kind, name], name, value);
    }
  }
}

function joined() {
  const { doc } = files.get(SHARED);
  const of = (map) => Object.fromEntries([...map].map(([name, { value }]) => [name, value]));
  const { info, components: shared, paths: _, ...rest } = doc;
  return {
    openapi: rest.openapi,
    info: { ...info, "x-server-version": versionOf("server") },
    ...rest,
    paths: of(paths),
    components: { ...shared, schemas: of(components.schemas) },
  };
}

// ------------------------------------------------------------------ the server's routes

/** The routes of api/mod.rs, "GET /api/health" → its line, read as tests/app_tokens.rs reads them. */
function readRoutes() {
  const source = read(ROUTES);
  const start = source.indexOf("let api = Router::new()");
  const block = source.slice(start, source.indexOf(".fallback(", start));
  const routes = new Map();
  for (const call of block.matchAll(/\.route\(\s*"([^"]+)"/g)) {
    const from = call.index + call[0].length;
    let depth = 1;
    let end = from;
    for (; depth > 0; end++) depth += { "(": 1, ")": -1 }[block[end]] ?? 0;
    const line = source.slice(0, start + call.index).split("\n").length;
    for (const method of block.slice(from, end).matchAll(/[,.]\s*(get|post|put|patch|delete)\(/g)) {
      routes.set(`${method[1].toUpperCase()} /api${call[1]}`, line);
    }
  }
  if (routes.size < 200) throw new Error(`${ROUTES}: only ${routes.size} routes read`);
  return routes;
}

/** Who may call each route, "GET /api/me" → what its `security` says, from APP_ROUTES and the classes of tests/app_tokens.rs. */
function readSecurity() {
  const session = { session: [] };
  const admin = { session: ["admin"] };
  const security = new Map([[METADATA, []]]);
  const table = (path, name) => {
    const source = read(path);
    const start = source.search(new RegExp(`const ${name}: `));
    if (start < 0) throw new Error(`${path}: no ${name}`);
    return source.slice(start, source.indexOf("\n];", start));
  };
  for (const [name, value] of [["PUBLIC", []], ["FIRST_PARTY", [session]], ["ADMIN", [admin]], ["COOKIE_ONLY", [{ page: [] }]]]) {
    for (const [, method, path] of table(CLASSES, name).matchAll(/\("([A-Z]+)",\s*"([^"]+)"\)/g)) security.set(`${method} ${path}`, value);
  }
  const app = /\(\s*"([A-Z]+)",\s*"([^"]+)",\s*(?:AnyApp|Need::(?:Scope|Either)\((\w+)(?:,\s*(\w+))?\)),?\s*\)/g;
  for (const [, method, path, one, other] of table(SCOPES, "APP_ROUTES").matchAll(app)) {
    const route = `${method} ${path}`;
    const scopes = [one, other].filter(Boolean).map((scope) => scope.toLowerCase());
    const administrators = !other && ["approvals", "server"].includes(scopes[0]) && route !== SERVER_FOR_EVERYONE;
    const apps = scopes.length ? scopes.map((scope) => ({ app: [scope] })) : [{ app: [] }];
    security.set(route, [administrators ? admin : session, ...apps]);
  }
  return security;
}

/** `security` as the files write it. */
const written = (security) =>
  `[${security.map((s) => `{${entries(s).map(([name, scopes]) => `${name}: [${[scopes].flat().join(", ")}]`).join(", ")}}`).join(", ")}]`;

// ------------------------------------------------------------------ examples

/** What a reference leads to, or undefined. */
function target(ref) {
  const [, kind, name] = String(ref).match(/^#\/components\/(schemas|responses|parameters)\/([^/]+)$/) ?? [];
  return components[kind]?.get(name)?.value;
}

const typeOf = (value) => (value === null ? "null" : Array.isArray(value) ? "array" : typeof value);
const isType = (value, type) => (type === "integer" ? Number.isInteger(value) : typeOf(value) === type);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** The one of `oneOf`'s schemas that `value` is of: by its discriminator, or the one beside `null`. */
function chosen(schema, value) {
  if (value === null) return schema.oneOf.find((s) => s?.type === "null");
  if (!schema.discriminator) return schema.oneOf.find((s) => s?.type !== "null");
  const ref = schema.discriminator.mapping?.[value?.[schema.discriminator.propertyName]];
  return ref && { $ref: ref };
}

/** The fields `schema` describes of an object, or null when it takes any. */
function fields(schema, value) {
  if (!isMap(schema) || schema.additionalProperties) return null;
  const names = new Set(Object.keys(schema.properties ?? {}));
  const parts = [...(schema.allOf ?? [])];
  if (schema.$ref) parts.push(target(schema.$ref));
  if (schema.oneOf) parts.push(chosen(schema, value));
  for (const part of parts) {
    const more = fields(part, value);
    if (!more) return null;
    for (const name of more) names.add(name);
  }
  return names;
}

/** Checks `value` as the server's tests check an answer: a field `schema` doesn't describe is wrong too. */
function check(value, schema, at, wrong) {
  matches(value, schema, at, wrong);
  if (!isMap(value)) return;
  const known = fields(schema, value);
  for (const name of Object.keys(value)) {
    if (known && !known.has(name)) wrong(`${at}: "${name}" isn't described`);
  }
}

function matches(value, schema, at, wrong) {
  if (!isMap(schema)) return;
  if (schema.$ref) matches(value, target(schema.$ref), at, wrong);
  for (const part of schema.allOf ?? []) matches(value, part, at, wrong);
  if (Array.isArray(schema.oneOf)) {
    const one = chosen(schema, value);
    if (one) matches(value, one, at, wrong);
    else wrong(`${at}: none of the schemas in \`oneOf\` is for ${JSON.stringify(value)}`);
  }
  const types = [schema.type ?? []].flat();
  if (types.length && !types.some((type) => isType(value, type))) return wrong(`${at}: ${JSON.stringify(value)} isn't ${types.join(" or ")}`);
  if (Array.isArray(schema.enum) && !schema.enum.some((one) => same(one, value))) wrong(`${at}: ${JSON.stringify(value)} isn't in \`enum\``);
  if ("const" in schema && !same(schema.const, value)) wrong(`${at}: ${JSON.stringify(value)} isn't ${JSON.stringify(schema.const)}`);
  if (typeof value === "number" && (value < schema.minimum || value > schema.maximum)) wrong(`${at}: ${value} is out of range`);
  if (Array.isArray(value) && schema.items) {
    for (const [i, one] of value.entries()) check(one, schema.items, `${at}/${i}`, wrong);
  }
  if (!isMap(value)) return;
  for (const name of Array.isArray(schema.required) ? schema.required : []) {
    if (!(name in value)) wrong(`${at}: "${name}" is required and missing`);
  }
  for (const [name, one] of Object.entries(value)) {
    const described = schema.properties?.[name] ?? schema.additionalProperties;
    if (isMap(described)) check(one, described, `${at}/${name}`, wrong);
  }
}

// ------------------------------------------------------------------ the check

/** What refers to what: "schemas/Me" → the names it refers to, and "" → those of the operations. */
const refers = new Map();

/**
 * Where a part of the description is: its file, the keys that lead to it, how
 * to call it, the shared part it is in, and for one of `allOf`'s schemas, all
 * of them together.
 */
const below = (at, ...keys) => ({ ...at, whole: undefined, path: [...at.path, ...keys] });
const say = (at, text, later) => report(at.file, at.path, `${at.name}: ${text}`, later);

/** Checks a reference to one of `components[kind]`; false when it leads nowhere. */
function reference(ref, kind, at) {
  const name = String(ref).match(new RegExp(`^#/components/${kind}/([^/]+)$`))?.[1];
  if (!name) {
    say(at, `\`${ref}\` should be '#/components/${kind}/…'`);
    return false;
  }
  if (!refers.has(at.owner)) refers.set(at.owner, new Set());
  refers.get(at.owner).add(`${kind}/${name}`);
  if (components[kind].has(name)) return true;
  say(at, `\`${name}\` is in no file's ${kind}`, kind === "schemas");
  return false;
}

/** Whether `value` is a mapping with only `known` keys and all of `needed`; says what isn't so. */
function shape(value, at, known, needed = []) {
  if (!isMap(value)) {
    say(at, "this should be a mapping");
    return false;
  }
  for (const key of Object.keys(value)) {
    if (!known.includes(key)) say(below(at, key), `\`${key}\` isn't known here (${known.join(", ")})`);
  }
  for (const key of needed) {
    if (!(key in value)) say(at, `\`${key}\` is missing`);
  }
  return true;
}

function checkSchema(schema, at) {
  if (!isMap(schema)) return say(at, "a schema is a mapping");
  for (const key of Object.keys(schema)) {
    if (KEYWORDS.includes(key)) continue;
    say(below(at, key), `the server's tests don't know \`${key}\`${INSTEAD[key] ? `: use ${INSTEAD[key]}` : ""}`);
  }
  if ("$ref" in schema) reference(schema.$ref, "schemas", at);
  const types = [schema.type ?? []].flat();
  for (const type of types) {
    if (type === null) say(at, '`null` is a type in quotes: "null"');
    else if (!TYPES.includes(type)) say(at, `\`${type}\` isn't a type`);
  }
  const is = (...some) => some.some((type) => types.includes(type));
  if (is("array") !== "items" in schema) say(at, "`type: array` and `items` go together");
  const has = (...keys) => keys.some((key) => key in schema);
  if (!has("type", "$ref", "allOf", "oneOf", "description")) say(at, "it has no `type`");
  if (is("object") && !at.whole && !has("properties", "additionalProperties", "allOf")) {
    say(at, "an object needs `properties`, or `additionalProperties` when it is a map");
  }
  if (!is("object") && has("properties", "required", "additionalProperties")) {
    say(at, "`properties`, `required` and `additionalProperties` need `type: object`");
  }
  if (!is("integer", "number") && ("minimum" in schema || "maximum" in schema)) say(at, "`minimum` and `maximum` are for numbers");

  if ("enum" in schema) {
    if (!Array.isArray(schema.enum) || !types.length) say(at, "`enum` is a list, beside a `type`");
    else {
      if (new Set(schema.enum.map((one) => JSON.stringify(one))).size < schema.enum.length) say(at, "`enum` has a value twice");
      if (is("null") && !schema.enum.includes(null)) say(at, "`enum` needs `null` too, as `type` has it");
      for (const one of schema.enum) {
        if (!types.some((type) => isType(one, type))) say(at, `${JSON.stringify(one)} in \`enum\` isn't ${types.join(" or ")}`);
      }
    }
  }
  if ("required" in schema) {
    if (!Array.isArray(schema.required)) say(at, "`required` is a list of the fields that are always there");
    else {
      const known = fields(at.whole ?? schema);
      for (const name of schema.required) if (known && !known.has(name)) say(at, `\`required\` names "${name}", which isn't in \`properties\``);
    }
  }
  for (const [name, one] of entries(schema.properties)) checkSchema(one, below(at, "properties", name));
  if ("items" in schema) checkSchema(schema.items, below(at, "items"));
  if (isMap(schema.additionalProperties)) checkSchema(schema.additionalProperties, below(at, "additionalProperties"));
  for (const key of ["allOf", "oneOf"]) {
    if (!(key in schema)) continue;
    if (!Array.isArray(schema[key])) say(at, `\`${key}\` is a list of schemas`);
    else {
      const whole = key === "allOf" ? (at.whole ?? schema) : undefined;
      for (const [i, one] of schema[key].entries()) checkSchema(one, { ...below(at, key, i), whole });
    }
  }
  if (Array.isArray(schema.oneOf)) {
    const orNull = schema.oneOf.length === 2 && schema.oneOf.filter((one) => one?.type === "null").length === 1;
    if (!orNull && !schema.discriminator) say(at, "`oneOf` is one schema and `{type: \"null\"}`, or has a `discriminator`");
  }
  if ("discriminator" in schema) {
    const here = below(at, "discriminator");
    if (shape(schema.discriminator, here, ["propertyName", "mapping"], ["propertyName", "mapping"])) {
      const mapped = Object.values(schema.discriminator.mapping ?? {}).sort();
      const listed = (Array.isArray(schema.oneOf) ? schema.oneOf : []).map((one) => one?.$ref).sort();
      if (!same([...new Set(mapped)], listed)) say(here, "`mapping` leads to each schema of `oneOf`, all of them references, and to no other");
    }
  }

  if ("examples" in schema && !Array.isArray(schema.examples)) say(below(at, "examples"), "`examples` is a list");
  const samples = Array.isArray(schema.examples) ? schema.examples.map((one, i) => ["examples", i, one]) : [];
  if ("default" in schema) samples.push(["default", "", schema.default]);
  for (const [key, i, sample] of samples) check(sample, schema, `${key}${i === "" ? "" : `/${i}`}`, (text) => say(below(at, key, i), text));
}

/** Whether an answer's schema has an example: its own, or that of what it refers to or lists. */
function hasExample(schema) {
  if (!isMap(schema)) return true;
  if (schema.$ref) return !target(schema.$ref) || hasExample(target(schema.$ref));
  if (schema.oneOf && !schema.discriminator) return hasExample(chosen(schema));
  return Array.isArray(schema.examples) || (schema.items ? hasExample(schema.items) : false);
}

function checkContent(content, at, answer) {
  if (!isMap(content) || !Object.keys(content).length) return say(at, "`content` lists media types");
  for (const [type, media] of Object.entries(content)) {
    const here = below(at, type);
    if (!/^[a-z]+\/[a-z0-9.+*-]+$/.test(type)) say(here, `\`${type}\` isn't a media type`);
    if (!shape(media, here, ["schema"], type === "application/json" ? ["schema"] : [])) continue;
    if (!("schema" in media)) continue;
    checkSchema(media.schema, below(here, "schema"));
    if (answer && type === "application/json" && !hasExample(media.schema)) say(here, "the answer's schema has no `examples`");
  }
}

function checkResponse(response, at, answer = false) {
  if (response?.$ref) return reference(response.$ref, "responses", at);
  if (!shape(response, at, ["description", "headers", "content"], ["description"])) return;
  if ("content" in response) checkContent(response.content, below(at, "content"), answer);
  for (const [name, header] of entries(response.headers)) {
    const here = below(at, "headers", name);
    if (shape(header, here, ["description", "schema"], ["description", "schema"]) && header.schema) checkSchema(header.schema, below(here, "schema"));
  }
}

/** Checks a parameter; answers it, or what it refers to. */
function checkParameter(parameter, at) {
  if (parameter?.$ref) return reference(parameter.$ref, "parameters", at) ? target(parameter.$ref) : null;
  const known = ["name", "in", "description", "required", "deprecated", "schema", "explode"];
  if (!shape(parameter, at, known, ["name", "in", "description", "schema"])) return null;
  if (!["path", "query", "header"].includes(parameter.in)) say(at, "`in` is path, query or header");
  if (parameter.in === "path" && parameter.required !== true) say(at, "a parameter of the path has `required: true`");
  if (parameter.schema) checkSchema(parameter.schema, below(at, "schema"));
  return parameter;
}

function checkOperation(operation, path, at, { tags, security, ids }) {
  const known = ["operationId", "tags", "summary", "description", "deprecated", "security", "parameters", "requestBody", "responses"];
  if (!shape(operation, at, known, ["operationId", "tags", "summary", "security", "responses"])) return;
  const { operationId: id, summary } = operation;
  if (id !== undefined) {
    if (!/^[a-z][A-Za-z0-9]*$/.test(id)) say(below(at, "operationId"), `\`${id}\` isn't camelCase`);
    if (ids.has(id)) say(below(at, "operationId"), `\`${id}\` is ${ids.get(id)} too`);
    else ids.set(id, at.name);
  }
  if ("tags" in operation) {
    if (!Array.isArray(operation.tags) || operation.tags.length !== 1) say(below(at, "tags"), "an operation has one tag");
    else if (!tags.includes(operation.tags[0])) say(below(at, "tags"), `\`${operation.tags[0]}\` isn't one of ${SHARED}'s tags`);
  }
  if ("summary" in operation && !String(summary ?? "").trim()) say(below(at, "summary"), "the summary is empty");
  else if (/\.$/.test(summary)) say(below(at, "summary"), "the summary ends in a full stop");

  const right = security.get(at.name);
  if ("security" in operation && right) {
    const sorted = (list) => (Array.isArray(list) ? list.map((one) => JSON.stringify(one)).sort().join() : list);
    const said = operation.security;
    if (sorted(said) !== sorted(right)) say(below(at, "security"), `\`security\` is ${written(right)}, by what the server lets in`);
  }

  if ("parameters" in operation && !Array.isArray(operation.parameters)) say(below(at, "parameters"), "`parameters` is a list");
  const parameters = Array.isArray(operation.parameters) ? operation.parameters : [];
  const given = parameters.map((one, i) => checkParameter(one, below(at, "parameters", i))).filter(Boolean);
  const names = given.map((one) => `${one.in} ${one.name}`);
  for (const name of new Set(names.filter((one, i) => names.indexOf(one) < i))) say(below(at, "parameters"), `the ${name} is described twice`);
  const inPath = [...path.matchAll(/\{(\w+)\}/g)].map((match) => match[1]);
  for (const name of inPath) if (!names.includes(`path ${name}`)) say(at, `\`{${name}}\` of the path isn't described`);
  for (const one of given) if (one.in === "path" && !inPath.includes(one.name)) say(below(at, "parameters"), `the path has no \`{${one.name}}\``);

  if ("requestBody" in operation) {
    const here = below(at, "requestBody");
    if (shape(operation.requestBody, here, ["description", "required", "content"], ["required", "content"])) {
      checkContent(operation.requestBody.content, below(here, "content"), false);
    }
  }

  if (!isMap(operation.responses)) return;
  const statuses = Object.keys(operation.responses);
  if (!statuses.some((status) => /^[23]\d\d$/.test(status))) say(below(at, "responses"), "no `2xx` or `3xx` answer is described");
  if (!statuses.includes("default")) say(below(at, "responses"), "`default` is missing: the error every operation may answer");
  for (const [status, response] of Object.entries(operation.responses)) {
    const here = below(at, "responses", status);
    if (!/^([1-5]\d\d|default)$/.test(status)) say(here, `\`${status}\` isn't a status`);
    checkResponse(response, here, /^2/.test(status));
  }
}

function checkAll() {
  const routes = readRoutes();
  const order = [...new Set([...routes.keys(), METADATA].map((route) => route.split(" ")[1]))];
  const security = readSecurity();
  const tags = (files.get(SHARED)?.doc.tags ?? []).map((tag) => tag.name);
  const ids = new Map();

  const described = new Set();
  const last = new Map();
  for (const [path, { file, value }] of paths) {
    const at = { file, path: ["paths", path], name: path, owner: "" };
    if (!shape(value, at, METHODS)) continue;
    const place = order.indexOf(path);
    if (place >= 0) {
      if (place < (last.get(file) ?? -1)) say(at, `it is out of order: ${ROUTES} has it before ${order[last.get(file)]}`);
      last.set(file, Math.max(place, last.get(file) ?? -1));
    }
    const methods = Object.keys(value).filter((method) => METHODS.includes(method));
    if (!same(methods, METHODS.filter((method) => methods.includes(method)))) say(at, `its methods go in the order ${METHODS.join(", ")}`);
    for (const method of methods) {
      const route = `${method.toUpperCase()} ${path}`;
      described.add(route);
      const here = { ...below(at, method), name: route };
      if (!routes.has(route) && route !== METADATA) say(here, `${ROUTES} has no such route`);
      checkOperation(value[method], path, here, { tags, security, ids });
    }
  }
  for (const [route, line] of [...routes, [METADATA, 1]]) {
    if (!described.has(route)) problems.push({ file: ROUTES, line, text: `${route} isn't described`, later: false });
  }

  const checks = { schemas: checkSchema, responses: checkResponse, parameters: checkParameter };
  for (const [kind, map] of Object.entries(components)) {
    for (const [name, { file, value }] of map) {
      const at = { file, path: ["components", kind, name], name, owner: `${kind}/${name}` };
      if (kind === "schemas" && !/^[A-Z][A-Za-z0-9]*$/.test(name)) say(at, "a schema's name is UpperCamelCase");
      checks[kind](value, at);
    }
  }

  // What the operations reach, through what they refer to.
  const used = new Set();
  const visit = (owner) => {
    for (const name of refers.get(owner) ?? []) {
      if (used.has(name)) continue;
      used.add(name);
      visit(name);
    }
  };
  visit("");
  for (const [kind, map] of Object.entries(components)) {
    for (const [name, { file }] of map) {
      if (!used.has(`${kind}/${name}`)) report(file, ["components", kind, name], `${name}: no operation uses it`, true);
    }
  }
}

// ------------------------------------------------------------------ the commands

const USAGE = "usage: bun scripts/openapi.mjs <out.json> | --check [--only <file.yaml>]";

function main(args) {
  const only = args.includes("--only") ? (args[args.indexOf("--only") + 1] ?? "") : null;
  const out = args.filter((arg, i) => !arg.startsWith("--") && args[i - 1] !== "--only");
  const checking = args.includes("--check") || only !== null;
  const unknown = args.find((arg) => arg.startsWith("--") && !["--check", "--only"].includes(arg));
  if (unknown || out.length !== (checking ? 0 : 1)) throw new Error(USAGE);
  if (only !== null && !FILES.includes(only)) throw new Error(`--only takes one of ${FILES.join(", ")}`);

  readFiles();
  collect();
  // Files that can't be read or joined say so either way.
  const broken = problems.length > 0;
  if (checking || broken) {
    if (checking) checkAll();
    const shown = problems.filter((one) => only === null || one.file === only);
    const print = (one) => console.error(`${one.file.includes("/") ? one.file : `${FOLDER}/${one.file}`}:${one.line}: ${one.text}`);
    const inOrder = (one) => (FILES.indexOf(one.file) + 1 || FILES.length + 1) * 1e6 + one.line;
    shown.sort((a, b) => inOrder(a) - inOrder(b));
    const wrong = shown.filter((one) => only === null || !one.later);
    const later = shown.filter((one) => !wrong.includes(one));
    wrong.forEach(print);
    if (later.length) {
      console.error("\nUntil the other files are finished, these may be right:");
      later.forEach(print);
    }
    if (wrong.length || (broken && !checking)) {
      console.error(`\n${wrong.length} problem${wrong.length === 1 ? "" : "s"}.`);
      return 1;
    }
  }
  const listed = [...paths.values()].filter((one) => only === null || one.file === only);
  const operations = listed.flatMap((one) => Object.keys(one.value ?? {})).length;
  const schemas = [...components.schemas.values()].filter((one) => only === null || one.file === only).length;
  const size = `${operations} operations, ${schemas} schemas`;
  if (checking) {
    console.log(`${only ?? "openapi"}: ${size}, as they should be.`);
  } else {
    writeFileSync(out[0], `${JSON.stringify(joined(), null, 2)}\n`);
    console.log(`${out[0]}: ${size}`);
  }
  return 0;
}

try {
  process.exit(main(process.argv.slice(2)));
} catch (err) {
  console.error(err.message);
  process.exit(1);
}
