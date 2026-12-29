// What a build may leave of whoever made it in a file people download, which is nobody's business: the
// computer's name, the user's, and the folders it was made in. `node scripts/builder-traces.ts
// <file or folder>...` fails where one is in there, also inside a .tar.gz and the daemon's page.
import { readFileSync, readdirSync, lstatSync, readlinkSync, realpathSync } from "node:fs";
import { homedir, hostname, tmpdir, userInfo } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";
import { isMain } from "./is-main.ts";
import { packsIn, unpacked } from "./page-pack.ts";

export interface Builder {
  readonly computer: string;
  readonly user: string;
  /** Their home, the checkout, and the folder for what is passing. */
  readonly folders: readonly string[];
}

const ROOT = fileURLToPath(new URL("../", import.meta.url));

/**
 * The folders that tell of whoever has the home `home`, the checkout `root` and the folder `passing` for
 * what is passing, each by both names where a link leads to it, as to a Mac's.
 */
export function foldersOf(home: string, root: string, passing: string): string[] {
  const own = [home, root];
  // Everybody's says nothing of anyone. A Mac's is one of a few folders in one of the user's own.
  if (realpathSync(passing) !== realpathSync("/tmp")) {
    own.push(/\/T\/?$/.test(passing) ? dirname(passing) : passing);
  }
  const plain = own.map((folder) => folder.replace(/\/+$/, ""));
  return [...new Set([...plain, ...plain.map((folder) => realpathSync(folder))])];
}

export function thisBuilder(): Builder {
  return {
    // Without its network's name, with which it is found too.
    computer: hostname().replace(/\..*/, ""),
    user: userInfo().username,
    folders: foldersOf(homedir(), ROOT, tmpdir()),
  };
}

const NAME = /[\w-]/;
/** Where everybody finds Bazhen, which has its owner's name in it. */
const PUBLIC = "github.com/inkless/bazhen";

/** Whether `needle` is in `text` as a word of its own. */
function hasWord(text: string, needle: string): boolean {
  for (let at = text.indexOf(needle); at >= 0; at = text.indexOf(needle, at + 1)) {
    const after = text[at + needle.length] ?? "";
    if (!NAME.test(text[at - 1] ?? "") && !NAME.test(after)) return true;
  }
  return false;
}

/** What of `builder` is in `data`, each as it would be said to them. */
export function tracesIn(data: Buffer, { computer, user, folders }: Builder): string[] {
  // A Mac's programs write some text with two bytes a letter, from an even place or an odd one.
  const texts = [
    data.toString("latin1"),
    data.toString("utf16le"),
    data.subarray(1).toString("utf16le"),
  ];
  const has = (is: (text: string) => boolean) => texts.some(is);
  return [
    ...folders
      .filter((folder) => has((text) => hasWord(text, folder)))
      .map((folder) => `the folder ${folder}`),
    ...(has((text) => hasWord(text, computer)) ? [`the computer's name, ${computer}`] : []),
    // Alone it may be a word like any other, as `runner` is on GitHub's computers.
    ...(has((text) => {
      const own = text.replaceAll(PUBLIC, "");
      return [`/${user}/`, `${user}@`, `\0${user}\0`].some((form) => own.includes(form));
    })
      ? [`the user's name, ${user}`]
      : []),
  ];
}

/** `data`, named `name`, and all that is packed in it. */
function* within(name: string, data: Buffer): Generator<[string, Buffer]> {
  yield [name, data];
  if (/\.t?gz$/.test(name)) yield* within(`${name} (unpacked)`, gunzipSync(data));
  for (const pack of packsIn(data)) {
    for (const [file, bytes] of unpacked(pack)) yield [`${name}: ${file}`, bytes];
  }
}

/** Each file under `path`, or `path` itself where it is one. */
export function filesAt(path: string): string[] {
  if (!lstatSync(path).isDirectory()) return [path];
  return readdirSync(path)
    .toSorted()
    .flatMap((name) => filesAt(join(path, name)));
}

/** What is wrong with the files at `path`; `isKnown` passes over one that came as it is. */
export function traceFailures(
  path: string,
  builder: Builder,
  isKnown: (file: string, data: Buffer) => boolean = () => false,
): string[] {
  return filesAt(path).flatMap((file) => {
    const named = tracesIn(Buffer.from(file.slice(path.length)), builder);
    if (lstatSync(file).isSymbolicLink()) {
      const leads = tracesIn(Buffer.from(readlinkSync(file)), builder);
      return [...named, ...leads].map((trace) => `${file}, a link, names ${trace}`);
    }
    const data = readFileSync(file);
    if (isKnown(file, data)) return [];
    return [...within(file, data)].flatMap(([name, bytes]) =>
      [...(bytes === data ? named : []), ...tracesIn(bytes, builder)].map(
        (trace) => `${name} has ${trace}`,
      ),
    );
  });
}

if (isMain(import.meta)) {
  const paths = process.argv.slice(2);
  if (paths.length === 0) {
    console.error("usage: node scripts/builder-traces.ts <file or folder>...");
    process.exit(2);
  }
  const builder = thisBuilder();
  const failures = paths.flatMap((path) => traceFailures(path, builder));
  if (failures.length > 0) {
    console.error(`It says who built it:\n${failures.map((f) => `  - ${f}`).join("\n")}`);
    process.exit(1);
  }
}
