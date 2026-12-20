// The web's icons, from the vendored Lucide subset in design/icons/: writes
// packages/web-ui/src/icons.generated.tsx, one JSX fragment of shapes an icon, and the type of
// their names, so a name that isn't in the subset is a type error.
// With `--check`, writes nothing and fails when the generated file is stale, a file isn't plain
// Lucide stroke art, or README.md's list and the files disagree. It reads only the repository.
// With `--verify`, fetches the release design/icons/lucide.json pins and fails when its tarball's
// integrity or a vendored file differs from upstream's. It needs the network, so `make check`
// leaves it to the nightly run and to whoever adds an icon or bumps the pin.

import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";
import { isMain } from "./is-main.ts";

const root = fileURLToPath(new URL("../", import.meta.url));
const ICONS_DIR = "design/icons";
const GENERATED = "packages/web-ui/src/icons.generated.tsx";

/** One drawn shape: an element of a fixed list, with the attributes it may carry. */
export type Shape = { tag: string; attrs: [name: string, value: string][] };

/** What Icon draws the `svg` with, so a file must carry exactly these, and no others but `class`. */
const ROOT_ATTRIBUTES: Record<string, string> = {
  xmlns: "http://www.w3.org/2000/svg",
  width: "24",
  height: "24",
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  "stroke-width": "2",
  "stroke-linecap": "round",
  "stroke-linejoin": "round",
};
/** Each shape Icon draws, by tag, with the attributes it may carry: a Map, so no name is inherited. */
const SHAPE_ATTRIBUTES = new Map<string, string[]>([
  ["path", ["d"]],
  ["circle", ["cx", "cy", "r"]],
  ["ellipse", ["cx", "cy", "rx", "ry"]],
  ["rect", ["x", "y", "width", "height", "rx", "ry"]],
  ["line", ["x1", "y1", "x2", "y2"]],
  ["polyline", ["points"]],
  ["polygon", ["points"]],
]);
/**
 * The line every file of Lucide's begins with, which the parser drops. Matched whole: a comment
 * that only starts like it could end early, as `--!>` does in an HTML parser, and hold markup.
 */
