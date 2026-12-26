import type { MenuEntry } from "@bazhen/web-ui/Menu.tsx";
import type { Project } from "../../shell/project.tsx";

/** The most folders used last that the menu lists. */
const MOST_RECENT = 5;

/** What a menu's ids start with, before the folder each opens a shell in. */
const IN = "in:";
export const HOME_ID = "home";
export const OTHER_ID = "other";

/** Where a shell opens: a folder, or home where there is none. */
export type Place = string | undefined;

/** What New shell is called, which says where it opens. */
export const newShellIn = (place: Place) => `New shell in ${place ?? "your home folder"}`;

/** The folder a menu's item opens a shell in, home's being none; null for any other item. */
export function placeOf(id: string): { readonly place: Place } | null {
  if (id === HOME_ID) return { place: undefined };
  return id.startsWith(IN) ? { place: id.slice(IN.length) } : null;
}

const plain = (folder: string) => folder.replace(/(?<=.)\/+$/, "");

/** A person's home by where systems keep them: the web isn't told which folder is home. */
const isHome = (folder: string) => /^(?:\/home\/[^/]+|\/Users\/[^/]+|\/root)$/.test(folder);

/**
 * Where else a shell can open than in `current`, New shell's own: the other projects, the folders
 * of `used` that are none of theirs, home, and one the person types. Each folder is listed once.
 */
export function otherPlaces(
  projects: readonly Pick<Project, "name" | "folder">[],
  current: Place,
  used: readonly string[],
): readonly MenuEntry[] {
  const listed = new Set(current === undefined ? [] : [plain(current)]);
  const isNew = (folder: string) => {
    const one = plain(folder);
    if (one === "" || listed.has(one)) return false;
    listed.add(one);
    return true;
  };
  const made = projects.filter(({ folder }) => isNew(folder));
  const recent = used.filter((folder) => !isHome(plain(folder)) && isNew(folder));
  return [
    ...made.map(({ name, folder }) => ({ id: IN + folder, label: name, description: folder })),
    ...(made.length > 0 ? [{ separator: true as const, id: "after-projects" }] : []),
    ...recent.slice(0, MOST_RECENT).map((folder) => ({ id: IN + folder, label: folder })),
    ...(recent.length > 0 ? [{ separator: true as const, id: "after-recent" }] : []),
    { id: HOME_ID, label: "Home folder" },
    { id: OTHER_ID, label: "Other folder…" },
  ];
}
