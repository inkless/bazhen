import { z } from "zod";
import labels from "../fixtures/views/agent_labels.json" with { type: "json" };
import applied from "../fixtures/views/apply.json" with { type: "json" };
import generated from "../fixtures/views/generated.json" with { type: "json" };
import read from "../fixtures/views/read.json" with { type: "json" };
import { ViewBody, ViewOp } from "./gen/protocol.ts";
import { viewBodyRule } from "./view-rows.ts";

/** The rule a view's changes broke, named as the daemon's applier names it. */
export type ViewApplyRule =
  | "unsetOfUnheld"
  | "listHeld"
  | "listNotHeld"
  | "dropOfUnheld"
  | "putWithoutId"
  | "orderNotHeld";

const APPLY_RULES = [
  "unsetOfUnheld",
  "listHeld",
  "listNotHeld",
  "dropOfUnheld",
  "putWithoutId",
  "orderNotHeld",
] as const satisfies readonly ViewApplyRule[];

/** Changes the body can't take. The body is then no use, and the app opens the view again. */
export class ViewApplyError extends Error {
  readonly rule: ViewApplyRule;

  constructor(rule: ViewApplyRule) {
    super(`a view's changes broke the applier's rule ${rule}`);
    this.rule = rule;
  }
}

/** The rule a view's body broke, named as the daemon's reader names it. */
export type ViewBodyRule = "malformed" | "rowWithoutId" | "duplicateId";

/** A body no app takes: the app opens the view again. */
export class ViewBodyError extends Error {
  readonly rule: ViewBodyRule;

  constructor(rule: ViewBodyRule) {
    super(`a view's body broke the reader's rule ${rule}`);
    this.rule = rule;
  }
}

type Row = ViewBody["lists"][string][number];

const idOf = (row: Row): string | undefined => (typeof row.id === "string" ? row.id : undefined);

/**
 * The body `value` holds, as a `view` frame carries it: each row with a string id, unique in its
 * list, and no field, list or key of a row named `__proto__`, as the daemon's reader holds it.
 * `value` is as `JSON.parse` made it, read for its faults before zod copies it, and refused by
 * the first fault the daemon's reader meets.
 */
export function readViewBody(value: unknown): ViewBody {
  const rule = viewBodyRule(value);
  if (rule !== undefined) throw new ViewBodyError(rule);
  const parsed = ViewBody.safeParse(value);
  if (!parsed.success) throw new ViewBodyError("malformed");
  return parsed.data;
}

/**
 * `body` with `ops` applied in order, as the daemon's applier applies them: a new body, `body`
 * left as it was.
 */
export function applyView(body: ViewBody, ops: readonly ViewOp[]): ViewBody {
  const fields = new Map(Object.entries(body.fields));
  const lists = new Map(Object.entries(body.lists).map(([name, rows]) => [name, [...rows]]));
  const held = (name: string): Row[] => {
    const rows = lists.get(name);
    if (rows === undefined) throw new ViewApplyError("listNotHeld");
    return rows;
  };
  for (const op of ops) {
    switch (op.op) {
      case "set":
        fields.set(op.field, op.value);
        break;
      case "unset":
        if (!fields.delete(op.field)) throw new ViewApplyError("unsetOfUnheld");
        break;
      case "list":
        if (lists.has(op.list)) throw new ViewApplyError("listHeld");
        lists.set(op.list, []);
        break;
      case "unlist":
        if (!lists.delete(op.list)) throw new ViewApplyError("listNotHeld");
        break;
      case "drop": {
        const rows = held(op.list);
        const at = rows.findIndex((row) => idOf(row) === op.id);
        if (at < 0) throw new ViewApplyError("dropOfUnheld");
        rows.splice(at, 1);
        break;
      }
      case "put": {
        const id = idOf(op.row);
        if (id === undefined) throw new ViewApplyError("putWithoutId");
        const rows = held(op.list);
        const at = rows.findIndex((row) => idOf(row) === id);
        if (at < 0) rows.push(op.row);
        else rows[at] = op.row;
        break;
      }
      case "order": {
        const rows = held(op.list);
        const byId = new Map(rows.map((row) => [idOf(row), row]));
        if (op.ids.length !== rows.length) throw new ViewApplyError("orderNotHeld");
        lists.set(
          op.list,
          op.ids.map((id) => {
            const row = byId.get(id);
            if (row === undefined) throw new ViewApplyError("orderNotHeld");
            byId.delete(id);
            return row;
          }),
        );
        break;
      }
    }
  }
  return { fields: Object.fromEntries(fields), lists: Object.fromEntries(lists) };
}

/** An agent as the daemon's labeller was given it, and the label it made. */
export interface AgentLabelCase {
  readonly id: string;
  readonly name: string;
  readonly project: string;
  readonly ended: boolean;
  readonly label: string;
}

/**
 * The agent labels the daemon's view builders and the web's own labeller are held to alike. A
 * function, so a bundle that never calls it leaves the cases out.
 */
export function agentLabelCases(): readonly AgentLabelCase[] {
  const shape = z.object({
    id: z.string(),
    name: z.string(),
    project: z.string(),
    ended: z.boolean(),
    label: z.string(),
  });
  return z.array(shape).parse(labels);
}

/** A body, the ops the daemon's diff made from it, and the body after them or the rule they break. */
export interface ViewApplyCase {
  readonly name: string;
  readonly before: ViewBody;
  readonly ops: readonly ViewOp[];
  readonly after?: ViewBody | undefined;
  readonly error?: ViewApplyRule | undefined;
}

/**
 * The cases the daemon's applier and each app's are held to alike: the named ones, then pairs
 * drawn from a fixed seed. A function, so a bundle that never calls it leaves the cases out.
 */
export function viewApplyCases(): {
  readonly named: readonly ViewApplyCase[];
  readonly drawn: readonly ViewApplyCase[];
} {
  const shape = z.object({
    name: z.string(),
    before: ViewBody,
    ops: z.array(ViewOp),
    after: ViewBody.optional(),
    error: z.enum(APPLY_RULES).optional(),
  });
  return { named: z.array(shape).parse(applied), drawn: z.array(shape).parse(generated) };
}

/** A body or an op as a frame's text, and what the daemon's reader makes of it. */
export interface ViewReadCases {
  /** Each with the rule it breaks; none for one read. */
  readonly bodies: readonly { name: string; text: string; rule: ViewBodyRule | null }[];
  readonly ops: readonly { name: string; text: string; read: boolean }[];
}

/**
 * The bodies and ops the daemon's reader and each app's read or refuse alike. Text, so each is
 * read as a frame is, `JSON.parse` and all. A function, so a bundle that never calls it leaves
 * the cases out.
 */
export function viewReadCases(): ViewReadCases {
  return z
    .object({
      bodies: z.array(
        z.object({
          name: z.string(),
          text: z.string(),
          rule: z.enum(["malformed", "rowWithoutId", "duplicateId"]).nullable(),
        }),
      ),
      ops: z.array(z.object({ name: z.string(), text: z.string(), read: z.boolean() })),
    })
    .parse(read);
}
