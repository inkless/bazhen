import { execFileSync } from "node:child_process";
import { copyFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { APP_ID } from "../app-id.ts";
import { type Parts, addApp, copyFolder, replaceFolder } from "./files.ts";

const bundleIn = (applications: string) => join(applications, "Bazhen.app");

/** Runs one of a Mac's own programs, and throws if it fails. */
type Run = (program: string, args: readonly string[]) => void;

const runs: Run = (program, args) => {
  execFileSync(program, [...args], {});
};

/** What the bundle's Info.plist says of the app in place of Electron. */
const SAYS = {
  CFBundleDisplayName: "Bazhen",
  CFBundleIdentifier: APP_ID,
  CFBundleName: "Bazhen",
  CFBundleIconFile: "bazhen.icns",
} as const;

/**
 * Installs the app in the folder `applications`, and gives its bundle. The helpers inside keep
 * Electron's name, which Electron falls back to.
 */
export function installOnMac(parts: Parts, applications: string, run: Run = runs): string {
  const bundle = bundleIn(applications);
  replaceFolder(bundle, (fresh) => {
    copyFolder(join(parts.electron, "Electron.app"), fresh);
    const contents = join(fresh, "Contents");
    addApp(parts.app, join(contents, "Resources"));
    copyFileSync(join(parts.app, "bazhen.icns"), join(contents, "Resources", "bazhen.icns"));
    const plist = join(contents, "Info.plist");
    for (const [key, value] of Object.entries(SAYS)) {
      run("plutil", ["-replace", key, "-string", value, plist]);
    }
    // Signed by no one: what changed above broke Electron's own signature, a Mac starts nothing
    // unsigned, and notifications ask for one.
    run("codesign", ["--force", "--deep", "--sign", "-", fresh]);
  });
  return bundle;
}

export const removeFromMac = (applications: string): void =>
  rmSync(bundleIn(applications), { recursive: true, force: true });
