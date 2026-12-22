import optimizeLocales from "@react-aria/optimize-locales-plugin";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import {
  closeOnSigint,
  daemonProxy,
  loopbackOnly,
  protocolIdentity,
  quietClosedSockets,
} from "../../scripts/vite-plugins.ts";
import { webPublicDir } from "../../scripts/web-public.ts";

// Beside the web app's dev server, on 7901, and the gallery's, on 7902.
const port = Number(process.env.BAZHEN_POC_PORT ?? 7903);

export default defineConfig({
  publicDir: webPublicDir,
  // The UI is written in English, so React Aria's strings for its other locales (the dialog's
  // hidden dismiss button, among others) would only add weight.
  plugins: [
    react(),
    optimizeLocales.vite({ locales: ["en-US"] }),
    closeOnSigint("bazhen proof-of-concept dev server"),
    loopbackOnly(port),
    quietClosedSockets(),
    protocolIdentity(),
  ],
  server: {
    host: "127.0.0.1",
    port,
    strictPort: true,
    proxy: daemonProxy(process.env.BAZHEN_PORT),
  },
});
