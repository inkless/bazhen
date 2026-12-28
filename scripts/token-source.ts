// Reads design/tokens/: a DTCG 2025.10 resolver and the token files it names, checked against the
// part of the format Bazhen uses, and resolved one permutation of its modifiers at a time. Pure:
// the caller reads the files. scripts/tokens.ts writes the platforms' outputs from what this
// resolves.

import { inSrgb, toHex } from "../packages/web-ui/src/token-sheet.ts";

export type Json =
  | null
  | boolean
  | number
  | string
  | readonly Json[]
  | { readonly [k: string]: Json };
type JsonObject = { readonly [k: string]: Json };

const VENDOR = "me.guangda.bazhen";
const TYPES = new Set([
  "color",
  "dimension",
  "fontFamily",
  "number",
  "duration",
  "cubicBezier",
  "shadow",
  "fontWeight",
  "typography",
]);
const PLATFORMS = new Set(["web"]);
/** The `$` members read here: a token's, a group's, and those only a file's top group may have. */
const TOKEN_MEMBERS = new Set(["$value", "$type", "$description", "$extensions", "$deprecated"]);
const GROUP_MEMBERS = new Set(["$type", "$description", "$extensions", "$deprecated", "$root"]);
const FILE_MEMBERS = new Set([...GROUP_MEMBERS, "$schema"]);
const ALIAS = /^\{([^{}]+)\}$/;
/** A group's or token's name, safe in every platform's identifiers: `neutral-dark`, `12`. */
const NAME = /^[a-z0-9][a-z0-9-]*$/;

export interface Colour {
  readonly colorSpace: "oklch";
  readonly components: readonly [number, number, number];
  readonly alpha?: number;
  readonly hex?: string;
}
export interface Dimension {
  readonly value: number;
  readonly unit: "px";
}
export interface Duration {
  readonly value: number;
  readonly unit: "ms" | "s";
}
export interface Shadow {
  readonly color: Colour;
  readonly offsetX: Dimension;
  readonly offsetY: Dimension;
  readonly blur: Dimension;
  readonly spread: Dimension;
  readonly inset?: boolean;
}

export interface Typography {
  readonly fontFamily: readonly string[];
  readonly fontSize: Dimension;
  readonly fontWeight: number;
  readonly letterSpacing: Dimension;
  readonly lineHeight: number;
}

export type Value =
  | { readonly type: "color"; readonly value: Colour }
  | { readonly type: "dimension"; readonly value: Dimension }
  | { readonly type: "fontFamily"; readonly value: readonly string[] }
  | { readonly type: "number"; readonly value: number }
  | { readonly type: "duration"; readonly value: Duration }
  | { readonly type: "cubicBezier"; readonly value: readonly [number, number, number, number] }
  | { readonly type: "shadow"; readonly value: readonly Shadow[] }
  | { readonly type: "fontWeight"; readonly value: number }
  | { readonly type: "typography"; readonly value: Typography };

export interface Token {
  /** The DTCG path, `color.surface.$root`. */
  readonly path: string;
  /** The platform name, the path less `$root` with hyphens: `color-surface`. */
  readonly name: string;
  /** The source set or modifier it was last defined by. */
  readonly from: string;
  readonly platforms?: readonly string[];
  /** The path of the token its alias ends at, through any it passes; absent for its own value. */
  readonly aliasOf?: string;
  readonly resolved: Value;
}

/** A permutation: one context for each modifier. */
export type Choice = Readonly<Record<string, string>>;

export interface Source {
  /** The resolver document. */
  readonly resolver: Json;
  /** Each token file the resolver names, by its path relative to the resolver. */
  readonly files: ReadonlyMap<string, Json>;
}

export interface Resolver {
  readonly sets: ReadonlyMap<string, readonly string[]>;
  readonly modifiers: ReadonlyMap<
    string,
    { readonly contexts: ReadonlyMap<string, readonly string[]>; readonly default: string }
  >;
  /** Set and modifier names, in the order their files apply. */
  readonly order: readonly { readonly kind: "set" | "modifier"; readonly name: string }[];
  /** What each theme is called on a screen, by its name in the contexts, in the order shown. */
  readonly themes: ReadonlyMap<string, string>;
}

class Problems extends Error {
  readonly problems: readonly string[];
  constructor(problems: readonly string[]) {
    super(problems.join("\n"));
    this.problems = problems;
  }
}

