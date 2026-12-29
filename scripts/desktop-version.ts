// The version in the names of the desktop app's files, and in the .deb.

/**
 * The version of the app's files: what the `bazhen` in it `said` to --version. Throws where the app's
 * own, `app`, is another. A build between releases also names its commit, which the app's doesn't.
 */
export function versionOf(said: string, app: string): string {
  const [, version, plain] =
    /^bazhen ((\d+\.\d+\.\d+(?:-[\w.]+)?)(?:\+[\w-]+)?)\n$/.exec(said) ?? [];
  if (version === undefined) throw new Error(`${JSON.stringify(said)} isn't a version`);
  if (plain === app) return version;
  throw new Error(`The app is ${app} in apps/electron/package.json, and Bazhen is ${plain}.`);
}

/** `version` as a .deb has it: a beta comes before what it is a beta of. */
export const debVersion = (version: string): string => version.replaceAll("-", "~");
