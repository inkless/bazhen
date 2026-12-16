// The web app's own Vite config in `--mode gallery`, as `make gallery-preview` runs it: a build of
// the gallery page alone, to a folder the daemon doesn't serve, previewed on loopback.

import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, it } from "vitest";
import { galleryConfig } from "../apps/web/src/dev/gallery.ts";

type Vite = typeof import("../apps/web/node_modules/vite/dist/node/index.js");

const web = fileURLToPath(new URL("../apps/web/", import.meta.url));
const vite = new URL("../apps/web/node_modules/vite/dist/node/index.js", import.meta.url).href;
const scratch = mkdtempSync(join(tmpdir(), "bz-gallery-"));

afterAll(() => rmSync(scratch, { recursive: true, force: true }));

const isVite = (module: unknown): module is Vite =>
  typeof module === "object" && module !== null && "build" in module && "resolveConfig" in module;

async function load(): Promise<Vite> {
  const loaded: unknown = await import(vite);
  if (!isVite(loaded)) throw new Error(`${vite} isn't Vite's Node API`);
  return loaded;
}

/** The config `vite <command> --mode <mode>` runs with, in the web app's folder. */
async function resolved(command: "build" | "serve", mode: string) {
  const { resolveConfig } = await load();
  delete process.env["BAZHEN_GALLERY_PORT"];
  return resolveConfig({ root: web, configFile: join(web, "vite.config.ts") }, command, mode);
}

describe("the web config in gallery mode", () => {
  it("previews on loopback, on 7902 and not the dev server's port", async () => {
    const { preview, server } = await resolved("serve", "gallery");
    expect(preview.host).toBe("127.0.0.1");
    expect(preview.port).toBe(7902);
    expect(preview.port).not.toBe(server.port);
  });

  it("builds gallery.html alone, and the app's build holds no gallery", async () => {
    const { build } = await load();
    const only = async (mode: string, outDir: string) => {
      await build({
        root: web,
        configFile: join(web, "vite.config.ts"),
        mode,
        logLevel: "silent",
        build: { outDir, emptyOutDir: true },
      });
      return [existsSync(join(outDir, "gallery.html")), existsSync(join(outDir, "index.html"))];
    };
    const { build: gallery } = await resolved("build", "gallery");
    expect(basename(gallery.outDir)).toBe(galleryConfig(0).build.outDir);
    expect(await only("gallery", join(scratch, "gallery"))).toEqual([true, false]);
    expect(await only("production", join(scratch, "app"))).toEqual([false, true]);
  }, 30_000);
});
