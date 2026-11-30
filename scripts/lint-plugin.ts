// Oxlint rules no built-in rule covers, loaded through `jsPlugins` (scripts/lint-config.ts).
//
// `signal-guard`: only host-guard's signal.ts sends a signal; elsewhere, host-guard's other
// modules included, any way of reaching `kill` or `abort` on `process` is an error. One wrong pid
// ends someone else's work, so it is checked in one place and banned everywhere else.
// `stdio-guard`: in product source, each async child_process start is wrapped in host-guard's
// `heard()` where it is made. `ws-loads-statically`: where WebSocket servers are banned, ws is
// loaded only by a static import.

import { CHILD_PROCESS_MODULES } from "./child-process.ts";

interface Node {
  readonly type: string;
  readonly [key: string]: unknown;
}
interface Reference {
  readonly identifier: Node;
  isWrite(): boolean;
  isRead(): boolean;
}
interface Variable {
  readonly references: readonly Reference[];
}
interface Context {
  report(problem: { node: Node; message: string }): void;
  readonly filename?: string;
  readonly sourceCode: { getDeclaredVariables(node: Node): readonly Variable[] };
}

const KILL =
  "Send signals only through @bazhen/host-guard (spawnGroup, signalGroup, signalOwnChild, " +
  "isAlive) (docs/standards/code.md).";
const CHILD_PROCESS = new Set<string>(CHILD_PROCESS_MODULES);
/** host-guard by its package, a subpath of it, or a relative path into its sources. */
const isHostGuard = (source: string) =>
  source === "@bazhen/host-guard" ||
  source.startsWith("@bazhen/host-guard/") ||
  (source.startsWith(".") && /(?:^|\/)host-guard\/src(?:\/|$)/.test(source));
const PROCESS = new Set(["process", "node:process"]);
const GLOBALS = new Set(["globalThis", "global", "window", "self"]);
/** What on `process` sends a signal: `kill` and `_kill` to any pid, `abort` SIGABRT to this one. */
const SENDS = new Set(["kill", "_kill", "abort"]);

const isNode = (value: unknown): value is Node =>
  typeof value === "object" && value !== null && typeof Reflect.get(value, "type") === "string";
const nodes = (value: unknown): Node[] => (Array.isArray(value) ? value.filter(isNode) : []);
const nameOf = (node: unknown): string | undefined => {
  if (!isNode(node)) return undefined;
  if (node.type === "Identifier") return String(node["name"]);
  if (node.type === "Literal" && typeof node["value"] === "string") return node["value"];
  return undefined;
};
const parentOf = (node: Node): Node | undefined => {
  const parent = node["parent"];
  return isNode(parent) ? parent : undefined;
};
/** A member's name: its property's, or a computed key's that is a string literal. */
const memberName = (member: Node): string | undefined => {
  const property = member["property"];
  if (member["computed"] !== true) return nameOf(property);
  return isNode(property) && property.type === "Literal" ? nameOf(property) : undefined;
};
/** A callee's name: a function's, or a method's. */
const calleeName = (callee: unknown): string | undefined =>
  isNode(callee) && callee.type === "MemberExpression" ? memberName(callee) : nameOf(callee);
const isPromisify = (callee: unknown) => calleeName(callee) === "promisify";
const isCreateRequire = (init: Node) =>
  init.type === "CallExpression" && calleeName(init["callee"]) === "createRequire";
/**
 * Whether `id` is read for its type alone: a `typeof`, or a type named through it, as in
 * `cp.SpawnOptions`. `import ef = cp.execFile` is qualified too, but binds the start.
 */
const isTypeOf = (id: Node): boolean => {
  let parent = parentOf(id);
  if (parent?.type === "UnaryExpression" && parent["operator"] === "typeof") return true;
  while (parent?.type === "TSQualifiedName") parent = parentOf(parent);
  return parent?.type === "TSTypeQuery" || parent?.type === "TSTypeReference";
};

