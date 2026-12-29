// The licences of what is in the web page: of each package with code in it, and of the icons and
// colours this repository copied from others. The fonts' are files of their own in the page.
import { existsSync, readFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "smol-toml";

const ROOT = fileURLToPath(new URL("../", import.meta.url));

/** The licences a dependency may have: one list for crates and packages, which cargo-deny reads. */
function allowedLicences(): readonly unknown[] {
  const { licenses } = parse(readFileSync(join(ROOT, "deny.toml"), "utf8"));
  const allow: unknown = Reflect.get(Object(licenses), "allow");
  if (!Array.isArray(allow)) throw new Error("deny.toml has no list of licences");
  return allow;
}

/**
 * Whether `licence`, as a package.json names it, is allowed by `list`. It reads a name, and names
 * joined by OR or by AND: anything else isn't allowed until this can read it.
 */
export function isAllowed(licence: unknown, list: readonly unknown[]): boolean {
  if (typeof licence !== "string") return false;
  const allowed = new Set(list.map((name) => String(name).toLowerCase()));
  const has = (name: string) => allowed.has(name.toLowerCase());
  const named = licence.replace(/^\((.*)\)$/, "$1");
  return named.includes(" OR ")
    ? !/[()]| AND /.test(named) && named.split(" OR ").some(has)
    : named.split(" AND ").every(has);
}

/** The licence of the package in `folder`, with every text it brings of it. */
export async function packageLicence(folder: string): Promise<string> {
  const made: unknown = JSON.parse(await readFile(join(folder, "package.json"), "utf8"));
  const [name, version, licence] = ["name", "version", "license"].map((key): unknown =>
    Reflect.get(Object(made), key),
  );
  const called = `${String(name)} ${String(version)}`;
  if (licence === undefined)
    throw new Error(`${called} names no licence, so it can't be in the page`);
  const under = typeof licence === "string" ? licence : JSON.stringify(licence);
  if (!isAllowed(licence, allowedLicences())) {
    throw new Error(
      `${called} is under ${under}, which isn't on deny.toml's list of licences, so it ` +
        "can't be in the page. To allow it, add it there and say in the commit what needs it.",
    );
  }
  const files = (await readdir(folder)).filter((file) =>
    /^(?:licen[cs]e|copying|notice)\b/i.test(file),
  );
  const texts = await Promise.all(
    files.toSorted().map((file) => readFile(join(folder, file), "utf8")),
  );
  return [`${called} (${under})`, ...texts].join("\n\n").trim();
}

/** The licences of the icons and of each theme's colours, which are in the page as code of ours. */
export async function copiedLicences(root = ROOT): Promise<string[]> {
  const themes = "design/tokens/themes";
  const names = (await readdir(join(root, themes))).toSorted();
  const copied = [
    ["The icons", "design/icons"],
    ...names.map((name) => [`The colours of ${name}`, `${themes}/${name}`]),
  ];
  return Promise.all(
    copied.map(async ([what = "", folder = ""]) => {
      const file = ["LICENSE", "NOTICE"].find((name) => existsSync(join(root, folder, name)));
      if (file === undefined) throw new Error(`${folder} has neither a LICENSE nor a NOTICE`);
      return `${what} (${folder})\n\n${(await readFile(join(root, folder, file), "utf8")).trim()}`;
    }),
  );
}
