import { cpSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, sep } from "node:path";
import { FONT } from "../own-font.ts";

/** What an installed app is made of. */
export interface Parts {
  /** The folder of apps/electron, built. */
  readonly app: string;
  /** The folder Electron's program is in, as its package downloads it. */
  readonly electron: string;
  /** The app's icon, an SVG. */
  readonly icon: string;
  /** The folder of the web client's text face, with its licence. */
  readonly font: string;
}

/** Copies a folder as it is: its links as links, as a Mac framework's are. */
export const copyFolder = (from: string, to: string): void =>
  cpSync(from, to, { recursive: true, verbatimSymlinks: true });

export function writeFile(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** Puts the built app in `resources`, where Electron looks for one, in place of its own sample. */
export function addApp({ app, font }: Parts, resources: string): void {
  rmSync(join(resources, "default_app.asar"), { force: true });
  const { name, version, type, main, productName } = JSON.parse(
    readFileSync(join(app, "package.json"), "utf8"),
  );
  const manifest = { name, version, type, main, productName };
  writeFile(join(resources, "app", "package.json"), JSON.stringify(manifest));
  const built = join(app, "dist");
  const installer = join(built, "install") + sep;
  cpSync(built, join(resources, "app", "dist"), {
    recursive: true,
    filter: (path) => !`${path}${sep}`.startsWith(installer) && !path.endsWith(".tsbuildinfo"),
  });
  cpSync(join(font, FONT), join(resources, "app", FONT));
  cpSync(join(font, "OFL.txt"), join(resources, "app", "Geist-OFL.txt"));
}

/** Has `make` build a folder beside `to`, and only then puts it in the place of what is at `to`. */
export function replaceFolder(to: string, make: (fresh: string) => void): void {
  const fresh = `${to}.new`;
  const old = `${to}.old`;
  rmSync(fresh, { recursive: true, force: true });
  rmSync(old, { recursive: true, force: true });
  mkdirSync(dirname(to), { recursive: true });
  make(fresh);
  // An app that is running goes on from the files it has open.
  try {
    renameSync(to, old);
  } catch (error) {
    if (!isMissing(error)) throw error;
  }
  renameSync(fresh, to);
  rmSync(old, { recursive: true, force: true });
}

const isMissing = (error: unknown) =>
  error instanceof Error && "code" in error && error.code === "ENOENT";