/** The `const x = <id>` or `const x = promisify(<id>)` binding `x` to what `id` starts, if any. */
const aliasing = (id: Node): Node | undefined => {
  const parent = parentOf(id);
  const init = parent?.type === "CallExpression" && isPromisify(parent["callee"]) ? parent : id;
  const declarator = parentOf(init);
  return declarator?.type === "VariableDeclarator" &&
    declarator["init"] === init &&
    isNode(declarator["id"]) &&
    declarator["id"].type === "Identifier"
    ? declarator
    : undefined;
};
const isExported = (declarator: Node) => {
  const declaration = parentOf(declarator);
  return declaration !== undefined && parentOf(declaration)?.type === "ExportNamedDeclaration";
};

/** `signal-guard`: any way of reaching `kill` or `abort` on `process`, outside signal.ts. */
const signalGuard = {
  create(context: Context) {
    const processes = new Set(["process"]);
    /** What this file exports, each with the value it exports, read once every alias is known. */
    const exports: { node: Node; value: unknown }[] = [];
    const report = (node: Node) => context.report({ node, message: KILL });

    const isProcess = (node: unknown): boolean =>
      isNode(node) &&
      ((node.type === "Identifier" && processes.has(String(node["name"]))) ||
        (node.type === "MemberExpression" &&
          GLOBALS.has(nameOf(node["object"]) ?? "") &&
          nameOf(node["property"]) === "process"));

    return {
      ImportDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        if (!PROCESS.has(source)) return;
        for (const spec of nodes(node["specifiers"])) {
          const imported = nameOf(spec["imported"]);
          const named = spec.type === "ImportSpecifier" && imported !== "default";
          if (spec.type === "ImportSpecifier" && SENDS.has(imported ?? "")) report(spec);
          else if (!named) processes.add(nameOf(spec["local"]) ?? "");
        }
      },
      ExportAllDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        if (node["exportKind"] !== "type" && PROCESS.has(source)) report(node);
      },
      ExportDefaultDeclaration(node: Node) {
        exports.push({ node, value: node["declaration"] });
      },
      TSExportAssignment(node: Node) {
        exports.push({ node, value: node["expression"] });
      },
      ExportNamedDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        for (const spec of nodes(node["specifiers"])) {
          const local = nameOf(spec["local"]) ?? "";
          if (PROCESS.has(source) && (SENDS.has(local) || local === "default")) report(spec);
          if (!isNode(node["source"]) && node["exportKind"] !== "type")
            exports.push({ node: spec, value: spec["local"] });
        }
      },
      VariableDeclarator(node: Node) {
        const id = node["id"];
        const init = node["init"];
        if (!isNode(id) || !isNode(init)) return;
        if (id.type === "Identifier") {
          if (isProcess(init)) processes.add(String(id["name"]));
          if (isExported(node)) exports.push({ node, value: init });
        }
        if (id.type === "ObjectPattern" && isProcess(init)) {
          const keys = nodes(id["properties"]).map((p) => nameOf(p["key"]));
          if (keys.some((k) => SENDS.has(k ?? ""))) report(node);
        }
      },
      MemberExpression(node: Node) {
        if (isProcess(node["object"]) && SENDS.has(nameOf(node["property"]) ?? "")) report(node);
      },
      "Program:exit"() {
        // Exported, process is reached in files that don't bind it, where no kill on it is read.
        for (const { node, value } of exports) if (isProcess(value)) report(node);
      },
    };
  },
};

const UNHEARD =
  "Wrap a child_process start in heard() from @bazhen/host-guard where it is made, so a stdio " +
  "stream that breaks can't end this process (docs/standards/code.md).";
/** The starts that return a child with streams: the sync ones return when the child has gone. */
const ASYNC_STARTS = new Set(["spawn", "exec", "execFile", "fork"]);

/**
 * Whether an argument or source names one of `modules`, as a string or a template with no
 * substitutions: `require`, `import()` and the like. A name made at run time can't be read.
 */
