// The kill check on the built page, which a release runs on the very bytes its daemon will carry:
// `node scripts/page-check.ts <pack> <page>` reads the packed web build once, checks every file in
// it, and writes what it read to <page>. It stops the release where it finds a way to send a signal
// or start a program, and where there is a file it can't read or doesn't know.
//
// Its scripts are minified, so the scan reads each as `make format` would write it.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { format } from "oxfmt";
import { isMain } from "./is-main.ts";
import { type PageFiles, unpacked } from "./page-pack.ts";
import { rawSignalCalls, startsKill, tsCode } from "./signal-paths.ts";

/** The files that run nothing, by their names' ends, a text by its whole name: searched for `NAMES` alone. */
const INERT =
  /(?:\.(?:css|webmanifest|woff2)|^(?:build-id|licences\.txt|fonts\/(?:LICENSE|Geist-OFL)\.txt))$/;
/** A picture, which runs nothing either, where the file begins as every PNG does. */
const PICTURE = /\.png$/;
const PNG_SIGNATURE = Buffer.from("89504e470d0a1a0a", "hex");
const SCRIPT = /\.js$/;
/** What may hold scripts between its tags. */
const MARKUP = /\.(?:html|svg)$/;

/** What no file may name: Node's ways to start a program or send a signal. */
const NAMES = new RegExp(
  [
    "child_process|getBuiltinModule|node:cluster",
    String.raw`\b(?:execve|_debugProcess)\b`,
    String.raw`\b(?:from|import|require)\s*\(?\s*["'\x60]cluster(?=["'\x60])`,
    String.raw`\bprocess\s*(?:\?\.|\.)\s*(?:_?kill|abort|binding|_linkedBinding|dlopen)\b`,
  ].join("|"),
  "g",
);

