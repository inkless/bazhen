// Oxlint rules no built-in rule covers, loaded through `jsPlugins` (scripts/lint-config.ts).
//
// `signal-guard`: TypeScript sends no signal: any way of reaching `kill` or `abort` on `process`
// is an error. One wrong pid ends someone else's work, so signals are Rust's, checked in the
// chokepoints standards/signals.toml lists.
// `start-guard`: a start from child_process is called where it is named, and child_process is
// loaded only by a static import, so the import matrix and the signal scan read each start.
// `stdio-guard`: product source starts no async child process.
// `static-import`: the modules it is given load only by a static import, so the import matrix
// reads each one.
// `icon-only`: the web draws an `svg` in one place, `Icon`, which draws Lucide's icons from
// design/icons/; a screen with an `svg` of its own would be an icon outside the set. It refuses an
// svg element made by JSX or `createElement`, and any raw HTML.
// `size-query`: a `matchMedia` that may ask the window's size. Where it is on, only the shell
// decides what shows at which size, so a screen fits the space it is given.

import { CHILD_PROCESS_MODULES, CHILD_PROCESS_STARTS } from "./child-process.ts";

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
  readonly options?: readonly unknown[];
  readonly sourceCode: { getDeclaredVariables(node: Node): readonly Variable[] };
}

const KILL =
  "TypeScript sends no signal: Rust does, through bazhen_host_guard, which checks its target " +
  "(docs/standards/code.md).";
const CHILD_PROCESS = new Set<string>(CHILD_PROCESS_MODULES);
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

/** `signal-guard`: any way of reaching `kill` or `abort` on `process`. */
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

const UNFOLLOWED =
  "Call a process start by its name, or as a member of its module imported statically, and load " +
  "child_process only by a static import: the import matrix and the " +
  "signal scan read starts no other way (docs/standards/code.md).";

const CHILD_PROCESS_STARTERS = new Set<string>(CHILD_PROCESS_STARTS);
/** The starts a module exports, if it is child_process. */
const startsOf = (source: string): ReadonlySet<string> | undefined =>
  CHILD_PROCESS.has(source) ? CHILD_PROCESS_STARTERS : undefined;
/** Whether `node` is the callee of a call, or the object of a `.call` or `.apply` that is called. */
const isCalled = (node: Node): boolean => {
  const parent = parentOf(node);
  if (parent?.type === "CallExpression") return parent["callee"] === node;
  if (parent?.type !== "MemberExpression" || parent["object"] !== node) return false;
  const name = memberName(parent);
  return (
    (name === "call" || name === "apply") &&
    parentOf(parent)?.type === "CallExpression" &&
    parentOf(parent)?.["callee"] === parent
  );
};

/**
 * `start-guard`: the import matrix keeps child_process out of the places that may not start
 * processes, and it reads static imports only; the signal scan finds a start's options where the
 * start is called by name. So a start from child_process is called by its name, an alias or
 * `promisify` of it followed in turn, or as a member of the module imported whole. Used other than
 * as a call (`Reflect.apply`, a seam object, an export), or the module loaded other than by a
 * static import (`require`, `import()`, a re-export), it is an error.
 */
