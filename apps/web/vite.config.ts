import optimizeLocales from "@react-aria/optimize-locales-plugin";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";
import {
  closeOnSigint,
  daemonProxy,
  loopbackOnly,
  protocolIdentity,
  quietClosedSockets,
} from "../../scripts/vite-plugins.ts";
import { webPublicDir } from "../../scripts/web-public.ts";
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
    ...(mode === "gallery" ? [galleryHome()] : []),
  ],
  // The dev server lowers styles as the build does. Left to the browser, a colour with a value per
  // theme takes the theme where it is used, not where it is declared, so tests would see colours the
  // app never shows.
  css: { transformer: "lightningcss" },
  server: {
    host: "127.0.0.1",
    port,
    strictPort: true,
    proxy: daemonProxy(process.env.BAZHEN_PORT),
  },
  ...(mode === "gallery" ? galleryConfig(galleryPort(process.env.BAZHEN_GALLERY_PORT)) : {}),
}));
