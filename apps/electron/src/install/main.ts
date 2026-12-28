import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Parts } from "./files.ts";
import { installOnLinux, removeFromLinux } from "./linux.ts";
import { installOnMac, removeFromMac } from "./mac.ts";

const APP = fileURLToPath(new URL("../..", import.meta.url));
const PARTS: Parts = {
  app: APP,
  electron: join(APP, "node_modules", "electron", "dist"),
  icon: join(APP, "..", "web", "public", "icon.svg"),
  font: join(APP, "..", "..", "design", "fonts", "geist"),
};

/** Where this system keeps one person's apps, and how one gets there and goes. */
function here() {
  if (process.platform === "darwin") {
    const applications = join(homedir(), "Applications");
    return {
      install: () => installOnMac(PARTS, applications),
      remove: () => removeFromMac(applications),
      kept: join(homedir(), "Library", "Application Support", "Bazhen"),
    };
  }
  if (process.platform === "linux") {
    const share = process.env["XDG_DATA_HOME"] || join(homedir(), ".local", "share");
    const config = process.env["XDG_CONFIG_HOME"] || join(homedir(), ".config");
    return {
      install: () => installOnLinux(PARTS, share),
      remove: () => removeFromLinux(share),
      kept: join(config, "Bazhen"),
    };
  }
  throw new Error(`the desktop app isn't built for ${process.platform}`);
}

const system = here();
const [what] = process.argv.slice(2);
if (what === "install") {
  console.log(`Installed ${system.install()}. Start Bazhen from your launcher.`);
  console.log("If Bazhen runs an older build: make build, then bazhen stop, then bazhen start.");
} else if (what === "remove") {
  system.remove();
  console.log(`Removed. Its data stays in ${system.kept}.`);
} else {
  throw new Error("say install or remove");
}
