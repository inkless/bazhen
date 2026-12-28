import { cpSync, readdirSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { FONT } from "../own-font.ts";
import { type Parts, writeFile } from "./files.ts";

/** What the app is made of, with files in the program's place, and an empty data folder. */
export function madeUpParts(home: string): Parts & { share: string } {
  const app = join(home, "app");
  const manifest = { name: "app", main: "dist/main.js", type: "module", devDependencies: {} };
  writeFile(join(app, "package.json"), JSON.stringify(manifest));
  for (const file of ["main.js", "install/main.js"]) writeFile(join(app, "dist", file), file);
  const electron = join(home, "electron");
  writeFile(join(electron, "resources", "default_app.asar"), "a sample");
  symlinkSync("electron", join(electron, "link"));
  cpSync("/bin/true", join(electron, "electron"));
  writeFile(join(app, "bazhen.icns"), "an icon");
  const icon = join(home, "icon.svg");
  writeFile(icon, "<svg/>");
  const font = join(home, "font");
  for (const file of [FONT, "OFL.txt"]) writeFile(join(font, file), file);
  return { app, electron, icon, font, share: join(home, "share") };
}

/** Every file and link under `folder`, by its path there. */
export const filesIn = (folder: string) =>
  readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => !entry.isDirectory())
    .map((entry) => join(entry.parentPath, entry.name).slice(folder.length + 1))
    .toSorted();