const LICENCE_LINE = /^<!-- @license lucide-static v\d+\.\d+\.\d+ - ISC -->\n/;
/** An icon's name, which is its file's and a key of the generated module. */
const ICON_NAME = /^[a-z0-9-]+$/;
/** A value of numbers and path commands: nothing that closes a JSX string or opens an expression. */
const VALUE = /^[-0-9a-zA-Z .,]*$/;
const ATTRIBUTE = /\s+([A-Za-z][A-Za-z0-9:-]*)="([^"]*)"/g;
const TAG = /<(\/?)([A-Za-z][A-Za-z0-9]*)((?:\s+[A-Za-z][A-Za-z0-9:-]*="[^"]*")*)\s*(\/?)>/gy;

function attributesOf(text: string): [string, string][] {
  return [...text.matchAll(ATTRIBUTE)].map(([, name = "", value = ""]) => [name, value]);
}

/** Refuses a name that isn't lower-case words and digits: it is written into generated code. */
export function assertIconName(name: string): void {
  if (!ICON_NAME.test(name)) {
    throw new Error(`${ICONS_DIR}/${JSON.stringify(name)}.svg: a name is a-z, 0-9 and hyphens`);
  }
}

/**
 * The shapes of one Lucide SVG, or why it isn't plain stroke art Icon can draw: an `svg` with
 * exactly the root attributes Icon sets, holding only the shapes above with only their
 * attributes. Lucide's licence line is dropped; any other comment, a script, a style, a link or an
 * event handler is refused.
 */
export function parseIcon(name: string, svg: string): Shape[] {
  assertIconName(name);
  const fail = (why: string): never => {
    throw new Error(`${ICONS_DIR}/${name}.svg: ${why}`);
  };
  // Lucide's licence line is dropped on purpose, by its length; any other comment is refused,
  // since one could split a tag the rest of this reads.
  const licence = LICENCE_LINE.exec(svg)?.[0].length ?? 0;
  const text = svg.slice(licence).trim();
  if (text.includes("<!--")) fail("a comment other than Lucide's licence line");
  const shapes: Shape[] = [];
  let open = false;
  let closed = false;
  let at = 0;
  while (at < text.length) {
    const lt = text.indexOf("<", at);
    if (text.slice(at, lt < 0 ? text.length : lt).trim() !== "") fail("text outside a tag");
    if (lt < 0) break;
    TAG.lastIndex = lt;
    const m = TAG.exec(text);
    if (m === null) return fail(`a tag it can't read at offset ${lt}`);
    const [whole, slash = "", tag = "", rest = "", selfClose = ""] = m;
    at = lt + whole.length;
    if (closed) fail("anything after </svg>");
    if (tag === "svg") {
      if (slash === "/") {
        if (!open) fail("a </svg> that opens nothing");
        closed = true;
      } else if (open || selfClose === "/") {
        fail("an svg that isn't one element holding the shapes");
      } else {
        open = true;
        const given = new Map(attributesOf(rest));
        for (const [key, want] of Object.entries(ROOT_ATTRIBUTES)) {
          if (given.get(key) !== want) fail(`svg ${key} is not "${want}"`);
        }
        for (const key of given.keys()) {
          if (!Object.hasOwn(ROOT_ATTRIBUTES, key) && key !== "class") fail(`svg has ${key}`);
        }
        if (!/^lucide( [a-z0-9-]+)*$/.test(given.get("class") ?? "lucide")) fail("svg class");
      }
      continue;
    }
    const allowed = SHAPE_ATTRIBUTES.get(tag);
    if (allowed === undefined) return fail(`<${tag}> isn't a shape Icon draws`);
    if (!open || slash === "/" || selfClose !== "/") fail(`<${tag}> isn't a self-closed shape`);
    const attrs = attributesOf(rest);
    for (const [key, value] of attrs) {
      if (!allowed.includes(key)) fail(`<${tag}> has ${key}`);
      if (!VALUE.test(value)) fail(`<${tag}> ${key} holds more than numbers and path commands`);
    }
    shapes.push({ tag, attrs });
  }
  if (!closed) fail("no closing </svg>");
  if (shapes.length === 0) fail("no shapes");
  return shapes;
}

const jsx = ({ tag, attrs }: Shape) =>
  `<${tag}${attrs.map(([key, value]) => ` ${key}="${value}"`).join("")} />`;

/** The generated module for `icons`, by name. */
export function renderModule(icons: Readonly<Record<string, Shape[]>>): string {
  const entries = Object.keys(icons)
    .toSorted()
    .map(
      (name) =>
        `  ${JSON.stringify(name)}: (\n    <>\n${(icons[name] ?? []).map((s) => `      ${jsx(s)}\n`).join("")}    </>\n  ),\n`,
    );
  return (
    "// Generated by scripts/icons.ts from design/icons/*.svg: run `make icons`, don't edit.\n" +
    "// The icons are Lucide's, under the licences in design/icons/LICENSE.\n" +
    'import type { ReactNode } from "react";\n\n' +
    `export const ICONS = {\n${entries.join("")}} as const satisfies Record<string, ReactNode>;\n\n` +
    "export type IconName = keyof typeof ICONS;\n"
  );
}

/** The icon names README.md lists under its `## Icons` heading, each in backticks. */
export function readmeIcons(readme: string): string[] {
  const start = readme.search(/^## Icons$/m);
  if (start < 0) return [];
  const section = readme.slice(start + "## Icons".length).split(/^## /m)[0] ?? "";
  return [...section.matchAll(/`([a-z0-9-]+)`/g)].map(([, name = ""]) => name);
}

/** The names `listed` has and `files` doesn't, and the other way round. */
export function listDrift(
  listed: string[],
  files: string[],
): { missing: string[]; extra: string[] } {
  return {
    missing: files.filter((name) => !listed.includes(name)).toSorted(),
    extra: listed.filter((name) => !files.includes(name)).toSorted(),
  };
}

const INTEGRITY = /^sha512-[A-Za-z0-9+/]{86}==$/;

export type Pin = { package: string; version: string; integrity: string };

/** design/icons/lucide.json's release, or why it isn't a package, a version and an integrity. */
export function readPin(text: string): Pin | string {
  let pin: unknown;
  try {
    pin = JSON.parse(text);
  } catch {
    return "lucide.json isn't JSON";
  }
  const field = (key: string): unknown =>
    typeof pin === "object" && pin !== null ? Reflect.get(pin, key) : undefined;
  const [pkg, version, integrity] = [field("package"), field("version"), field("integrity")];
  if (pkg !== "lucide-static") return "lucide.json's package isn't lucide-static";
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+$/.test(version)) {
    return "lucide.json's version isn't x.y.z";
  }
  if (typeof integrity !== "string" || !INTEGRITY.test(integrity)) {
    return "lucide.json's integrity isn't a sha512 one";
  }
  return { package: pkg, version, integrity };
}

function iconFiles(): Record<string, string> {
  const dir = join(root, ICONS_DIR);
  return Object.fromEntries(
    readdirSync(dir)
      .filter((file) => file.endsWith(".svg"))
      .toSorted()
      .map((file) => {
        assertIconName(file.slice(0, -4));
        return [file.slice(0, -4), readFileSync(join(dir, file), "utf8")];
      }),
  );
}

function generate(files: Record<string, string>): string {
  return renderModule(
    Object.fromEntries(Object.entries(files).map(([name, svg]) => [name, parseIcon(name, svg)])),
  );
}

function check(): string[] {
  const files = iconFiles();
  const problems: string[] = [];
  let module = "";
  try {
    module = generate(files);
  } catch (error) {
    return [error instanceof Error ? error.message : String(error)];
  }
  const committed = existsSync(join(root, GENERATED))
    ? readFileSync(join(root, GENERATED), "utf8")
    : undefined;
  if (committed !== module)
    problems.push(`${GENERATED} is stale: run \`make icons\` and commit it.`);
  const { missing, extra } = listDrift(
    readmeIcons(readFileSync(join(root, ICONS_DIR, "README.md"), "utf8")),
    Object.keys(files),
  );
  for (const name of missing) problems.push(`${ICONS_DIR}/README.md doesn't list ${name}.`);
  for (const name of extra)
    problems.push(`${ICONS_DIR}/README.md lists ${name}, which has no file.`);
  const pin = readPin(readFileSync(join(root, ICONS_DIR, "lucide.json"), "utf8"));
  if (typeof pin === "string") problems.push(`${ICONS_DIR}/${pin}.`);
  if (!readFileSync(join(root, ICONS_DIR, "LICENSE"), "utf8").startsWith("ISC License")) {
    problems.push(`${ICONS_DIR}/LICENSE isn't Lucide's ISC licence.`);
  }
  return problems;
}

/** The files of a gzipped tarball, by path: names and sizes as npm packs them, plain ustar. */
export function tarFiles(tgz: Uint8Array): Map<string, Buffer> {
  const tar = gunzipSync(tgz);
  const files = new Map<string, Buffer>();
  const text = (from: number, to: number) => tar.toString("utf8", from, to).replace(/\0.*$/s, "");
  for (let at = 0; at + 512 <= tar.length && tar[at] !== 0;) {
    const size = Number.parseInt(text(at + 124, at + 136).trim(), 8);
    if (!Number.isInteger(size)) throw new Error("a tarball header it can't read");
    if (text(at + 156, at + 157) === "0") {
      files.set(text(at, at + 100), tar.subarray(at + 512, at + 512 + size));
    }
    at += 512 + Math.ceil(size / 512) * 512;
  }
  return files;
}

async function verify(): Promise<string[]> {
  const pin = readPin(readFileSync(join(root, ICONS_DIR, "lucide.json"), "utf8"));
  if (typeof pin === "string") return [`${ICONS_DIR}/${pin}.`];
  const url = `https://registry.npmjs.org/${pin.package}/-/${pin.package}-${pin.version}.tgz`;
  const response = await fetch(url);
  if (!response.ok) return [`${url}: ${response.status}`];
  const tgz = new Uint8Array(await response.arrayBuffer());
  const integrity = `sha512-${createHash("sha512").update(tgz).digest("base64")}`;
  if (integrity !== pin.integrity) {
    return [
      `${pin.package}@${pin.version} has integrity ${integrity}, not the pinned ${pin.integrity}.`,
    ];
  }
  const upstream = tarFiles(tgz);
  const problems: string[] = [];
  const same = (file: string, upstreamPath: string) => {
    const theirs = upstream.get(upstreamPath);
    if (theirs === undefined) problems.push(`${file}: the release has no ${upstreamPath}.`);
    else if (!theirs.equals(readFileSync(join(root, file)))) {
      problems.push(`${file} differs from the release's ${upstreamPath}.`);
    }
  };
  same(`${ICONS_DIR}/LICENSE`, "package/LICENSE");
  for (const name of Object.keys(iconFiles())) {
    same(`${ICONS_DIR}/${name}.svg`, `package/icons/${name}.svg`);
  }
  return problems;
}

if (isMain(import.meta)) {
  const mode = process.argv.includes("--verify")
    ? "verify"
    : process.argv.includes("--check")
      ? "check"
      : "write";
  if (mode === "write") {
    writeFileSync(join(root, GENERATED), generate(iconFiles()));
  } else {
    const problems = mode === "check" ? check() : await verify();
    for (const problem of problems) console.error(problem);
    if (problems.length > 0) process.exit(1);
  }
}