const isObject = (v: Json | undefined): v is JsonObject =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isString = (v: Json | undefined): v is string => typeof v === "string";
const isNumber = (v: Json | undefined): v is number => typeof v === "number" && Number.isFinite(v);
const unit = (x: number) => x >= 0 && x <= 1;
const TYPOGRAPHY_MEMBERS = ["fontFamily", "fontSize", "fontWeight", "letterSpacing", "lineHeight"];
/** An array of numbers, or undefined for anything else. */
const numbers = (v: Json | undefined): number[] | undefined =>
  Array.isArray(v) && v.every(isNumber) ? v.filter(isNumber) : undefined;

/** JSON text as a `Json` value, checked rather than asserted. */
export function parseJson(text: string): Json {
  const toJson = (v: unknown): Json => {
    if (v === null || typeof v === "boolean" || typeof v === "number" || typeof v === "string") {
      return v;
    }
    if (Array.isArray(v)) return v.map(toJson);
    if (typeof v === "object") {
      return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, toJson(x)]));
    }
    throw new Error(`${typeof v} is not JSON`);
  };
  return toJson(JSON.parse(text));
}

function fileRefs(sources: Json | undefined, where: string, problems: string[]): string[] {
  if (!Array.isArray(sources)) {
    problems.push(`${where}: expected an array of sources`);
    return [];
  }
  return sources.flatMap((s: Json) => {
    const ref = isObject(s) && Object.keys(s).length === 1 ? s["$ref"] : undefined;
    if (typeof ref !== "string" || ref.startsWith("#")) {
      problems.push(`${where}: only file references ({"$ref": "x.tokens.json"}) are read here`);
      return [];
    }
    return [ref];
  });
}

/** The resolver document, checked against the part of Resolver Module 2025.10 used here. */
export function readResolver(doc: Json): Resolver {
  const problems: string[] = [];
  if (!isObject(doc)) throw new Problems(["the resolver is not a JSON object"]);
  if (doc["version"] !== "2025.10") problems.push('the resolver\'s version must be "2025.10"');
  const sets = new Map<string, string[]>();
  for (const [name, set] of Object.entries(isObject(doc["sets"]) ? doc["sets"] : {})) {
    sets.set(name, fileRefs(isObject(set) ? set["sources"] : undefined, `sets.${name}`, problems));
  }
  const modifiers = new Map<string, { contexts: Map<string, string[]>; default: string }>();
  for (const [name, m] of Object.entries(isObject(doc["modifiers"]) ? doc["modifiers"] : {})) {
    const contexts = new Map<string, string[]>();
    const raw = isObject(m) && isObject(m["contexts"]) ? m["contexts"] : {};
    for (const [context, sources] of Object.entries(raw)) {
      contexts.set(context, fileRefs(sources, `modifiers.${name}.contexts.${context}`, problems));
    }
    const fallback = isObject(m) ? m["default"] : undefined;
    if (contexts.size < 2) problems.push(`modifiers.${name}: needs at least two contexts`);
    if (typeof fallback !== "string" || !contexts.has(fallback)) {
      problems.push(`modifiers.${name}: its default must name one of its contexts`);
    }
    modifiers.set(name, { contexts, default: typeof fallback === "string" ? fallback : "" });
  }
  const order: { kind: "set" | "modifier"; name: string }[] = [];
  const resolutionOrder = doc["resolutionOrder"];
  for (const entry of Array.isArray(resolutionOrder) ? resolutionOrder : []) {
    const ref = isObject(entry) ? entry["$ref"] : undefined;
    const [, kind, name] = /^#\/(sets|modifiers)\/(.+)$/.exec(isString(ref) ? ref : "") ?? [];
    if (kind === undefined || name === undefined) {
      problems.push(
        `resolutionOrder: ${JSON.stringify(entry)} is not a #/sets/ or #/modifiers/ ref`,
      );
      continue;
    }
    const one = kind === "sets" ? "set" : "modifier";
    if (!(one === "set" ? sets : modifiers).has(name)) {
      problems.push(`resolutionOrder: no ${one} named ${name}`);
    }
    if (order.some((o) => o.kind === one && o.name === name)) {
      problems.push(`resolutionOrder: ${one} ${name} is listed twice`);
    }
    order.push({ kind: one, name });
  }
  for (const name of sets.keys()) {
    if (!order.some((o) => o.kind === "set" && o.name === name)) {
      problems.push(`resolutionOrder: set ${name} is never applied`);
    }
  }
  for (const name of modifiers.keys()) {
    if (!order.some((o) => o.kind === "modifier" && o.name === name)) {
      problems.push(`resolutionOrder: modifier ${name} is never applied`);
    }
  }
  const extensions = isObject(doc["$extensions"]) ? doc["$extensions"][VENDOR] : undefined;
  const named = isObject(extensions) ? extensions["themes"] : undefined;
  const themes = new Map<string, string>();
  for (const [name, shown] of Object.entries(isObject(named) ? named : {})) {
    if (NAME.test(name) && isString(shown) && shown.trim() !== "") themes.set(name, shown);
    else problems.push(`$extensions.${VENDOR}.themes.${name}: needs a name to show`);
  }
  if (problems.length > 0) throw new Problems(problems);
  return { sets, modifiers, order, themes };
}

