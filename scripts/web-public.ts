import { fileURLToPath } from "node:url";

/**
 * The folder each web app's build ships as it is, from the repository's root: the app icon, the
 * web manifest and the fonts' licences. The new app owns it, and the proof of concept serves it
 * too.
 */
export const WEB_PUBLIC = "apps/web/public";

/** `WEB_PUBLIC` as an absolute path, for a vite config, whose root is its own app's folder. */
export const webPublicDir = fileURLToPath(new URL("../apps/web/public/", import.meta.url));
