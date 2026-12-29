import optimizeLocales from "@react-aria/optimize-locales-plugin";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";
import {
  buildIdentity,
  closeOnSigint,
  daemonProxy,
  leaveOut,
  loopbackOnly,
  packBuild,
  protocolIdentity,
  quietClosedSockets,
  shipLicences,
} from "../../scripts/vite-plugins.ts";
import { chartDrawer } from "../../scripts/chart-drawer.ts";
import { stampBuild } from "../../scripts/gallery-build.ts";
import { changesLanguages, emptyGlsl, webPublicDir } from "../../scripts/web-public.ts";
import { galleryConfig, galleryPort, sendHome } from "./src/dev/gallery.ts";

// A second dev server of this app, as the browser suite runs beside a daemon it restarts, needs a
// cache of its own: vite refuses to start one that would share another's.
const cacheDir = process.env.BAZHEN_APP_CACHE_DIR || undefined;

// Beside the gallery's, on 7902.
const port = Number(process.env.BAZHEN_WEB_PORT ?? 7901);

/** In `--mode gallery`, `/` has no page, and is the URL vite prints. */
const galleryHome = (): Plugin => ({
  name: "bazhen:gallery-home",
  configurePreviewServer(server) {
    server.middlewares.use((req, res, next) => sendHome(req.url, res, next));
  },
});

/**
 * What `@pierre/diffs` loads only for a theme of its own or another way to tell code's words apart:
 * the app has its own theme, and keeps to Shiki.
 */
const UNUSED = new Set([
  "@pierre/theming/themes",
  "@pierre/highlights/themes/loader",
  "./backends/highlights.js",
  "shiki/engine/oniguruma",
  "shiki/wasm",
]);

const charts = chartDrawer();

export default defineConfig(({ mode }) => ({
  publicDir: webPublicDir,
  ...(cacheDir === undefined ? {} : { cacheDir }),
  // The UI is written in English, so React Aria's strings for its other locales (the dialog's
  // hidden dismiss button, among others) would only add weight.
  plugins: [
    react(),
    optimizeLocales.vite({ locales: ["en-US"] }),
    closeOnSigint("bazhen web dev server"),
    loopbackOnly(port),
    quietClosedSockets(),
    protocolIdentity(),
    leaveOut(UNUSED),
    charts,
    shipLicences(charts.modules),
    ...(mode === "gallery" ? [] : [buildIdentity(), packBuild()]),
    ...(mode === "gallery" ? [galleryHome(), stampBuild()] : []),
  ],
  // The dev server lowers styles as the build does. Left to the browser, a colour with a value per
  // theme takes the theme where it is used, not where it is declared, so tests would see colours the
  // app never shows.
  css: { transformer: "lightningcss" },
  resolve: {
    alias: [
      // Shiki's list of every language gives way to the app's own, shorter one.
      { find: /^shiki\/langs$/, replacement: changesLanguages },
      { find: /^\.\/glsl\.mjs$/, replacement: emptyGlsl },
    ],
  },
  server: {
    host: "127.0.0.1",
    port,
    strictPort: true,
    proxy: daemonProxy(process.env),
  },
  ...(mode === "gallery"
    ? galleryConfig(
        galleryPort(process.env.BAZHEN_GALLERY_PORT),
        process.env.NODE_ENV === "development",
      )
    : {}),
}));
