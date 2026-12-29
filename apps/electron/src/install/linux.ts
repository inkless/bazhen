import { copyFileSync, mkdirSync, renameSync, rmSync, utimesSync } from "node:fs";
import { dirname, join } from "node:path";
import { APP_ID } from "../app-id.ts";
import { launcherEntry } from "./entry.ts";
import { type Parts, addApp, copyFolder, replaceFolder, writeFile } from "./files.ts";

const PROGRAM = "bazhen-desktop";

function placesIn(share: string) {
  const theme = join(share, "icons", "hicolor");
  return {
    folder: join(share, PROGRAM),
    entry: join(share, "applications", `${APP_ID}.desktop`),
    theme,
    icon: join(theme, "scalable", "apps", `${APP_ID}.svg`),
  };
}

/** Installs the app for the person whose data folder is `share`, and gives its launcher entry. */
export function installOnLinux(parts: Parts, share: string): string {
  const { folder, entry, theme, icon } = placesIn(share);
  replaceFolder(folder, (fresh) => {
    copyFolder(parts.electron, fresh);
    renameSync(join(fresh, "electron"), join(fresh, PROGRAM));
    addApp(parts, join(fresh, "resources"));
  });
  mkdirSync(dirname(icon), { recursive: true });
  copyFileSync(parts.icon, icon);
  // A desktop that keeps a list of icons reads them again only when the theme's own folder is newer
  // than the list (the Icon Theme Specification, "Implementation Notes").
  const now = new Date();
  utimesSync(theme, now, now);
  writeFile(entry, launcherEntry(join(folder, PROGRAM)));
  return entry;
}

/** Takes away all `installOnLinux` put in `share`. */
export function removeFromLinux(share: string): void {
  const { folder, entry, icon } = placesIn(share);
  for (const path of [entry, icon, folder]) rmSync(path, { recursive: true, force: true });
}