/** `eval`, `new Function` and `Function(…)` with something in it: code made of text. */
const MADE_CODE = /\beval\b|\bnew\s+Function\b|\bFunction\s*\((?!\s*(?:(["'`])\1\s*)?\))/g;

/**
 * The word lists the code view colours a language by that name `kill`, as a function, a command or a
 * keyword, each by the hash of all the scan reports of it. A list that changes is reported until
 * someone has read it again.
 */
const WORD_LISTS: Readonly<Record<string, string>> = {
  f62ab4123936d4941ec209ce4d511157813f6eb4f9cffd46d0154efa88548261: "PHP's functions",
  "4946fc335eb3b4fa9c2e8e9a748f13af31e9a924228bc9a7c5fde709c34563ee": "the shell's commands",
  de4a40902955011e81451697942dfc2d1f0788ee0bbb50ac54729bc9da72e8c1: "SQL's keywords",
};

const sha256 = (data: string | Uint8Array) => createHash("sha256").update(data).digest("hex");
const shown = (text: string) => JSON.stringify(text.length > 80 ? `${text.slice(0, 80)}…` : text);

/**
 * A control character in a literal, as itself or as an escape: a key such as Ctrl+C, typed into a
 * terminal, where what follows it is a line of its own.
 */
const TYPED_KEY = /(?![\t\n\r])\p{Cc}|\\(?:x[01][\da-f]|u00[01][\da-f]|u\{0*[01]?[\da-f]\})/giu;

/** What `code`, a script of the page's called `name`, may not hold. */
async function scriptFailures(name: string, code: string): Promise<string[]> {
  const { code: written, errors } = await format("page.js", code);
  if (errors.length > 0) return [`${name}: it can't be read as a script: ${errors[0]?.message}`];
  // Of a string only its quotes are left in `blanked`, and `kept` has what is between them.
  const literals: Parameters<typeof tsCode>[2] = [];
  const [blanked, kept] = [tsCode(written), tsCode(written, true, literals)];
  const typed = literals
    .filter(
      ({ line }) => line.search(TYPED_KEY) >= 0 && startsKill(line.replaceAll(TYPED_KEY, "\n")),
    )
    .map(({ body }) => `a kill by "${body}"`);
  const calls = rawSignalCalls("page.js", written).map(({ call }) => call);
  const signals = [...new Set([...calls, ...typed])]
    .filter((call) => !Object.hasOwn(WORD_LISTS, sha256(call)))
    .map((call) => `${name}: ${shown(call)} (sha256 ${sha256(call)})`);
  const made = [...kept.matchAll(MADE_CODE)]
    .filter((m) => blanked.startsWith(m[0].slice(0, 4), m.index))
    .map((m) => `${name}: ${shown(m[0])} runs text as code`);
  return [...signals, ...made];
}

/** Where markup starts a comment, or opens or closes a script, by a name with an XML prefix too. */
const MARK = /<!--|<\/?(?:[^\s<>/]*:)?script/i;
/** The rest of a tag that opens a script: attributes with no value or a quoted one, read whole. */
const OPENED = /^(?:[\t\n\f\r ]+[a-z][\w:-]*(?:="[^"&]*")?)*[\t\n\f\r ]*>/i;
/** The rest of a tag that closes one, which a browser takes for the end whatever it holds. */
const CLOSED = /^(?:[\t\n\f\r /][^"'>]*)?>/;
/** What a script in markup may not hold, as it could be a tag or a comment to a browser. */
const TAG = /<[a-z!/?]/i;

/** A character by its name or number, which an SVG's script is read with, and an HTML page's isn't. */
const REFERENCE = /(?<!&)&(?:#\w+|[\p{L}_:][\p{L}\p{N}_:.-]*);/u;

/**
 * The scripts written in `text`, each with its tag's attributes, and `rest`, all of it but their
 * code. It knows a script and a comment in their plain forms alone: at anything else it stops, and
 * `unread` is where.
 */
function scriptsIn(text: string) {
  const scripts: { attributes: string; code: string }[] = [];
  let [rest, at] = ["", 0];
  for (;;) {
    const start = text.slice(at).search(MARK) + at;
    if (start < at) return { scripts, rest: rest + text.slice(at), unread: undefined };
    rest += text.slice(at, start);
    const unread = { scripts, rest, unread: text.slice(start, start + 80) };
    if (text.startsWith("<!--", start)) {
      // As a browser does: `<!-->` is a whole comment.
      const last = text.indexOf("-->", start + 2);
      at = last + "-->".length;
      const comment = text.slice(start + 4, at);
      if (last < 0 || comment.includes("--!>") || comment.search(MARK) >= 0) return unread;
      rest += comment;
      continue;
    }
    const from = start + "<script".length;
    const attributes = OPENED.exec(text.slice(from))?.[0];
    if (!/^<script$/i.test(text.slice(start, from)) || attributes === undefined) return unread;
    const code = text.slice(from + attributes.length).split(/<\/script/i, 1)[0] ?? "";
    const end = from + attributes.length + code.length + "</script".length;
    const closed = CLOSED.exec(text.slice(end))?.[0];
    if (closed === undefined || TAG.test(code) || REFERENCE.test(code)) return unread;
    scripts.push({ attributes, code });
    rest += attributes;
    at = end + closed.length;
  }
}

/**
 * What `text`, markup called `name`, may not hold: what its scripts may not, a script that is
 * neither written between its tags nor one of `files`, as a handler is or one from another site, and
 * a `<base>`, which would take every address in it elsewhere.
 */
async function markupFailures(name: string, text: string, files: PageFiles): Promise<string[]> {
  const { scripts, rest, unread } = scriptsIn(text);
  const out = await Promise.all(
    scripts.map(async ({ attributes, code }, i) => [
      ...[...attributes.matchAll(/\s(?:src|(?:xlink:)?href)(?:="([^"]*)")?(?=[\s>])/gi)]
        .map(([, src = ""]) => src)
        .filter((src) => !src.startsWith("/") || !files.has(src.slice(1)))
        .map((src) => `${name}: it loads ${shown(src)}, which isn't in the page`),
      ...(await scriptFailures(`${name}, script ${i + 1}`, code)),
    ]),
  );
  const other = unread ?? /<base\b|[\s"'/]on\w+\s*=|javascript:/i.exec(rest)?.[0];
  return [
    ...out.flat(),
    ...(other === undefined ? [] : [`${name}: a script the check can't read, at ${shown(other)}`]),
  ];
}

/** Everything in the built page that a release must not carry, a line each. */
export async function pageFailures(files: PageFiles): Promise<string[]> {
  const out: string[] = [];
  if (!files.has("index.html")) out.push("There is no index.html.");
  if (![...files.keys()].some((name) => SCRIPT.test(name))) out.push("There is no script.");
  for (const [name, bytes] of files) {
    // A character for each byte, so a font is searched as well.
    for (const m of Buffer.from(bytes).toString("latin1").matchAll(NAMES))
      out.push(`${name}: it names ${m[0]}`);
    if (INERT.test(name)) continue;
    if (PICTURE.test(name)) {
      if (!PNG_SIGNATURE.equals(bytes.subarray(0, PNG_SIGNATURE.length)))
        out.push(`${name}: it doesn't begin as a PNG does`);
      continue;
    }
    if (!SCRIPT.test(name) && !MARKUP.test(name)) {
      out.push(`${name}: a kind of file the check doesn't know`);
      continue;
    }
    let text: string;
    try {
      text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    } catch {
      out.push(`${name}: it isn't UTF-8`);
      continue;
    }
    const failures = SCRIPT.test(name)
      ? scriptFailures(name, text)
      : markupFailures(name, text, files);
    out.push(...(await failures));
  }
  return out;
}

if (isMain(import.meta)) {
  const [from, to, ...more] = process.argv.slice(2);
  if (from === undefined || to === undefined || more.length > 0) {
    console.error("usage: node scripts/page-check.ts <pack> <page>");
    process.exit(2);
  }
  const pack = readFileSync(from);
  const files = unpacked(pack);
  const failures = await pageFailures(files);
  if (failures.length > 0) {
    console.error(
      `The page can't go into a release:\n${failures.map((f) => `  - ${f}`).join("\n")}`,
    );
    process.exit(1);
  }
  writeFileSync(to, pack);
  console.log(
    `checked ${files.size} files of the page: ${pack.length} bytes, sha256 ${sha256(pack)}`,
  );
}