const startGuard = {
  create(context: Context) {
    const constants = new Map<string, Node>();
    /** Names a call of which loads the module its first argument names. */
    const loaders = new Set(["require"]);
    const declarators: { name: string; init: Node }[] = [];
    const calls: Node[] = [];
    /** The variables a start or a module whole is bound to, with the starts that module has. */
    const bound: { variable: Variable; starters?: ReadonlySet<string> }[] = [];
    const seen = new Set<Variable>();
    const bind = (node: Node, starters?: ReadonlySet<string>) => {
      for (const variable of context.sourceCode.getDeclaredVariables(node)) {
        if (!seen.has(variable)) {
          seen.add(variable);
          bound.push(starters === undefined ? { variable } : { variable, starters });
        }
      }
    };
    const report = (node: Node) => context.report({ node, message: UNFOLLOWED });

    /** The strings an argument holds: itself, a constant's value, or an array's elements. */
    const strings = (node: unknown, depth = 0): string[] => {
      if (!isNode(node) || depth > 3) return [];
      if (node.type === "Literal" && typeof node["value"] === "string") return [node["value"]];
      if (node.type === "TemplateLiteral") {
        return [
          nodes(node["quasis"])
            .map((q) => String(Reflect.get(Object(q["value"]), "raw")))
            .join(" "),
        ];
      }
      if (node.type === "ArrayExpression")
        return nodes(node["elements"]).flatMap((e) => strings(e, depth + 1));
      if (node.type === "Identifier")
        return strings(constants.get(String(node["name"])), depth + 1);
      return [];
    };
    const namesModule = (node: unknown) => strings(node).some((s) => startsOf(s) !== undefined);

    /** Whether a call loads a module: by `require`, a loader's name or result, or a member. */
    const loads = (callee: unknown) =>
      isNode(callee) &&
      ((callee.type === "Identifier" && loaders.has(String(callee["name"]))) ||
        callee.type === "CallExpression" ||
        (callee.type === "MemberExpression" &&
          ["require", "getBuiltinModule"].includes(calleeName(callee) ?? "")));

    /** Each loader a declarator binds, to a fixpoint: order doesn't matter. */
    function resolveLoaders() {
      for (let grew = true; grew;) {
        grew = false;
        for (const { name, init } of declarators) {
          const loader =
            (init.type === "Identifier" && loaders.has(String(init["name"]))) ||
            isCreateRequire(init);
          if (loader && !loaders.has(name)) grew = Boolean(loaders.add(name));
        }
      }
    }

    /**
     * Each reference to a bound start that isn't a call, a `typeof`, or the alias or `promisify`
     * binding it, whose own references are then followed; each to a bound module but as a member,
     * a start or `default` of which must be called.
     */
    function followReferences() {
      for (const { variable, starters } of bound) {
        for (const reference of variable.references) {
          const id = reference.identifier;
          const parent = parentOf(id);
          if ((reference.isWrite() && !reference.isRead()) || parent === undefined) continue;
          if (isTypeOf(id)) continue;
          if (starters !== undefined) {
            const name =
              parent.type === "MemberExpression" && parent["object"] === id
                ? memberName(parent)
                : undefined;
            const start = name !== undefined && (starters.has(name) || name === "default");
            if (name === undefined || (start && !isCalled(parent))) report(id);
            continue;
          }
          if (isCalled(id)) continue;
          const declarator = aliasing(id);
          // Exported, it is called in files that don't bind it, where no call of it is read.
          if (declarator === undefined || isExported(declarator)) report(declarator ?? id);
          else bind(declarator);
        }
      }
    }

    return {
      ImportDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        const starters = startsOf(source);
        if (starters === undefined || node["importKind"] === "type") return;
        for (const spec of nodes(node["specifiers"])) {
          if (spec["importKind"] === "type") continue;
          const imported = nameOf(spec["imported"]);
          const named = spec.type === "ImportSpecifier" && imported !== "default";
          if (!named) bind(spec, starters);
          else if (starters.has(imported ?? "")) bind(spec);
        }
      },
      ImportExpression(node: Node) {
        if (namesModule(node["source"])) report(node);
      },
      TSImportEqualsDeclaration(node: Node) {
        const reference = node["moduleReference"];
        if (
          node["importKind"] !== "type" &&
          isNode(reference) &&
          reference.type === "TSExternalModuleReference" &&
          namesModule(reference["expression"])
        ) {
          report(node);
        }
      },
      ExportAllDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        if (node["exportKind"] !== "type" && startsOf(source) !== undefined) report(node);
      },
      ExportNamedDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        const starters = startsOf(source);
        if (starters === undefined || node["exportKind"] === "type") return;
        for (const spec of nodes(node["specifiers"])) {
          const local = nameOf(spec["local"]) ?? "";
          if (spec["exportKind"] !== "type" && (starters.has(local) || local === "default"))
            report(spec);
        }
      },
      VariableDeclarator(node: Node) {
        const id = node["id"];
        const init = node["init"];
        if (!isNode(id) || id.type !== "Identifier" || !isNode(init)) return;
        const name = String(id["name"]);
        if (["Literal", "TemplateLiteral", "ArrayExpression"].includes(init.type))
          constants.set(name, init);
        declarators.push({ name, init });
      },
      CallExpression(node: Node) {
        calls.push(node);
      },
      "Program:exit"() {
        resolveLoaders();
        for (const node of calls) {
          if (loads(node["callee"]) && namesModule(nodes(node["arguments"])[0])) report(node);
        }
        followReferences();
      },
    };
  },
};

