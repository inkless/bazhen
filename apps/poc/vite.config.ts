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
import { galleryConfig, galleryPort, sendHome } from "./src/dev/gallery.ts";

const port = Number(process.env.BAZHEN_WEB_PORT ?? 7901);

/** In `--mode gallery`, `/` has no page, and is the URL vite prints. */
const galleryHome = (): Plugin => ({
  name: "bazhen:gallery-home",
  configurePreviewServer(server) {
    server.middlewares.use((req, res, next) => sendHome(req.url, res, next));
  },
});

export default defineConfig(({ mode }) => ({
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
  server: {
    host: "127.0.0.1",
    port,
    strictPort: true,
    proxy: daemonProxy(process.env.BAZHEN_PORT),
  },
  ...(mode === "gallery" ? galleryConfig(galleryPort(process.env.BAZHEN_GALLERY_PORT)) : {}),
}));
