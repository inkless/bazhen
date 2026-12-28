import { EVERY } from "../../shell/project.tsx";

/** Whose files are shown: every one's, those of the project of that name, or those in none. */
export type Picked = "all" | "none" | { readonly project: string };

/**
 * What may be picked: the projects `known`, null for no project, in their order, then by name those
 * others that something `seen` is in or that is `picked`, and at the end no project.
 */
export function projectsOf(
  known: readonly (string | null)[],
  seen: readonly (string | null)[],
  picked: Picked,
): readonly Exclude<Picked, "all">[] {
  const some = typeof picked === "object" ? [...seen, picked.project] : seen;
  const others = [...new Set(some)].filter((name) => name !== null && !known.includes(name));
  const last = known.includes(null) ? [] : [null];
  return [...known, ...others.toSorted((a, b) => (a ?? "").localeCompare(b ?? "")), ...last].map(
    (project) => (project === null ? "none" : { project }),
  );
}

const PROJECT = "project:";

/** What the switch of projects calls what is `picked`. */
export const idOf = (picked: Picked) =>
  typeof picked === "object" ? `${PROJECT}${picked.project}` : picked === "all" ? EVERY.id : picked;

/** What the switch's `id` picks. */
export const pickedBy = (id: string): Picked =>
  id === EVERY.id ? "all" : id === "none" ? "none" : { project: id.slice(PROJECT.length) };
