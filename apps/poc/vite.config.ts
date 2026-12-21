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

const port = Number(process.env.BAZHEN_WEB_PORT ?? 7901);

export default defineConfig({
  // The new app's public folder, so both apps ship one copy of the icon, the manifest and the
  // fonts' licences.
  publicDir: "../web/public",
  // The UI is written in English, so React Aria's strings for its other locales (the dialog's
  // hidden dismiss button, among others) would only add weight.
  plugins: [
    react(),
    optimizeLocales.vite({ locales: ["en-US"] }),
    closeOnSigint("bazhen web dev server"),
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
