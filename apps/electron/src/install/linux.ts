import { copyFileSync, mkdirSync, renameSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { APP_ID } from "../app-id.ts";
import { launcherEntry } from "./entry.ts";
import { type Parts, addApp, copyFolder, replaceFolder, writeFile } from "./files.ts";

const PROGRAM = "bazhen-desktop";

const placesIn = (share: string) => ({
  folder: join(share, PROGRAM),
  entry: join(share, "applications", `${APP_ID}.desktop`),
  icon: join(share, "icons", "hicolor", "scalable", "apps", `${APP_ID}.svg`),
});

/** Installs the app for the person whose data folder is `share`, and gives its launcher entry. */
export function installOnLinux(parts: Parts, share: string): string {
  const { folder, entry, icon } = placesIn(share);
  replaceFolder(folder, (fresh) => {
    copyFolder(parts.electron, fresh);
    renameSync(join(fresh, "electron"), join(fresh, PROGRAM));
    addApp(parts.app, join(fresh, "resources"));
  });
  mkdirSync(dirname(icon), { recursive: true });
  copyFileSync(parts.icon, icon);
  writeFile(entry, launcherEntry(join(folder, PROGRAM)));
  return entry;
}

/** Takes away all `installOnLinux` put in `share`. */
export function removeFromLinux(share: string): void {
  const { folder, entry, icon } = placesIn(share);
  for (const path of [entry, icon, folder]) rmSync(path, { recursive: true, force: true });
}
