/** The name no field, list or key of a row may have, since an object literal takes it as its prototype. */
const RESERVED = "__proto__";

/** `a` before `b` by code point, as the daemon orders a body's lists: by UTF-8 bytes, not UTF-16 units. */
function byCodePoint(a: string, b: string): number {
  const left = Array.from(a, (c) => c.codePointAt(0) ?? 0);
  const right = Array.from(b, (c) => c.codePointAt(0) ?? 0);
  for (const [at, point] of left.entries()) {
    const other = right[at];
    if (other === undefined) return 1;
    if (point !== other) return point - other;
  }
  return left.length - right.length;
}

/**
 * The rule a view body's rows break, as the daemon's reader names it, in the order it reads them:
 * list by list in code point order, row by row, a row with a key `__proto__`, then one with no
 * string id, then two rows of one list with one id. None for rows it takes.
 */
export function viewRowsRule(
  lists: Readonly<Record<string, readonly Readonly<Record<string, unknown>>[]>>,
) {
  for (const name of Object.keys(lists).toSorted(byCodePoint)) {
    const ids = new Set<string>();
    for (const row of lists[name] ?? []) {
      if (Object.hasOwn(row, RESERVED)) return "malformed";
      if (typeof row.id !== "string") return "rowWithoutId";
      if (ids.has(row.id)) return "duplicateId";
      ids.add(row.id);
    }
  }
  return undefined;
}

const isObject = (value: unknown): value is Readonly<Record<string, unknown>> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/**
 * The rule the body `value`, as `JSON.parse` made it, breaks, as the daemon's reader names it: one
 * whose fields aren't an object, or whose lists aren't arrays of objects, or a field or a list
 * named `__proto__`, is malformed before any row is read. None for a body it takes.
 */
export function viewBodyRule(value: unknown) {
  if (!isObject(value) || !isObject(value.fields) || !isObject(value.lists)) return "malformed";
  const lists: Record<string, Readonly<Record<string, unknown>>[]> = {};
  for (const [name, rows] of Object.entries(value.lists)) {
    if (!Array.isArray(rows) || !rows.every(isObject)) return "malformed";
    Object.defineProperty(lists, name, { value: rows, enumerable: true });
  }
  if (Object.hasOwn(value.fields, RESERVED) || Object.hasOwn(lists, RESERVED)) return "malformed";
  return viewRowsRule(lists);
}