const ASYNC_START =
  "Product source starts no async child process: a stdio stream of one that breaks with no " +
  "listener ends this process, and processes are Rust's to start (docs/standards/code.md).";
/** The starts that return a child with streams: the sync ones return when the child has gone. */
const ASYNC_STARTS = new Set(["spawn", "exec", "execFile", "fork"]);

/**
 * The module an argument or source names, as a string or a template with no substitutions:
 * `require`, `import()` and the like. A name made at run time can't be read.
 */
const moduleName = (arg: unknown): string | undefined => {
  const quasis = isNode(arg) && arg.type === "TemplateLiteral" ? nodes(arg["quasis"]) : [];
  if (quasis.length === 1) return String(Reflect.get(Object(quasis[0]?.["value"]), "cooked"));
  return isNode(arg) && arg.type === "Literal" ? nameOf(arg) : undefined;
};
const loadsOneOf = (modules: ReadonlySet<string>) => (arg: unknown) =>
  modules.has(moduleName(arg) ?? nameOf(arg) ?? "");
const loadsChildProcess = loadsOneOf(CHILD_PROCESS);

/**
 * `stdio-guard`: a child's stdio streams are sockets this process holds, and one that fails with
 * no listener throws out of the event loop, so product source starts no async child_process start.
 * Every reference to one is an error, its type aside: by its import, or as a member of
 * child_process imported whole. So is a `ChildProcess` made by hand, and child_process loaded other
 * than by a static import, whose starts can't be read.
 */
const stdioGuard = {
  create(context: Context) {
    /** Variables bound to a start, to child_process whole, and to its `ChildProcess`. */
    const starts: Variable[] = [];
    const modules: Variable[] = [];
    const classes: Variable[] = [];
    const bind = (node: Node, into: Variable[]) => {
      into.push(...context.sourceCode.getDeclaredVariables(node));
    };
    const report = (node: Node) => context.report({ node, message: ASYNC_START });
    return {
      ImportDeclaration(node: Node) {
        const source = isNode(node["source"]) ? String(node["source"]["value"]) : "";
        if (node["importKind"] === "type" || !CHILD_PROCESS.has(source)) return;
        for (const spec of nodes(node["specifiers"])) {
          if (spec["importKind"] === "type") continue;
          const imported = nameOf(spec["imported"]);
          const named = spec.type === "ImportSpecifier" && imported !== "default";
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
        // A ChildProcess made by hand starts a process by its `spawn`, which can't be followed.
        for (const { identifier: id } of [...starts, ...classes].flatMap((v) => v.references))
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
            else if (ASYNC_STARTS.has(name)) report(member);
          }
        }
      },
    };
  },
};

const staticOnly = (name: string) =>
  `${name} loads here only by a static import, the one form the import matrix reads, so it ` +
  "sees every name taken (docs/standards/ui.md).";

/**
 * `static-import`: the modules its `modules` option lists, each a name or `name/*` for its
 * subpaths, load only by a static import or re-export, so `no-restricted-imports` reads each one.
 * An `import()` or a type's `import("…")` is an error when it names one by a string or a template
 * with no substitutions. A name made at run time, a variable's included, is for review; the
 * `require` family is refused by typecheck where the rule is on, as the web app has no Node types.
 */
const staticImport = {
  meta: {
    schema: [
      {
        type: "object",
        properties: { modules: { type: "array", items: { type: "string" } } },
        required: ["modules"],
        additionalProperties: false,
      },
    ],
  },
  create(context: Context) {
    const listed: unknown = Reflect.get(Object(context.options?.[0]), "modules");
    const modules = Array.isArray(listed) ? listed.map(String) : [];
    const isListed = (name: string) =>
      modules.some((m) => (m.endsWith("/*") ? name.startsWith(m.slice(0, -1)) : name === m));
    const check = (node: Node) => {
      const name = moduleName(node["source"]);
      if (name !== undefined && isListed(name)) context.report({ node, message: staticOnly(name) });
    };
    return { ImportExpression: check, TSImportType: check };
  },
};