const loadsOneOf = (modules: ReadonlySet<string>) => (arg: unknown) => {
  const quasis = isNode(arg) && arg.type === "TemplateLiteral" ? nodes(arg["quasis"]) : [];
  const template =
    quasis.length === 1 ? String(Reflect.get(Object(quasis[0]?.["value"]), "cooked")) : undefined;
  return modules.has(template ?? nameOf(arg) ?? "");
};
const loadsChildProcess = loadsOneOf(CHILD_PROCESS);
/** A module named by a string or a template: a variable that happens to be called `ws` isn't one. */
const loadsWs = (arg: unknown) =>
  isNode(arg) && arg.type !== "Identifier" && loadsOneOf(new Set(["ws"]))(arg);

const WS_LOADED =
  "Import ws only statically, which the import matrix reads: a WebSocket server is made only " +
  "through heardWebSockets, which hears each socket (docs/standards/code.md).";

/**
 * `ws-loads-statically`: the import matrix keeps `WebSocketServer` to the module that hears each
 * socket, and it reads static imports only, so ws loaded any other way (`import()`, `require`,
 * `import = require`) is an error where the matrix bans the server.
 */
const wsLoadsStatically = {
  create(context: Context) {
    const report = (node: Node) => context.report({ node, message: WS_LOADED });
    /** The names a `createRequire(…)` is bound to here, and the calls given "ws" to judge. */
    const requires = new Set(["require"]);
    const calls: Node[] = [];
    /**
     * Whether a callee loads a module: `require` or a name bound to `createRequire(…)`,
     * `require.resolve` or `module.require`, or a call's result, as `createRequire(…)("ws")`. A
     * method merely given "ws", as `url.replace("ws", "http")`, loads nothing.
     */
    const loads = (callee: unknown) =>
      isNode(callee) &&
      (callee.type === "CallExpression" ||
        (callee.type === "Identifier" && requires.has(String(callee["name"]))) ||
        (callee.type === "MemberExpression" &&
          (requires.has(nameOf(callee["object"]) ?? "") || memberName(callee) === "require")));
    return {
      ImportExpression(node: Node) {
        if (loadsWs(node["source"])) report(node);
      },
      VariableDeclarator(node: Node) {
        const init = node["init"];
        if (isNode(init) && isCreateRequire(init)) requires.add(nameOf(node["id"]) ?? "");
      },
      CallExpression(node: Node) {
        if (nodes(node["arguments"]).some(loadsWs)) calls.push(node);
      },
      "Program:exit"() {
        for (const call of calls) if (loads(call["callee"])) report(call);
      },
      TSImportEqualsDeclaration(node: Node) {
        const reference = node["moduleReference"];
        if (isNode(reference) && loadsWs(reference["expression"])) report(node);
      },
    };
  },
};

/**
 * `stdio-guard`: a child's stdio streams are sockets this process holds, and one that fails with
 * no listener throws out of the event loop, so each async child_process start is called as the
 * one argument of host-guard's `heard(`. The rule follows every reference to a start: by its
 * import, a member of child_process imported whole, or a `const` aliasing or promisifying it,
 * which is followed in turn. Any other use is an error, since what it reaches can't be read:
 * `.call`, `.apply`, `(0, spawn)`, an object, a conditional, an argument, an export, a promisify
 * called on the spot, a `ChildProcess` made by hand. So is child_process loaded other than by a
 * static import, and a `heard` that isn't host-guard's own binding, though named like it.
 */
