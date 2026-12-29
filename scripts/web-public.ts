import { fileURLToPath } from "node:url";

/**
 * The folder the web app's build ships as it is, from the repository's root: the app icon, the
 * web manifest and the fonts' licences.
 */
export const WEB_PUBLIC = "apps/web/public";

/** `WEB_PUBLIC` as an absolute path, for a vite config, whose root is its own app's folder. */
export const webPublicDir = fileURLToPath(new URL("../apps/web/public/", import.meta.url));

/** The languages an agent's changes are coloured in, which take the place of Shiki's own list. */
export const changesLanguages = fileURLToPath(
  new URL("../apps/web/src/screens/agent/changes/languages.ts", import.meta.url),
);

/** What takes the place of Shiki's grammar for GLSL. */
export const emptyGlsl = fileURLToPath(
  new URL("../apps/web/src/screens/agent/changes/empty-glsl.ts", import.meta.url),
);
