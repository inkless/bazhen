export const DEFAULT_GALLERY_PORT = 7902;

/** The port `make gallery-preview` serves on: `BAZHEN_GALLERY_PORT`, where it is set and not empty. */
export function galleryPort(value: string | undefined): number {
  if (value === undefined || value === "") return DEFAULT_GALLERY_PORT;
  const port = Number(value);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error(`BAZHEN_GALLERY_PORT is ${value}, not a port number`);
  }
  return port;
}

/**
 * What `--mode gallery` adds to the web config: a build of the gallery page alone, to a folder of
 * its own because the app's `dist` is for the daemon to serve to other machines and a dev page
 * must not ship in it, and a preview of that folder on a port of its own that proxies nothing,
 * since the gallery calls no daemon. A `development` build, with React's warnings in it, as the
 * gallery's tests make, isn't minified, so a warning names the component it is about.
 */
export function galleryConfig(port: number, development = false) {
  return {
    build: {
      outDir: "dist-gallery",
      minify: !development,
      rolldownOptions: { input: "gallery.html" },
    },
    preview: { port, strictPort: true, proxy: {} },
  };
}

/** The slice of a Node response `sendHome` uses. */
interface Reply {
  statusCode: number;
  setHeader(name: string, value: string): unknown;
  end(): unknown;
}

/** `/` has no page in the gallery's build, and is the URL vite prints: it goes to the gallery. */
export function sendHome(url: string | undefined, res: Reply, next: () => void): void {
  if (url !== "/") return next();
  res.statusCode = 302;
  res.setHeader("location", "/gallery.html");
  res.end();
}
