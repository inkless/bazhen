import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** Where story files are, as the gallery globs them: the web apps' source and the design system's. */
const SOURCES = ["../../apps/web/src/", "../../apps/poc/src/", "../../packages/web-ui/src/"].map(
  (dir) => fileURLToPath(new URL(dir, import.meta.url)),
);

/** Where the new app's screens are, whose stories have no baselines (docs/standards/testing.md). */
export const SCREENS = fileURLToPath(new URL("../../apps/web/src/screens/", import.meta.url));

/** As the gallery's own: `WithIcon` is `with-icon`. */
const kebab = (name: string) =>
  name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .filter((word) => word !== "")
    .map((word) => word.toLowerCase())
    .join("-");

/**
 * The id of every story the story files under `dirs` export, read from their source, so the
 * gallery's spec can make a test of each before any page opens: the title of each file's default
 * export and the name of each `export const`, as `apps/web/src/gallery/gallery.ts` names them.
 * The spec checks the list against the gallery's own.
 */
export function storyIdsInSource(dirs: readonly string[] = SOURCES): string[] {
  const ids: string[] = [];
  for (const dir of dirs) {
    for (const file of readdirSync(dir, { recursive: true })) {
      if (typeof file !== "string" || !file.endsWith(".stories.tsx")) continue;
      const text = readFileSync(join(dir, file), "utf8");
      const title = /^export default \{\s*title:\s*"([^"]+)"/m.exec(text)?.[1];
      if (title === undefined) throw new Error(`${file}: no title in its default export`);
      for (const [, name] of text.matchAll(/^export const (\w+)/gm)) {
        ids.push(`${kebab(title)}--${kebab(name ?? "")}`);
      }
    }
  }
  return ids.toSorted();
}
