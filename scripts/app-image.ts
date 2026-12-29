// The desktop app's AppImage: the app's folder with a start script of ours, packed by the tools
// electron-builder has for it. electron-builder's own last step isn't used: its start script gives up
// Chromium's sandbox by itself where the system refuses it, and it adds old libraries without a licence.
import { execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  mkdirSync,
  openSync,
  readFileSync,
  closeSync,
  rmSync,
  symlinkSync,
  writeFileSync,
  writeSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Arch } from "electron-builder";
import { APP_ID } from "../apps/electron/src/app-id.ts";
import { launcherEntry } from "../apps/electron/src/install/entry.ts";

const at = (path: string) => fileURLToPath(new URL(`../${path}`, import.meta.url));

/**
 * AppImage's own runtime as electron-builder has it under this name, held by a checksum there. It is
 * the first part of the file and mounts the rest. Unlike the default, it needs no libfuse2, which
 * Ubuntu no longer comes with.
 */
const TOOLS = "1.0.3";

/** The files of an AppImage of the app in `app`, in the new folder `stage`. */
export function layOut(app: string, stage: string): void {
  cpSync(app, stage, { recursive: true, verbatimSymlinks: true });
  copyFileSync(at("apps/electron/pack/app-run.sh"), join(stage, "AppRun"));
  chmodSync(join(stage, "AppRun"), 0o755);
  // For the tools that add an AppImage to a desktop. They put its own path in place of the program.
  writeFileSync(join(stage, `${APP_ID}.desktop`), launcherEntry("AppRun"));
  copyFileSync(at("apps/web/public/icon.svg"), join(stage, `${APP_ID}.svg`));
  symlinkSync(`${APP_ID}.svg`, join(stage, ".DirIcon"));
  cpSync(at("licences/appimage-runtime"), join(stage, "licences-appimage"), { recursive: true });
}

/** Packs the app in `app` as the AppImage `to`, by way of `stage`, for a processor of kind `arch`. */
export async function appImage(app: string, stage: string, to: string, arch: Arch): Promise<void> {
  // Only here: it changes the lines that Node says an error or a test is at, for all that is loaded.
  const { getAppImageTools } = await import("app-builder-lib/out/toolsets/linux.js");
  const { mksquashfs, runtime } = await getAppImageTools(TOOLS, arch);
  const head = readFileSync(runtime);
  rmSync(stage, { recursive: true, force: true });
  mkdirSync(stage, { recursive: true });
  layOut(app, stage);
  // As electron-builder calls it.
  const options = "-all-root -noappend -no-progress -quiet -no-xattrs -no-fragments -comp zstd";
  execFileSync(mksquashfs, [stage, to, "-offset", String(head.length), ...options.split(" ")], {
    stdio: ["ignore", "ignore", "inherit"],
  });
  const file = openSync(to, "r+");
  try {
    writeSync(file, head, 0, head.length, 0);
  } finally {
    closeSync(file);
  }
  chmodSync(to, 0o755);
  rmSync(stage, { recursive: true });
}
