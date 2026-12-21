/** A kind of thing the palette can be narrowed to, by its one-character prefix or its word. */
export interface PaletteScope {
  readonly key: string;
  /** Typed first, it narrows to this scope: `@`. */
  readonly char: string;
  /** Typed first with a colon, it narrows too: `agent:`. */
  readonly word: string;
  /** What the chip says: "Agents". */
  readonly name: string;
  /** What it holds, as the `?` list and the placeholder say: "Agents in every project". */
  readonly what: string;
}

/** The palette's own scope, which lists the others. */
export const HELP_SCOPE: PaletteScope = {
  key: "help",
  char: "?",
  word: "help",
  name: "Prefixes",
  what: "This list",
};

/**
 * The scope `text` starts with and what follows it, or `undefined` when it starts with none: its
 * character, or its word or key and a colon, in any case. Spaces after the prefix are dropped.
 */
export function parseScope(
  text: string,
  scopes: readonly PaletteScope[],
): { readonly scope: PaletteScope; readonly query: string } | undefined {
  const lower = text.toLowerCase();
  for (const scope of scopes) {
    const prefix = [scope.char, `${scope.word}:`, `${scope.key}:`].find((p) => lower.startsWith(p));
    if (prefix !== undefined) return { scope, query: text.slice(prefix.length).trimStart() };
  }
  return undefined;
}

/** What the empty field says: how to narrow it, or what the chosen scope searches. */
export function placeholderFor(scopes: readonly PaletteScope[], scope?: PaletteScope): string {
  if (scope !== undefined) return `Search ${scope.what.toLowerCase()}`;
  const chars = scopes.map((s) => s.char).join(" ");
  return `Go to anything, or type ${chars} to narrow, ${HELP_SCOPE.char} for the list`;
}

/** One row of the `?` list: a scope, and how to type it. */
export interface ScopeRow {
  readonly scope: PaletteScope;
  readonly detail: string;
}

/** The `?` list: each scope whose name or word holds `query`, case aside. */
export function scopeRows(scopes: readonly PaletteScope[], query: string): ScopeRow[] {
  const wanted = query.trim().toLowerCase();
  return scopes
    .filter((s) => `${s.name} ${s.word}`.toLowerCase().includes(wanted))
    .map((scope) => ({ scope, detail: `${scope.what} · or type ${scope.word}:` }));
}

/**
 * The footer's hint: how to leave a chosen scope, or, with nothing typed, the prefixes; none
 * while a query is typed.
 */
export function hintFor(
  scopes: readonly PaletteScope[],
  scope: PaletteScope | undefined,
  query: string,
): string {
  if (scope !== undefined) return "Backspace on empty: search everything";
  if (query.trim() !== "") return "";
  const each = scopes.map((s) => `${s.char} ${s.name.toLowerCase()}`);
  return [...each, `${HELP_SCOPE.char} more`].join(" · ");
}
