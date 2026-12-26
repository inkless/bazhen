import { APP_ID } from "../app-id.ts";

/**
 * `path` as a launcher entry's `Exec` takes it: quoted, and then escaped once more as any string of
 * the file is (the Desktop Entry Specification, "The Exec key").
 */
function quoted(path: string): string {
  const argument = path.replaceAll(/["`$\\]/g, String.raw`\$&`).replaceAll("%", "%%");
  return `"${argument.replaceAll("\\", "\\\\")}"`;
}

/** The launcher entry that starts `program`. */
export const launcherEntry = (program: string): string => `[Desktop Entry]
Type=Application
Name=Bazhen
Comment=Your agents and shells, in a window of their own
Exec=${quoted(program)}
Icon=${APP_ID}
Terminal=false
Categories=Development;
StartupWMClass=${APP_ID}
`;
