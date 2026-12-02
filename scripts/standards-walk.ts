// The walk a family's check function reads standards lists through: the top-level bindings of the
// files the check functions sit in, the names each binding uses, and the modules those files
// import, read as tokens (TypeScript's scanner), so a name in a string or after `.` is no read.

import { STANDARDS_FILES } from "./standards-lists.ts";
import { codeTokens } from "./test-calls.ts";

/** Tokens that may open a top-level statement after `;` or `}`, and the modifiers among them. */
const OPENS_STATEMENT = new Set([
  "function",
  "const",
  "let",
  "var",
  "class",
  "import",
  "export",
  "async",
  "type",
  "interface",
  "enum",
  "declare",
]);
const MODIFIERS = new Set(["export", "async", "default", "declare"]);
const BINDS = new Set(["function", "const", "class"]);
/** Words that go on with the statement before when they follow its `}`. */
const GOES_ON = new Set([
  "from",
  "as",
  "satisfies",
  "extends",
  "else",
  "catch",
  "finally",
  "while",
]);
/** Tokens a `{` opening an object type follows, where a body may come after its `}`. */
const TYPE_LEADS = new Set([":", "|", "&", "<", ",", "=>", "(", "[", "?", "extends"]);
/** A token that can open an expression statement: a name, a literal, or a prefix operator. */
const OPENS_EXPRESSION = /^(?:[\w$"'`({!~@#]|\+\+|--)/u;
const NAME = /^[A-Za-z_$][\w$]*$/u;
const LIST_FILE = new Map<string, string>(
  Object.entries(STANDARDS_FILES).flatMap(([file, names]) =>
    names.map((list) => [list, `standards/${file}:${list}`] as const),
  ),
);
const ROOT = new URL("../", import.meta.url);

/** Source texts by file name; one imports another as `./<name>`. */
export type Sources = Readonly<Record<string, string>>;
/** A top-level binding: the file it is in, and its tokens. */
type Binding = { file: string; tokens: string[] };
/** The bindings of Sources by `<file>#<name>`, and the names each imports, by `<file>#<local>`. */
export type Graph = { bound: Map<string, Binding>; imported: Map<string, string> };

/** `file`'s tokens, each with the bracket depth before it; or throws why they can't be read. */
export function tokensOf(file: string, text: string): { tokens: string[]; depths: number[] } {
  const tokens = codeTokens(text);
  if (typeof tokens === "string") throw new Error(`${file}: ${tokens}`);
  let depth = 0;
  const depths = tokens.map((token) => {
    const before = depth;
    if (token === "(" || token === "[" || token === "{") depth++;
    else if (token === ")" || token === "]" || token === "}") depth--;
    return before;
  });
  return { tokens, depths };
}

/**
 * The graph of `sources`. A statement opens at depth 0 after `;`, or after `}` unless what follows
 * goes on with it (`as const`, `satisfies`, a type's `[]`, a body after an object return type).
 * Throws on what would hide a binding, an import or a read from the walk: a top-level statement that declares nothing, which would
 * fold into the binding before it (`if (isMain(...))` aside, which runs only as a command); a
 * top-level `let` or `var`, which a function the walk doesn't reach could set; a top-level
 * declaration of no single name, or of a second one; an import of another source other than by
 * name, or a dynamic one; a re-export from one; an export under another name.
 */
export function topLevel(sources: Sources): Graph {
  const bound = new Map<string, Binding>();
  const imported = new Map<string, string>();
  for (const [file, text] of Object.entries(sources)) {
    const { tokens, depths } = tokensOf(file, text);
    const starts = tokens.flatMap((token, i) => {
      const after = tokens[i - 1];
      const head = after === undefined || after === ";" || after === "}";
      if (depths[i] !== 0 || !head || token === ";") return [];
      if (OPENS_STATEMENT.has(token)) return [i];
      const opener = tokens.findLastIndex((t, k) => k < i && t === "{" && depths[k] === 0);
      const typeBody = token === "{" && TYPE_LEADS.has(tokens[opener - 1] ?? "");
      const goesOn =
        GOES_ON.has(token) || token === "[" || typeBody || !OPENS_EXPRESSION.test(token);
      if (after === "}" && goesOn) return [];
      if (token === "if" && tokens[i + 2] === "isMain") return [i];
      const shownAt = tokens.slice(i, i + 8).join(" ");
      throw new Error(`${file}: \`${shownAt}\` is a top-level statement that declares nothing`);
    });
    for (const [i, token] of tokens.entries()) {
      const spec = tokens[i + 2]?.slice(1, -1);
      const source = Object.keys(sources).find((s) => spec === `./${s}`);
      if (token === "import" && tokens[i + 1] === "(" && source !== undefined) {
        throw new Error(`${file} imports ${source} dynamically, which the walk doesn't follow`);
      }
    }
    for (const [n, start] of starts.entries()) {
      const statement = tokens.slice(start, starts[n + 1]);
      const where = `${file}: \`${statement.slice(0, 8).join(" ")}\``;
      let at = 0;
      while (MODIFIERS.has(statement[at] ?? "")) at++;
      const keyword = statement[at] ?? "";
      const from = statement[statement.indexOf("from") + 1]?.slice(1, -1);
      const source = Object.keys(sources).find(
        (s) => statement.includes("from") && from === `./${s}`,
      );
      if (source !== undefined && keyword !== "import") {
        throw new Error(`${where} re-exports from ${source}, which the walk doesn't follow`);
      }
      if (keyword === "import") {
        if (source === undefined) continue;
        const open = statement.indexOf("{");
        if (open === -1 || statement.slice(at + 1, open).some((t) => t !== "type")) {
          throw new Error(`${where} imports ${source} other than by name`);
        }
        const listed = statement
          .slice(open + 1, statement.indexOf("}"))
          .filter((t) => t !== "," && t !== "type");
        for (let k = 0; k < listed.length; k++) {
          const local = listed[k + 1] === "as" ? listed[k + 2] : listed[k];
          imported.set(`${file}#${local}`, `${source}#${listed[k]}`);
          if (listed[k + 1] === "as") k += 2;
        }
        continue;
      }
      if (keyword === "{" && statement.includes("as")) {
        throw new Error(`${where} exports a name as another, which the walk doesn't follow`);
      }
      if (keyword === "let" || keyword === "var") {
        throw new Error(`${where} declares state a function the walk doesn't reach could set`);
      }
      if (!BINDS.has(keyword)) continue;
      const name = statement[statement[at + 1] === "*" ? at + 2 : at + 1] ?? "";
      if (!NAME.test(name)) throw new Error(`${where} binds no single name`);
      const second = statement.some((t, k) => {
        const next = statement[k + 2] ?? "";
        const named = NAME.test(statement[k + 1] ?? "") && ["=", ":", ";", ","].includes(next);
        return t === "," && depths[start + k] === 0 && named;
      });
      if (keyword === "const" && second) {
        throw new Error(`${where} declares more than one name`);
      }
      bound.set(`${file}#${name}`, { file, tokens: statement });
    }
  }
  return { bound, imported };
}

/**
 * The lists (`<file>:<NAME>`) function `name` of `graph` reads, for a case that passes no optional
 * argument: each `STANDARDS_LISTS.<NAME>` in it or in the top-level bindings its tokens reach,
 * through the bindings those name in turn, its own parameters' defaults among them. A name after
 * `.` is a property, and one in a string is no token, so neither is a read. A local that shadows
 * a top-level name counts as it: a read too many, never one too few. Throws on a read of
 * STANDARDS_LISTS other than by a list's name. With `of`, the binding is `name` of that file, and
 * reads none when it is no binding of the two files (a name the file passes on from elsewhere).
 */
export function liveLists({ bound, imported }: Graph, name: string, of?: string): string[] {
  const named = of === undefined ? undefined : `${of}#${name}`;
  const start =
    named === undefined
      ? [...bound.keys()].find((key) => key.endsWith(`#${name}`))
      : bound.has(named)
        ? named
        : imported.get(named);
  if (start === undefined && named !== undefined) return [];
  if (start === undefined) throw new Error(`no top-level ${name}`);
  const lists = new Set<string>();
  const seen = new Set([start]);
  const todo = [start];
  for (let key = todo.pop(); key !== undefined; key = todo.pop()) {
    const { file, tokens } = bound.get(key) ?? { file: "", tokens: [] };
    for (const [i, token] of tokens.entries()) {
      if (token === "STANDARDS_LISTS") {
        const list = LIST_FILE.get(tokens[i + 2] ?? "");
        if (tokens[i + 1] !== "." || list === undefined) {
          const read = `STANDARDS_LISTS${tokens[i + 1]}${tokens[i + 2]}`;
          throw new Error(`${file}: ${read} is no read of a list by name`);
        }
        lists.add(list);
        continue;
      }
      if (!NAME.test(token) || tokens[i - 1] === "." || tokens[i - 1] === "?.") continue;
      const to = bound.has(`${file}#${token}`)
        ? `${file}#${token}`
        : imported.get(`${file}#${token}`);
      if (to !== undefined && bound.has(to) && !seen.has(to)) {
        seen.add(to);
        todo.push(to);
      }
    }
  }
  return [...lists].toSorted();
}

/** `url` as a path from the repository's root, or as its whole path when it is outside. */
export const shown = (url: URL) =>
  url.href.startsWith(ROOT.href) ? url.href.slice(ROOT.href.length) : url.pathname;

/**
 * The names (before any `as`) the import or re-export of `tokens` whose specifier is at `at`
 * takes by name; or undefined when it takes the module otherwise: by namespace, by default, or
 * dynamically.
 */
export function namesAt(tokens: readonly string[], at: number): string[] | undefined {
  if (tokens[at - 1] !== "from" || tokens[at - 2] !== "}") return undefined;
  const open = tokens.lastIndexOf("{", at - 2);
  if (!["import", "type", "export"].includes(tokens[open - 1] ?? "")) return undefined;
  const names = tokens.slice(open + 1, at - 2).filter((t) => t !== "," && t !== "type");
  return names.filter((_, k) => names[k - 1] !== "as" && names[k] !== "as");
}

/**
 * Each module `roots` (the graph's files, by name) reach through relative imports, they and
 * standards.ts aside, through which a list could be read where the walk doesn't go: one that
 * names STANDARDS_LISTS or imports standards.ts; one that imports from a root other than by name,
 * or a name of a root that reads a list, unless `passedBack` holds `<module> <name>`; and any
 * module, the roots too, that loads one by `require`. A package import isn't followed: it names
 * a module outside the repository's scripts, and only scripts import standards.ts.
 */
export function unfollowed(
  roots: Readonly<Record<string, URL>>,
  read: (url: URL) => string,
  graph: Graph,
  passedBack: ReadonlySet<string> = new Set(),
): string[] {
  const own = new Map(Object.entries(roots).map(([name, url]) => [url.href, name]));
  const seen = new Set(own.keys());
  const todo = Object.values(roots);
  const odd: string[] = [];
  for (let url = todo.pop(); url !== undefined; url = todo.pop()) {
    const { tokens } = tokensOf(shown(url), read(url));
    const outside = !own.has(url.href);
    if (outside && tokens.includes("STANDARDS_LISTS")) {
      odd.push(`${shown(url)} names STANDARDS_LISTS`);
    }
    for (const [i, token] of tokens.entries()) {
      if ((token === "require" || token === "createRequire") && tokens[i - 1] !== ".") {
        odd.push(`${shown(url)} loads a module by ${token}`);
      }
      const imports =
        tokens[i - 1] === "from" || (tokens[i - 1] === "(" && tokens[i - 2] === "import");
      if (!imports || !/^["']\./u.test(token)) continue;
      const to = new URL(token.slice(1, -1), url);
      const root = own.get(to.href);
      const names = namesAt(tokens, i);
      if (to.pathname.endsWith("/standards.ts")) {
        if (outside) odd.push(`${shown(url)} imports standards.ts`);
      } else if (outside && root !== undefined && names === undefined) {
        odd.push(`${shown(url)} imports ${root} other than by name`);
      } else if (outside && root !== undefined) {
        for (const name of names ?? []) {
          const lists = liveLists(graph, name, root);
          if (lists.length > 0 && !passedBack.has(`${shown(url)} ${name}`))
            odd.push(`${shown(url)} imports ${name}, which reads ${lists.join(", ")}`);
        }
      } else if (!seen.has(to.href)) {
        seen.add(to.href);
        todo.push(to);
      }
    }
  }
  return odd.toSorted();
}