const stdioGuard = {
  create(context: Context) {
    /** Variables bound to host-guard's `heard`, and to host-guard whole. */
    const heards: Variable[] = [];
    const hostGuards: Variable[] = [];
    /** Variables bound to a start, to child_process whole, and to its `ChildProcess`. */
    const starts: Variable[] = [];
    const modules: Variable[] = [];
    const classes: Variable[] = [];
    /** Each identifier that reads one of `variables`: a name shadowing it reads its own. */
    const readers = (variables: Variable[]) =>
      new Set(variables.flatMap((v) => v.references.map((r) => r.identifier)));
    let heardReads = new Set<Node>();
    let hostGuardReads = new Set<Node>();
    const seen = new Set<Variable>();
    const bind = (node: Node, into: Variable[]) => {
      for (const variable of context.sourceCode.getDeclaredVariables(node))
        if (!seen.has(variable) && seen.add(variable)) into.push(variable);
    };
    const report = (node: Node) => context.report({ node, message: UNHEARD });
    /** host-guard by its package, or, inside host-guard, the module `heard` lives in. */
    const offersHeard = (source: string) =>
      isHostGuard(source) ||
      (source === "./child.ts" && /packages\/host-guard\/src\/[^/]+$/.test(context.filename ?? ""));
    /** Whether a callee is host-guard's `heard` itself, by its binding, not its name. */
    const isHeardCallee = (callee: unknown) =>
      isNode(callee) &&
      ((callee.type === "Identifier" && heardReads.has(callee)) ||
        (callee.type === "MemberExpression" &&
          isNode(callee["object"]) &&
          hostGuardReads.has(callee["object"]) &&
          memberName(callee) === "heard"));
    /** Judges one place a start is reached, `node` being the name or member that reaches it. */
    const judge = (node: Node) => {
      const parent = parentOf(node);
      if (parent?.type === "CallExpression" && parent["callee"] === node) {
        const outer = parentOf(parent);
        const args = nodes(outer?.["arguments"]);
        const heard =
          outer?.type === "CallExpression" &&
          isHeardCallee(outer["callee"]) &&
          args.length === 1 &&
          args[0] === parent;
        if (!heard) report(parent);
        return;
      }
      const declarator = aliasing(node);
      if (declarator !== undefined && !isExported(declarator)) bind(declarator, starts);
      else report(node);
    };
    return {
      ImportDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        if (node["importKind"] === "type") return;
        for (const spec of nodes(node["specifiers"])) {
          if (spec["importKind"] === "type") continue;
          const imported = nameOf(spec["imported"]);
          const named = spec.type === "ImportSpecifier" && imported !== "default";
          if (offersHeard(source)) {
            if (named && imported === "heard") bind(spec, heards);
            else if (!named) bind(spec, hostGuards);
          }
          if (!CHILD_PROCESS.has(source)) continue;
          if (!named) bind(spec, modules);
          else if (ASYNC_STARTS.has(imported ?? "")) bind(spec, starts);
          else if (imported === "ChildProcess") bind(spec, classes);
        }
      },
      ImportExpression(node: Node) {
        if (loadsChildProcess(node["source"])) report(node);
      },
      CallExpression(node: Node) {
        if (nodes(node["arguments"]).some(loadsChildProcess)) report(node);
      },
      TSImportEqualsDeclaration(node: Node) {
        const reference = node["moduleReference"];
        if (isNode(reference) && loadsChildProcess(reference["expression"])) report(node);
      },
      ExportAllDeclaration(node: Node) {
        if (loadsChildProcess(node["source"])) report(node);
      },
      ExportNamedDeclaration(node: Node) {
        if (node["exportKind"] !== "type" && loadsChildProcess(node["source"])) report(node);
      },
      "Program:exit"() {
        heardReads = readers(heards);
        hostGuardReads = readers(hostGuards);
        // A ChildProcess made by hand starts a process by its `spawn`, which can't be followed.
        for (const { identifier: id } of classes.flatMap((v) => v.references))
          if (!isTypeOf(id)) report(id);
        for (const variable of modules) {
          for (const { identifier: id } of variable.references) {
            if (isTypeOf(id)) continue;
            const parent = parentOf(id);
            const member =
              parent?.type === "MemberExpression" && parent["object"] === id ? parent : undefined;
            const name = member === undefined ? undefined : memberName(member);
            const unread = name === undefined || name === "default" || name === "ChildProcess";
            if (member === undefined || unread) report(id);
            else if (ASYNC_STARTS.has(name)) judge(member);
          }
        }
        // Judging a reference may bind an alias, whose own references are judged in turn.
        for (let i = 0; i < starts.length; i++) {
          for (const reference of starts[i]?.references ?? []) {
            if (reference.isWrite() && !reference.isRead()) continue;
            if (!isTypeOf(reference.identifier)) judge(reference.identifier);
          }
        }
      },
    };
  },
};

export default {
  meta: { name: "bazhen" },
  rules: {
    "signal-guard": signalGuard,
    "stdio-guard": stdioGuard,
    "ws-loads-statically": wsLoadsStatically,
  },
};