/** Every file the resolver names, each once, in the order they first apply. */
export const filesOf = (r: Resolver): string[] => [
  ...new Set([
    ...[...r.sets.values()].flat(),
    ...[...r.modifiers.values()].flatMap((m) => [...m.contexts.values()].flat()),
  ]),
];

/** Every permutation of the modifiers' contexts. */
export function choices(r: Resolver): Choice[] {
  return [...r.modifiers].reduce<Choice[]>(
    (acc, [name, m]) =>
      acc.flatMap((c) => [...m.contexts.keys()].map((v) => ({ ...c, [name]: v }))),
    [{}],
  );
}

/** Each modifier's default context. */
export const defaults = (r: Resolver): Choice =>
  Object.fromEntries([...r.modifiers].map(([name, m]) => [name, m.default]));

interface Raw {
  readonly path: string;
  readonly type: string | undefined;
  readonly value: Json;
  readonly platforms?: readonly string[];
  readonly file: string;
}

/** A token file's tokens, each with the `$type` it or its nearest group declares. */
function tokensOf(file: string, doc: Json, problems: string[]): Raw[] {
  const out: Raw[] = [];
  const walk = (node: Json, path: string[], inherited: string | undefined) => {
    if (!isObject(node)) {
      problems.push(`${file}: ${path.join(".")} is neither a group nor a token`);
      return;
    }
    const members =
      "$value" in node ? TOKEN_MEMBERS : path.length === 0 ? FILE_MEMBERS : GROUP_MEMBERS;
    for (const key of Object.keys(node)) {
      if (key.startsWith("$") && !members.has(key)) {
        problems.push(
          `${file}: ${path.join(".") || "the file"} has ${key}, not a member read here`,
        );
      }
    }
    const declared = node["$type"];
    const type = isString(declared) ? declared : inherited;
    if (declared !== undefined && !(isString(declared) && TYPES.has(declared))) {
      problems.push(
        `${file}: ${path.join(".")} has $type ${JSON.stringify(node["$type"])}, not one read here`,
      );
    }
    if ("$value" in node) {
      const ext = node["$extensions"];
      const ours = isObject(ext) ? ext[VENDOR] : undefined;
      const platforms = isObject(ours) ? ours["platforms"] : undefined;
      if (platforms !== undefined) {
        const known = (p: Json) => isString(p) && PLATFORMS.has(p);
        if (!Array.isArray(platforms) || !platforms.every(known)) {
          problems.push(
            `${file}: ${path.join(".")} names platforms other than ${[...PLATFORMS].join(", ")}`,
          );
        }
      }
      out.push({
        path: path.join("."),
        type,
        value: node["$value"] ?? null,
        ...(Array.isArray(platforms) ? { platforms: platforms.filter(isString) } : {}),
        file,
      });
      return;
    }
    for (const [key, child] of Object.entries(node)) {
      if (key === "$root") walk(child, [...path, key], type);
      else if (!key.startsWith("$")) {
        if (!NAME.test(key)) {
          problems.push(
            `${file}: ${[...path, key].join(".")}: a name here is lowercase letters, digits and hyphens`,
          );
        }
        walk(child, [...path, key], type);
      }
    }
  };
  walk(doc, [], undefined);
  return out;
}

/** `color.surface.$root` as a platform name: `color-surface`. */
export const nameOf = (path: string) =>
  path
    .split(".")
    .filter((s) => s !== "$root")
    .join("-");