const DRAW_ICON =
  "Draw an icon with <Icon name=... /> from packages/web-ui/src/Icon.tsx; add the icon to design/icons/ (make icons) if the set lacks it.";
const NO_HTML =
  "The web app sets no HTML (dangerouslySetInnerHTML, innerHTML, outerHTML, insertAdjacentHTML): it is how an svg of its own would get in. Draw an icon with <Icon /> (packages/web-ui/src/Icon.tsx).";
const SETS_HTML = new Set(["innerHTML", "outerHTML"]);

const isHtmlKey = (key: unknown) => nameOf(key) === "dangerouslySetInnerHTML";

/**
 * `icon-only`: the web draws an `svg` in one place, `Icon`. A JSX `svg`, a `createElement` of the
 * string "svg" (by `createElement` or any `x.createElement`), a `createElementNS` whose second
 * argument is "svg", any `dangerouslySetInnerHTML` (a JSX attribute or an object key), an
 * assignment to `innerHTML` or `outerHTML` and any `insertAdjacentHTML` are errors; the one file
 * that draws icons has the rule off.
 * An svg named through a variable, or loaded as an image, is for review.
 */
const iconOnly = {
  create(context: Context) {
    return {
      JSXOpeningElement(node: Node) {
        const name = node["name"];
        if (isNode(name) && name.type === "JSXIdentifier" && name["name"] === "svg") {
          context.report({ node, message: DRAW_ICON });
        }
      },
      JSXAttribute(node: Node) {
        const name = node["name"];
        if (
          isNode(name) &&
          name.type === "JSXIdentifier" &&
          name["name"] === "dangerouslySetInnerHTML"
        ) {
          context.report({ node, message: NO_HTML });
        }
      },
      Property(node: Node) {
        if (isHtmlKey(node["key"])) context.report({ node, message: NO_HTML });
      },
      CallExpression(node: Node) {
        const [first, second] = nodes(node["arguments"]);
        const callee = calleeName(node["callee"]);
        if (
          (callee === "createElement" && nameOf(first) === "svg") ||
          (callee === "createElementNS" && nameOf(second) === "svg")
        ) {
          context.report({ node, message: DRAW_ICON });
        } else if (callee === "insertAdjacentHTML") {
          context.report({ node, message: NO_HTML });
        }
      },
      AssignmentExpression(node: Node) {
        const target = node["left"];
        if (isNode(target) && target.type === "MemberExpression") {
          const name = memberName(target);
          if (name !== undefined && SETS_HTML.has(name)) {
            context.report({ node, message: NO_HTML });
          }
        }
      },
    };
  },
};

/** A media feature of the viewport's size or shape. */
const SIZE_FEATURE =
  /(?:^|[^\w-])(?:(?:min|max)-)?(?:device-)?(?:width|height|aspect-ratio|orientation)\b/i;
const SIZE_QUERY =
  "Only the shell and the host read the window's size: the shell picks what shows at each size, " +
  "through packages/web-ui's viewport.ts, and gives each screen its space (docs/app-architecture.md §7, §9). A query of another " +
  "feature, such as reduced motion, is written as a literal here, so this rule can read it.";

/**
 * `size-query`: a `matchMedia` call, bare or as a method, whose query asks the viewport's width,
 * height, aspect ratio or orientation, or can't be read: one held in a variable or a template with
 * a substitution. `matchMedia` handed on as a value is for review.
 */
const sizeQuery = {
  create(context: Context) {
    return {
      CallExpression(node: Node) {
        if (calleeName(node["callee"]) !== "matchMedia") return;
        const query = moduleName(nodes(node["arguments"])[0]);
        if (query === undefined || SIZE_FEATURE.test(query)) {
          context.report({ node, message: SIZE_QUERY });
        }
      },
    };
  },
};

export default {
  meta: { name: "bazhen" },
  rules: {
    "icon-only": iconOnly,
    "signal-guard": signalGuard,
    "size-query": sizeQuery,
    "start-guard": startGuard,
    "static-import": staticImport,
    "stdio-guard": stdioGuard,
  },
};