function colour(v: Json, where: string, problems: string[]): Colour | undefined {
  const c = isObject(v) ? v : {};
  const components = numbers(c["components"]);
  const [alpha, given] = [c["alpha"], c["hex"]];
  const [l, ch, h] = components ?? [];
  const ok =
    c["colorSpace"] === "oklch" &&
    components?.length === 3 &&
    (alpha === undefined || (isNumber(alpha) && alpha >= 0 && alpha <= 1)) &&
    (given === undefined || (isString(given) && /^#[0-9a-f]{6}$/.test(given)));
  if (!ok || l === undefined || ch === undefined || h === undefined) {
    problems.push(
      `${where}: a colour here is {colorSpace: "oklch", components: [l, c, h], alpha?, hex}`,
    );
    return undefined;
  }
  const result: Colour = {
    colorSpace: "oklch",
    components: [l, ch, h],
    ...(isNumber(alpha) ? { alpha } : {}),
    ...(isString(given) ? { hex: given } : {}),
  };
  if (!inSrgb({ l, c: ch, h })) problems.push(`${where}: oklch(${l} ${ch} ${h}) is outside sRGB`);
  const hex = hexOf(result);
  if (result.hex !== hex) {
    problems.push(
      `${where}: hex is ${result.hex ?? "missing"}, its components make ${hex}: run \`make tokens\``,
    );
  }
  return result;
}

/** A colour's sRGB fallback, from its components; the alpha is not in it. */
export const hexOf = (c: Colour) => {
  const [l, ch, h] = c.components;
  return toHex({ l, c: ch, h });
};

function dimension(v: Json, where: string, problems: string[]): Dimension | undefined {
  if (isObject(v) && isNumber(v["value"]) && v["unit"] === "px") {
    return { value: v["value"], unit: "px" };
  }
  problems.push(`${where}: a dimension here is {value, unit: "px"}`);
  return undefined;
}

/**
 * A token's value with every alias in it resolved: `{color.neutral.12}` as the whole value, or as
 * a member of a shadow or a typography. `lookup` resolves another token's path, and throws on a cycle.
 */
function valueOf(
  type: string,
  v: Json,
  where: string,
  lookup: (path: string, type: string) => Value | undefined,
  problems: string[],
): Value | undefined {
  const alias = typeof v === "string" ? ALIAS.exec(v)?.[1] : undefined;
  if (alias !== undefined) return lookup(alias, type);
  const colourAt = (m: Json | undefined, w: string) => {
    const r = valueOf("color", m ?? null, w, lookup, problems);
    return r?.type === "color" ? r.value : undefined;
  };
  const dimensionAt = (m: Json | undefined, w: string) => {
    const r = valueOf("dimension", m ?? null, w, lookup, problems);
    return r?.type === "dimension" ? r.value : undefined;
  };
  const familyAt = (m: Json | undefined, w: string) => {
    const r = valueOf("fontFamily", m ?? null, w, lookup, problems);
    return r?.type === "fontFamily" ? r.value : undefined;
  };
  const weightAt = (m: Json | undefined, w: string) => {
    const r = valueOf("fontWeight", m ?? null, w, lookup, problems);
    return r?.type === "fontWeight" ? r.value : undefined;
  };
  const numberAt = (m: Json | undefined, w: string) => {
    const r = valueOf("number", m ?? null, w, lookup, problems);
    return r?.type === "number" ? r.value : undefined;
  };
  switch (type) {
    case "color": {
      const c = colour(v, where, problems);
      return c && { type, value: c };
    }
    case "dimension": {
      const d = dimension(v, where, problems);
      return d && { type, value: d };
    }
    case "fontFamily": {
      const list = Array.isArray(v) && v.every(isString) ? v.filter(isString) : [];
      const names = isString(v) ? [v] : list;
      if (names.length > 0) return { type, value: names };
      problems.push(`${where}: a font family is a name or a list of names`);
      return undefined;
    }
    case "number":
      if (isNumber(v)) return { type, value: v };
      problems.push(`${where}: expected a number`);
      return undefined;
    case "duration":
      if (isObject(v) && isNumber(v["value"]) && (v["unit"] === "ms" || v["unit"] === "s")) {
        return { type, value: { value: v["value"], unit: v["unit"] } };
      }
      problems.push(`${where}: a duration is {value, unit: "ms" | "s"}`);
      return undefined;
    case "cubicBezier": {
      const points = numbers(v);
      const [x1, y1, x2, y2] = points ?? [];
      if (
        points?.length === 4 &&
        x1 !== undefined &&
        y1 !== undefined &&
        x2 !== undefined &&
        y2 !== undefined &&
        unit(x1) &&
        unit(x2)
      ) {
        return { type, value: [x1, y1, x2, y2] };
      }
      problems.push(`${where}: a cubicBezier is four numbers, x within 0 to 1`);
      return undefined;
    }
    case "shadow": {
      const layers = (Array.isArray(v) ? v : [v]).map((layer: Json, i) => {
        const at = Array.isArray(v) ? `${where}[${i}]` : where;
        if (!isObject(layer)) {
          problems.push(`${at}: a shadow is an object`);
          return undefined;
        }
        const color = colourAt(layer["color"], `${at}.color`);
        const offsetX = dimensionAt(layer["offsetX"], `${at}.offsetX`);
        const offsetY = dimensionAt(layer["offsetY"], `${at}.offsetY`);
        const blur = dimensionAt(layer["blur"], `${at}.blur`);
        const spread = dimensionAt(layer["spread"], `${at}.spread`);
        if (!color || !offsetX || !offsetY || !blur || !spread) return undefined;
        const shadow: Shadow = { color, offsetX, offsetY, blur, spread };
        return layer["inset"] === true ? { ...shadow, inset: true } : shadow;
      });
      const drawn = layers.filter((l) => l !== undefined);
      return drawn.length === layers.length ? { type, value: drawn } : undefined;
    }
    case "fontWeight":
      if (isNumber(v) && v >= 1 && v <= 1000) return { type, value: v };
      problems.push(`${where}: a font weight here is a number from 1 to 1000`);
      return undefined;
    case "typography": {
      if (!isObject(v)) {
        problems.push(`${where}: a typography is {${TYPOGRAPHY_MEMBERS.join(", ")}}`);
        return undefined;
      }
      const odd = Object.keys(v).filter((k) => !TYPOGRAPHY_MEMBERS.includes(k));
      const missing = TYPOGRAPHY_MEMBERS.filter((k) => !(k in v));
      if (odd.length > 0 || missing.length > 0) {
        problems.push(`${where}: a typography is exactly {${TYPOGRAPHY_MEMBERS.join(", ")}}`);
        return undefined;
      }
      const fontFamily = familyAt(v["fontFamily"], `${where}.fontFamily`);
      const fontSize = dimensionAt(v["fontSize"], `${where}.fontSize`);
      const fontWeight = weightAt(v["fontWeight"], `${where}.fontWeight`);
      const letterSpacing = dimensionAt(v["letterSpacing"], `${where}.letterSpacing`);
      const lineHeight = numberAt(v["lineHeight"], `${where}.lineHeight`);
      if (
        fontFamily === undefined ||
        fontSize === undefined ||
        fontWeight === undefined ||
        letterSpacing === undefined ||
        lineHeight === undefined
      ) {
        return undefined;
      }
      return { type, value: { fontFamily, fontSize, fontWeight, letterSpacing, lineHeight } };
    }
    default:
      problems.push(`${where}: has no $type`);
      return undefined;
  }
}

/** The files a permutation applies, each with the set or modifier that applies it, in order. */
function applied(r: Resolver, choice: Choice): { file: string; from: string }[] {
  return r.order.flatMap(({ kind, name }) => {
    if (kind === "set") return (r.sets.get(name) ?? []).map((file) => ({ file, from: name }));
    const m = r.modifiers.get(name);
    const context = choice[name] ?? m?.default ?? "";
    return (m?.contexts.get(context) ?? []).map((file) => ({ file, from: `${name}:${context}` }));
  });
}

/**
 * One permutation's tokens, by path and in the order the files first define them: the files
 * merged in resolution order, a later definition replacing an earlier one (its `$type` kept when
 * the later leaves it out), then every alias resolved. Throws with every problem it finds.
 */
export function resolve(source: Source, r: Resolver, choice: Choice): Map<string, Token> {
  const problems: string[] = [];
  const merged = new Map<string, Raw & { from: string }>();
  for (const { file, from } of applied(r, choice)) {
    const doc = source.files.get(file);
    if (doc === undefined) {
      problems.push(`${file}: the resolver names it, but it wasn't read`);
      continue;
    }
    for (const raw of tokensOf(file, doc, problems)) {
      const before = merged.get(raw.path);
      merged.set(raw.path, { ...raw, type: raw.type ?? before?.type, from });
    }
  }
  const done = new Map<string, Token>();
  const resolving = new Set<string>();
  const lookup =
    (from: string) =>
    (path: string, type: string): Value | undefined => {
      const target = merged.get(path);
      if (target === undefined) {
        problems.push(`${from}: aliases {${path}}, which isn't defined`);
        return undefined;
      }
      const t = one(path);
      if (t !== undefined && t.resolved.type !== type) {
        problems.push(`${from}: aliases {${path}}, a ${t.resolved.type}, where a ${type} belongs`);
        return undefined;
      }
      return t?.resolved;
    };
  const one = (path: string): Token | undefined => {
    const hit = done.get(path);
    if (hit !== undefined) return hit;
    const raw = merged.get(path);
    if (raw === undefined) return undefined;
    if (resolving.has(path)) {
      problems.push(`${raw.file}: ${path} is part of an alias cycle`);
      return undefined;
    }
    resolving.add(path);
    const where = `${raw.file}: ${path}`;
    const resolved = valueOf(raw.type ?? "", raw.value, where, lookup(where), problems);
    resolving.delete(path);
    if (resolved === undefined) return undefined;
    const target =
      typeof raw.value === "string" ? done.get(ALIAS.exec(raw.value)?.[1] ?? "") : undefined;
    const token: Token = {
      path,
      name: nameOf(path),
      from: raw.from,
      ...(raw.platforms === undefined ? {} : { platforms: raw.platforms }),
      ...(target === undefined ? {} : { aliasOf: target.aliasOf ?? target.path }),
      resolved,
    };
    done.set(path, token);
    return token;
  };
  for (const path of merged.keys()) one(path);
  const byName = new Map<string, string>();
  for (const t of done.values()) {
    const other = byName.get(t.name);
    if (other !== undefined) problems.push(`${t.path} and ${other} share the name ${t.name}`);
    byName.set(t.name, t.path);
  }
  if (problems.length > 0) throw new Problems([...new Set(problems)]);
  return new Map(
    [...merged.keys()].flatMap((path) => {
      const t = done.get(path);
      return t === undefined ? [] : [[path, t] as const];
    }),
  );
}

/**
 * The source checked whole: the resolver, every file it names read, every permutation resolved,
 * and each defining the same tokens, so a mode only ever overrides. Returns every permutation's
 * tokens, or throws with every problem.
 */
export function load(source: Source): {
  resolver: Resolver;
  permutations: { choice: Choice; tokens: Map<string, Token> }[];
} {
  const resolver = readResolver(source.resolver);
  const problems: string[] = [];
  for (const file of source.files.keys()) {
    if (!filesOf(resolver).includes(file)) problems.push(`${file}: the resolver doesn't name it`);
  }
  const permutations = choices(resolver).flatMap((choice) => {
    try {
      return [{ choice, tokens: resolve(source, resolver, choice) }];
    } catch (e) {
      problems.push(...(e instanceof Problems ? e.problems : [String(e)]));
      return [];
    }
  });
  const first = permutations[0];
  for (const p of permutations.slice(1)) {
    for (const [path, t] of p.tokens) {
      const was = first?.tokens.get(path)?.resolved.type;
      if (was !== undefined && was !== t.resolved.type) {
        problems.push(
          `${path} is a ${was} under ${JSON.stringify(first?.choice)} and a ${t.resolved.type} under ${JSON.stringify(p.choice)}: a mode keeps a token's $type`,
        );
      }
    }
    const differ = [
      ...[...p.tokens.keys()].filter((k) => !first?.tokens.has(k)),
      ...[...(first?.tokens.keys() ?? [])].filter((k) => !p.tokens.has(k)),
    ];
    for (const path of differ) {
      problems.push(
        `${path} is defined under ${JSON.stringify(p.choice)} or under ${JSON.stringify(first?.choice)}, not both: every permutation defines the same tokens`,
      );
    }
  }
  if (problems.length > 0) throw new Problems([...new Set(problems)]);
  return { resolver, permutations };
}

/** The problems `load` found, one per line, or the error it threw. */
export const problemsOf = (e: unknown): readonly string[] =>
  e instanceof Problems ? e.problems : [String(e)];

const COLOUR_MEMBERS = new Set(["colorSpace", "components", "alpha", "hex"]);

/**
 * A token file with every colour's `hex` written from its components, members in the order the
 * format lists them. A colour already right is unchanged, so filling twice changes nothing.
 */
export function fillHex(doc: Json): Json {
  if (Array.isArray(doc)) return doc.map(fillHex);
  if (!isObject(doc)) return doc;
  const components = numbers(doc["components"]);
  const [l, c, h] = components ?? [];
  if (doc["colorSpace"] !== "oklch" || l === undefined || c === undefined || h === undefined) {
    return Object.fromEntries(Object.entries(doc).map(([k, v]) => [k, fillHex(v)]));
  }
  const alpha = doc["alpha"];
  const rest = Object.entries(doc).filter(([k]) => !COLOUR_MEMBERS.has(k));
  return {
    colorSpace: "oklch",
    components: [l, c, h],
    ...(alpha === undefined ? {} : { alpha }),
    hex: toHex({ l, c, h }),
    ...Object.fromEntries(rest),
  };
}

const WIDTH = 100;

/**
 * JSON as the repository's formatter writes it: groups and tokens one member per line, their `$`
 * members first, and the value of a `$` member (`$value`, `$extensions`) on one line when it fits,
 * so a file `make tokens` writes passes `make format-check` unchanged.
 */
export function serialize(doc: Json): string {
  const flat = (v: Json): string => {
    if (Array.isArray(v)) return `[${v.map(flat).join(", ")}]`;
    if (isObject(v)) {
      const entries = Object.entries(v).map(([k, x]) => `${JSON.stringify(k)}: ${flat(x)}`);
      return entries.length === 0 ? "{}" : `{ ${entries.join(", ")} }`;
    }
    return JSON.stringify(v);
  };
  const out = (v: Json, indent: string, prefix: string, inValue: boolean): string => {
    const line = `${indent}${prefix}${flat(v)}`;
    const empty = isObject(v) ? Object.keys(v).length === 0 : !Array.isArray(v) || v.length === 0;
    if (empty || (inValue && line.length + 1 <= WIDTH)) return line;
    const inner = `${indent}  `;
    if (Array.isArray(v)) {
      const items = v.map((x) => out(x, inner, "", inValue));
      return `${indent}${prefix}[\n${items.join(",\n")}\n${indent}]`;
    }
    if (!isObject(v)) return line;
    const entries = Object.entries(v);
    const ordered = [
      ...entries.filter(([k]) => k.startsWith("$") && k !== "$root"),
      ...entries.filter(([k]) => !k.startsWith("$") || k === "$root"),
    ];
    const members = ordered.map(([k, x]) =>
      out(x, inner, `${JSON.stringify(k)}: `, inValue || (k.startsWith("$") && k !== "$root")),
    );
    return `${indent}${prefix}{\n${members.join(",\n")}\n${indent}}`;
  };
  return `${out(doc, "", "", false)}\n`;
}

const SHA256 = /^[0-9a-f]{64}$/;
const FONT_FILE = /^[\w.-]+\.woff2$/;
/** A path inside a release's archive: no parent step, no absolute path. */
const ARCHIVE_PATH = /^(?!\/)(?!.*(?:^|\/)\.\.(?:\/|$))[\w./[\]-]+$/;

export interface PinnedFile {
  /** Its name in the font's folder. */
  readonly file: string;
  /** Its path in the release's archive. */
  readonly from: string;
  readonly sha256: string;
}

/** A static face's weight, or a variable face's range of them. */
export type FaceWeight = number | readonly [number, number];

export interface PinnedFace extends PinnedFile {
  readonly weight: FaceWeight;
}

/** Whether a face draws `weight` itself, rather than the browser drawing it from a near one. */
export const covers = (face: FaceWeight, weight: number): boolean =>
  typeof face === "number" ? face === weight : face[0] <= weight && weight <= face[1];

/**
 * A bundled font's pin, design/fonts/<font>/font.json: the release its files are taken from,
 * unchanged, and the hash of each.
 */
export interface FontPin {
  readonly family: string;
  /** The generic family a platform falls back to: the only one the web has a metric face for. */
  readonly generic: "sans-serif";
  /** `owner/name` on GitHub. */
  readonly repository: string;
  readonly release: string;
  /** The release's asset the files come from, and its sha256. */
  readonly asset: string;
  readonly sha256: string;
  readonly licence: PinnedFile;
  readonly faces: readonly PinnedFace[];
}

export const PIN_FILE = "font.json";
/** What a font's folder may hold besides the files its pin records. */
const UNPINNED = new Set([PIN_FILE, "README.md"]);

/** The asset's download URL. */
export const assetUrl = (pin: FontPin) =>
  `https://github.com/${pin.repository}/releases/download/${pin.release}/${pin.asset}`;

/** A font's pin, checked, or throws with every problem. */
export function readFontPin(doc: Json, where: string): FontPin {
  const problems: string[] = [];
  const text = (o: JsonObject, key: string, re: RegExp, at: string): string => {
    const v = o[key];
    if (isString(v) && re.test(v)) return v;
    problems.push(`${at}.${key}: expected ${String(re)}`);
    return "";
  };
  const pinned = (v: Json | undefined, at: string, file: RegExp): PinnedFile => {
    if (!isObject(v)) {
      problems.push(`${at}: expected an object`);
      return { file: "", from: "", sha256: "" };
    }
    return {
      file: text(v, "file", file, at),
      from: text(v, "from", ARCHIVE_PATH, at),
      sha256: text(v, "sha256", SHA256, at),
    };
  };
  if (!isObject(doc)) throw new Problems([`${where}: expected an object`]);
  if (doc["generic"] !== "sans-serif") problems.push(`${where}.generic: only "sans-serif"`);
  const rawFaces = doc["faces"];
  const faces = (Array.isArray(rawFaces) ? rawFaces : []).map((f: Json, i: number) => {
    const at = `${where}.faces[${i}]`;
    const raw = isObject(f) ? f["weight"] : undefined;
    const whole = (w: Json | undefined): w is number =>
      isNumber(w) && Number.isInteger(w) && w >= 1 && w <= 1000;
    let weight: FaceWeight = 0;
    if (whole(raw)) weight = raw;
    else if (
      Array.isArray(raw) &&
      raw.length === 2 &&
      whole(raw[0]) &&
      whole(raw[1]) &&
      raw[0] < raw[1]
    ) {
      weight = [raw[0], raw[1]];
    } else {
      problems.push(`${at}.weight: a whole number from 1 to 1000, or a range [lightest, heaviest]`);
    }
    return { ...pinned(f, at, FONT_FILE), weight };
  });
  if (faces.length === 0) problems.push(`${where}.faces: at least one face`);
  const overlap = faces.some((a, i) =>
    faces.some((b, j) => {
      if (i >= j) return false;
      const [lo, hi] = typeof b.weight === "number" ? [b.weight, b.weight] : b.weight;
      const [alo, ahi] = typeof a.weight === "number" ? [a.weight, a.weight] : a.weight;
      return alo <= hi && lo <= ahi;
    }),
  );
  if (overlap) problems.push(`${where}.faces: a weight twice`);
  const pin: FontPin = {
    family: text(doc, "family", /^[A-Za-z][\w ]*$/, where),
    generic: "sans-serif",
    repository: text(doc, "repository", /^[\w.-]+\/[\w.-]+$/, where),
    release: text(doc, "release", /^v\d+\.\d+\.\d+$/, where),
    asset: text(doc, "asset", /^[\w.-]+\.zip$/, where),
    sha256: text(doc, "sha256", SHA256, where),
    licence: pinned(doc["licence"], `${where}.licence`, /^OFL\.txt$/),
    faces,
  };
  if (problems.length > 0) throw new Problems(problems);
  return pin;
}

/**
 * Where a font's folder isn't what its pin records: a file whose bytes don't hash to its sha256,
 * one it records that is missing, or one it doesn't record.
 */
export function fontProblems(
  dir: string,
  pin: FontPin,
  files: ReadonlyMap<string, Uint8Array>,
  sha256: (bytes: Uint8Array) => string,
): string[] {
  const recorded = [pin.licence, ...pin.faces];
  const problems = recorded.flatMap(({ file, sha256: want }) => {
    const bytes = files.get(file);
    if (bytes === undefined) return [`${dir}/${file}: missing, and ${PIN_FILE} records it`];
    const got = sha256(bytes);
    return got === want ? [] : [`${dir}/${file}: sha256 ${got}, not the pinned ${want}`];
  });
  const names = new Set(recorded.map((f) => f.file));
  for (const file of files.keys()) {
    if (!names.has(file) && !UNPINNED.has(file)) {
      problems.push(`${dir}/${file}: ${PIN_FILE} doesn't record it`);
    }
  }
  return problems;
}
