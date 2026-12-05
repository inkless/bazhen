// The test calls in a TypeScript test file, read from its tokens rather than its lines, so neither
// git's diff alignment nor the formatter's layout changes what is found.
//
// TypeScript 7 ships no parser that runs in JavaScript, only this scanner, under an unstable
// path. `typescript` is pinned exactly in package.json, so an upgrade that moves the path fails
// here at load rather than reading no tests.
//
// Run as `node scripts/test-calls.ts --serve`, it answers the Rust falsify: one JSON request a
// line on stdin, one answer a line on stdout (`answer`).
import { LanguageVariant, SyntaxKind } from "typescript/unstable/ast";
import { createScanner } from "typescript/unstable/ast/scanner";
import { isMain } from "./is-main.ts";

export type TestCall = {
  /** The title, when the call's first argument is a string or a template without `${}`. */
  title: string | undefined;
  /** The first argument's tokens, which identify a test whose title can't be read. */
  titleTokens: string;
  /** The call's tokens from `it`/`test` to its closing `)`, the title's as a placeholder. */
  body: string;
};

type Token = { kind: SyntaxKind; text: string; value: string };

const TEST_NAMES = new Set(["it", "test"]);

// A comma before one of these is the formatter's, added when it wraps a list.
const CLOSES = new Set([")", "]", "}"]);

const OPENS: ReadonlyMap<SyntaxKind, SyntaxKind> = new Map([
  [SyntaxKind.OpenParenToken, SyntaxKind.CloseParenToken],
  [SyntaxKind.OpenBracketToken, SyntaxKind.CloseBracketToken],
  [SyntaxKind.OpenBraceToken, SyntaxKind.CloseBraceToken],
  [SyntaxKind.TemplateHead, SyntaxKind.TemplateTail],
]);

// A `/` after one of these, a contextual keyword (`type`, `number`, `of`: names the scanner
// reads as keywords), or a non-null `!` after one, divides; after anything else it starts a regex.
const ENDS_OPERAND = new Set([
  SyntaxKind.Identifier,
  SyntaxKind.PrivateIdentifier,
  SyntaxKind.NumericLiteral,
  SyntaxKind.BigIntLiteral,
  SyntaxKind.StringLiteral,
  SyntaxKind.RegularExpressionLiteral,
  SyntaxKind.NoSubstitutionTemplateLiteral,
  SyntaxKind.TemplateTail,
  SyntaxKind.CloseParenToken,
  SyntaxKind.CloseBracketToken,
  SyntaxKind.CloseBraceToken,
  SyntaxKind.PlusPlusToken,
  SyntaxKind.MinusMinusToken,
  SyntaxKind.ThisKeyword,
  SyntaxKind.SuperKeyword,
  SyntaxKind.TrueKeyword,
  SyntaxKind.FalseKeyword,
  SyntaxKind.NullKeyword,
]);

// The members of vitest's test function, so `it.each` reaching no call is a test the chain
// couldn't follow, while `test.path` is a property of something else named `test`.
const TEST_MEMBERS = new Set([
  "concurrent",
  "each",
  "extend",
  "fails",
  "for",
  "only",
  "runIf",
  "scoped",
  "sequential",
  "shuffle",
  "skip",
  "skipIf",
  "todo",
]);

/** Whether the `it` or `test` at `at` starts a test call: type arguments, a template, or a member of vitest's. */
function isTestHead(tokens: Token[], at: number): boolean {
  const next = tokens[at + 1];
  return (
    next?.kind === SyntaxKind.LessThanToken ||
    next?.kind === SyntaxKind.NoSubstitutionTemplateLiteral ||
    next?.kind === SyntaxKind.TemplateHead ||
    (next?.kind === SyntaxKind.DotToken && TEST_MEMBERS.has(tokens[at + 2]?.text ?? ""))
  );
}

const isKeyword = (kind: SyntaxKind) =>
  kind >= SyntaxKind.FirstKeyword && kind <= SyntaxKind.LastKeyword;

/** Whether the token at `at` ends an operand, so a `/` after it divides. */
function endsOperand(tokens: Token[], at: number): boolean {
  const kind = tokens[at]?.kind;
  if (kind === undefined) return false;
  const member = tokens[at - 1]?.kind;
  if (member === SyntaxKind.DotToken || member === SyntaxKind.QuestionDotToken) {
    return isName(kind);
  }
  if (kind === SyntaxKind.ExclamationToken) return endsOperand(tokens, at - 1);
  return ENDS_OPERAND.has(kind) || (isKeyword(kind) && kind > SyntaxKind.LastReservedWord);
}

const isName = (kind: SyntaxKind | undefined) =>
  kind !== undefined && (kind === SyntaxKind.Identifier || isKeyword(kind));

function tokenize(source: string): Token[] | string {
  const scanner = createScanner(true, LanguageVariant.Standard, source);
  const tokens: Token[] = [];
  const templates: boolean[] = [];
  for (;;) {
    let kind = scanner.scan();
    if (kind === SyntaxKind.EndOfFile) return tokens;
    if (kind === SyntaxKind.OpenBraceToken) templates.push(false);
    else if (kind === SyntaxKind.TemplateHead) templates.push(true);
    else if (kind === SyntaxKind.CloseBraceToken && templates.pop() === true) {
      kind = scanner.reScanTemplateToken(false);
      if (kind === SyntaxKind.TemplateMiddle) templates.push(true);
    } else if (
      (kind === SyntaxKind.SlashToken || kind === SyntaxKind.SlashEqualsToken) &&
      !endsOperand(tokens, tokens.length - 1)
    ) {
      kind = scanner.reScanSlashToken();
    }
    if (scanner.isUnterminated()) {
      return `an unterminated literal at offset ${scanner.getTokenStart()}`;
    }
    // A `#` that starts no private name scans as an empty one, and the scanner stays on it.
    if (kind === SyntaxKind.Unknown || scanner.getTokenEnd() === scanner.getTokenStart()) {
      return `an unreadable character at offset ${scanner.getTokenStart()}`;
    }
    tokens.push({ kind, text: scanner.getTokenText(), value: scanner.getTokenValue() });
  }
}

/** A source's tokens as written, comments and layout aside; or why it can't be read. */
export function codeTokens(source: string): string[] | string {
  const tokens = tokenize(source);
  return typeof tokens === "string" ? tokens : tokens.map(({ text }) => text);
}

/** For each opening token's index, its closing token's; or why the brackets don't balance. */
function closers(tokens: Token[]): Map<number, number> | string {
  const closing = new Map<number, number>();
  const open: number[] = [];
  for (const [i, { kind }] of tokens.entries()) {
    if (OPENS.has(kind)) {
      open.push(i);
      continue;
    }
    if (kind !== SyntaxKind.TemplateMiddle && ![...OPENS.values()].includes(kind)) continue;
    const at = open.at(-1);
    const opener = at === undefined ? undefined : tokens[at]?.kind;
    const expected = opener === undefined ? undefined : OPENS.get(opener);
    const matches =
      kind === SyntaxKind.TemplateMiddle ? opener === SyntaxKind.TemplateHead : expected === kind;
    if (at === undefined || !matches)
      return `brackets that don't balance (a stray "${tokens[i]?.text}")`;
    if (kind === SyntaxKind.TemplateMiddle) continue;
    open.pop();
    closing.set(at, i);
  }
  return open.length === 0 ? closing : "brackets left open at its end";
}

/**
 * The index of the `>` closing the type arguments that open at `at`, when a call or a tagged
 * template follows them, as in `it.each<[number, string]>(rows)`; else undefined.
 */
function endOfTypeArguments(
  tokens: Token[],
  closing: Map<number, number>,
  at: number,
): number | undefined {
  let depth = 0;
  for (let next = at; next < tokens.length; next++) {
    const kind = tokens[next]?.kind;
    if (kind === SyntaxKind.LessThanToken) depth++;
    else if (kind === SyntaxKind.GreaterThanToken && --depth === 0) {
      const after = tokens[next + 1]?.kind;
      const called =
        after === SyntaxKind.OpenParenToken ||
        after === SyntaxKind.NoSubstitutionTemplateLiteral ||
        after === SyntaxKind.TemplateHead;
      return called ? next : undefined;
    } else if (closing.has(next)) next = closing.get(next) ?? next;
    else if (kind === SyntaxKind.SemicolonToken || kind === SyntaxKind.CloseParenToken)
      return undefined;
  }
  return undefined;
}

/** A test call's tokens: from `it`/`test` at `start` to `close`, its title's at `titleAt`. */
type CallSpan = {
  start: number;
  close: number;
  /** The title's token, when the call's first argument is one string literal. */
  titleAt: number | undefined;
  title: string | undefined;
  titleTokens: string;
  /** The span holds only a chain that reached no call, so it has no body to read. */
  chainOnly: boolean;
};

/** The test calls of `tokens`, as `testCalls` describes them. */
function callSpans(tokens: Token[], closing: Map<number, number>): CallSpan[] {
  const spans: CallSpan[] = [];
  for (const [i, token] of tokens.entries()) {
    const before = tokens[i - 1]?.kind;
    if (
      token.kind !== SyntaxKind.Identifier ||
      !TEST_NAMES.has(token.text) ||
      before === SyntaxKind.DotToken ||
      before === SyntaxKind.QuestionDotToken ||
      before === SyntaxKind.FunctionKeyword
    ) {
      continue;
    }
    let last: { open: number; close: number } | undefined;
    let next = i + 1;
    for (;;) {
      const kind = tokens[next]?.kind;
      const typeArguments =
        kind === SyntaxKind.LessThanToken ? endOfTypeArguments(tokens, closing, next) : undefined;
      if (typeArguments !== undefined) next = typeArguments + 1;
      else if (kind === SyntaxKind.DotToken && isName(tokens[next + 1]?.kind)) next += 2;
      else if (kind === SyntaxKind.NoSubstitutionTemplateLiteral) next += 1;
      else if (kind === SyntaxKind.TemplateHead) next = (closing.get(next) ?? next) + 1;
      else if (kind === SyntaxKind.OpenParenToken) {
        const close = closing.get(next) ?? next;
        last = { open: next, close };
        next = close + 1;
      } else break;
    }
    if (last === undefined && isTestHead(tokens, i)) {
      const chain = JSON.stringify(tokens.slice(i, next).map((t) => t.text));
      spans.push({
        start: i,
        close: next - 1,
        titleAt: undefined,
        title: undefined,
        titleTokens: chain,
        chainOnly: true,
      });
      continue;
    }
    const after = tokens[next]?.kind;
    if (
      last === undefined ||
      last.close === last.open + 1 ||
      after === SyntaxKind.OpenBraceToken ||
      after === SyntaxKind.ColonToken
    ) {
      continue;
    }
    let end = last.open + 1;
    while (end < last.close && tokens[end]?.kind !== SyntaxKind.CommaToken) {
      end = (closing.get(end) ?? end) + 1;
    }
    const first = tokens.slice(last.open + 1, end);
    const [only] = first;
    const literal =
      first.length === 1 &&
      only !== undefined &&
      (only.kind === SyntaxKind.StringLiteral ||
        only.kind === SyntaxKind.NoSubstitutionTemplateLiteral);
    spans.push({
      start: i,
      close: last.close,
      titleAt: literal ? last.open + 1 : undefined,
      title: literal ? only.value : undefined,
      titleTokens: JSON.stringify(first.map((t) => t.text)),
      chainOnly: false,
    });
  }
  return spans;
}

/**
 * Each test call in `source`: an `it` or `test` that isn't a property or a declaration, then any
 * chain of `.name`, `(...)` and tagged templates, whose last `(...)` takes the title first. So
 * `it.runIf(c)("t", f)`, `it.each(rows)("t %s", f)` and ``it.each`…`("t", f)`` are read in any
 * layout, with type arguments or not. A last call with no arguments, or followed by `{` or `:` (a
 * method named `test`), is no test. A chain that starts as a test's does (`isTestHead`) but reaches
 * no call is a test whose title can't be read, so it is never left out unseen. A string that reads
 * like a test call is a string. Returns why instead when the source can't be read: a literal left
 * open, or brackets that don't balance.
 */
export function testCalls(source: string): TestCall[] | string {
  const tokens = tokenize(source);
  if (typeof tokens === "string") return tokens;
  const closing = closers(tokens);
  if (typeof closing === "string") return closing;
  return callSpans(tokens, closing).map((span) => {
    if (span.chainOnly) {
      return { title: undefined, titleTokens: span.titleTokens, body: span.titleTokens };
    }
    const texts = tokens
      .slice(span.start, span.close + 1)
      .map((t, at) => (at === (span.titleAt ?? -1) - span.start ? "\0" : t.text))
      .filter((text, at, all) => text !== "," || !CLOSES.has(all[at + 1] ?? ""));
    return { title: span.title, titleTokens: span.titleTokens, body: JSON.stringify(texts) };
  });
}

/**
 * A string written in code: a literal's text as one part, or a template's text between its
 * `${…}`, in order, so `` `a/${n}.rs` `` is `["a/", ".rs"]`.
 */
export type Literal = readonly string[];

/** The string literals of a test file, by where they sit for the tests titled `title`. */
export type TestLiterals = {
  /** In those tests' own calls, past their titles. */
  own: Literal[];
  /** In the helpers those calls reach that not every test of the file reaches (`testLiterals`). */
  reached: Literal[];
  /** In every other test call, past its title. */
  others: Literal[];
  /** Everywhere in the file. */
  all: Literal[];
};

/** For each token, the index of the innermost bracket open around it, or -1 when none is. */
function openers(tokens: Token[], closing: Map<number, number>): Int32Array {
  const inside = new Int32Array(tokens.length).fill(-1);
  const open: number[] = [];
  for (let at = 0; at < tokens.length; at++) {
    for (
      let top = open.at(-1);
      top !== undefined && (closing.get(top) ?? -1) < at;
      top = open.at(-1)
    ) {
      open.pop();
    }
    inside[at] = open.at(-1) ?? -1;
    if (closing.has(at)) open.push(at);
  }
  return inside;
}

/** The literal starting at token `at`, or undefined when none does. */
function literalAt(tokens: Token[], closing: Map<number, number>, at: number): Literal | undefined {
  const token = tokens[at];
  if (
    token?.kind === SyntaxKind.StringLiteral ||
    token?.kind === SyntaxKind.NoSubstitutionTemplateLiteral
  ) {
    return [token.value];
  }
  if (token?.kind !== SyntaxKind.TemplateHead) return undefined;
  const parts = [token.value];
  const tail = closing.get(at) ?? at;
  for (let next = at + 1; next <= tail; next++) {
    const kind = tokens[next]?.kind;
    if (kind === SyntaxKind.TemplateMiddle || next === tail) parts.push(tokens[next]?.value ?? "");
    else if (closing.has(next)) next = closing.get(next) ?? next;
  }
  return parts;
}

const DECLARES = new Set([
  SyntaxKind.ConstKeyword,
  SyntaxKind.LetKeyword,
  SyntaxKind.VarKeyword,
  SyntaxKind.FunctionKeyword,
]);

/** A name declared by `const`, `let`, `var` or `function`, the tokens of its declaration, and the `{…}` it is declared in. */
type Declaration = { name: string; start: number; end: number; scope: [number, number] };

/**
 * The declarations of `tokens`. A `function`'s runs to the `}` closing its body; a variable's to
 * the `;` ending it, or the bracket closing what it is declared in.
 */
function declarations(tokens: Token[], closing: Map<number, number>): Declaration[] {
  const found: Declaration[] = [];
  const blocks: number[] = [];
  for (const [i, token] of tokens.entries()) {
    if (token.kind === SyntaxKind.OpenBraceToken) blocks.push(i);
    else if (token.kind === SyntaxKind.CloseBraceToken) blocks.pop();
    const named = tokens[i + 1];
    if (!DECLARES.has(token.kind) || named?.kind !== SyntaxKind.Identifier) continue;
    const open = blocks.at(-1);
    const scope: [number, number] =
      open === undefined ? [-1, tokens.length] : [open, closing.get(open) ?? tokens.length];
    let end = i + 2;
    for (; end < tokens.length; end++) {
      const kind = tokens[end]?.kind;
      if (token.kind === SyntaxKind.FunctionKeyword && kind === SyntaxKind.OpenBraceToken) {
        end = closing.get(end) ?? end;
        break;
      }
      if (token.kind !== SyntaxKind.FunctionKeyword && kind === SyntaxKind.SemicolonToken) break;
      if (closing.has(end)) end = closing.get(end) ?? end;
      else if (
        kind === SyntaxKind.CloseBraceToken ||
        kind === SyntaxKind.CloseParenToken ||
        kind === SyntaxKind.CloseBracketToken
      ) {
        end -= 1;
        break;
      }
    }
    found.push({ name: named.text, start: i, end: Math.min(end, tokens.length - 1), scope });
  }
  return found;
}

/**
 * The string literals of `source` by where they sit for the tests titled `title`, or why the
 * source can't be read. A test reaches a helper (a `const`, `let`, `var` or `function` declared
 * outside every test call) when its call names it, or a helper it reaches does; a test call inside
 * a helper is that test's, and neither reaches through it nor counts as the helper's. A name is
 * looked up by its text, not its binding: the declaration of that text in the innermost `{…}`
 * holding the use, the file's when none does, so a parameter or a local of the same name that
 * shadows it isn't seen, though an object's key or an annotated parameter isn't a use. A name
 * declared twice there, or declared inside a test call, reaches no helper. A helper every test
 * that reaches any reaches, when two or more do, is setup in all but name, so it isn't counted as
 * reached. A declaration ends at its `;`, which the formatter always writes. An object's key
 * written without quotes is a literal of its text, as `{ "Makefile": … }` is once formatted.
 */
export function testLiterals(source: string, title: string): TestLiterals | string {
  const tokens = tokenize(source);
  if (typeof tokens === "string") return tokens;
  const closing = closers(tokens);
  if (typeof closing === "string") return closing;
  const spans = callSpans(tokens, closing);
  const called = new Uint8Array(tokens.length);
  for (const span of spans) called.fill(1, span.start, span.close + 1);
  const inCalls = new Set<number>();
  for (const span of spans) for (let at = span.start; at <= span.close; at++) inCalls.add(at);
  const declared = declarations(tokens, closing);
  const byName = new Map<string, Declaration[]>();
  for (const d of declared) byName.set(d.name, [...(byName.get(d.name) ?? []), d]);

  /** The helper the name at `at` is, if it is one. */
  const helperAt = (at: number): Declaration | undefined => {
    const token = tokens[at];
    const before = tokens[at - 1]?.kind;
    if (
      token?.kind !== SyntaxKind.Identifier ||
      before === SyntaxKind.DotToken ||
      before === SyntaxKind.QuestionDotToken ||
      DECLARES.has(before ?? SyntaxKind.Unknown) ||
      // An object's key, or a parameter's name before its type: `{ name: …}`, `(name: T)`.
      ((before === SyntaxKind.OpenBraceToken ||
        before === SyntaxKind.CommaToken ||
        before === SyntaxKind.OpenParenToken) &&
        tokens[at + 1]?.kind === SyntaxKind.ColonToken)
    ) {
      return undefined;
    }
    const seen = (byName.get(token.text) ?? []).filter((d) => d.scope[0] < at && at < d.scope[1]);
    const inner = Math.max(...seen.map((d) => d.scope[0]));
    const nearest = seen.filter((d) => d.scope[0] === inner);
    const [only] = nearest;
    return nearest.length === 1 && only !== undefined && called[only.start] === 0
      ? only
      : undefined;
  };

  /**
   * The helpers the tokens from `start` to `end` reach, transitively. A test call inside a
   * helper's tokens is that test's, so a helper reaches nothing through it.
   */
  const reach = (start: number, end: number): Set<Declaration> => {
    const found = new Set<Declaration>();
    const ranges: [number, number][] = [[start, end]];
    for (let range = ranges.pop(); range !== undefined; range = ranges.pop()) {
      const own = range[0] === start;
      for (let at = range[0]; at <= range[1]; at++) {
        if (!own && called[at] === 1) continue;
        const helper = helperAt(at);
        if (helper === undefined || found.has(helper)) continue;
        found.add(helper);
        ranges.push([helper.start, helper.end]);
      }
    }
    return found;
  };

  const reaches = spans.map((span) =>
    span.chainOnly ? new Set<Declaration>() : reach(span.start, span.close),
  );
  // A test that reaches no helper (an empty one, an it.todo, a chain read no further) says
  // nothing of which helpers are shared, and one test alone shares nothing.
  const reaching = reaches.filter((set) => set.size > 0);
  const everyone = declared.filter(
    (d) => reaching.length > 1 && reaching.every((set) => set.has(d)),
  );
  const inside = openers(tokens, closing);
  /**
   * An object's key written without quotes (`{ Makefile: … }`) as the string it stands for: the
   * formatter drops the quotes a key doesn't need, so it is the literal the source held. A
   * parameter's name before its type (`(name: T)`) isn't one, nor is a key's value.
   */
  const keyAt = (at: number): Literal | undefined => {
    const token = tokens[at];
    const before = tokens[at - 1]?.kind;
    return token?.kind === SyntaxKind.Identifier &&
      tokens[at + 1]?.kind === SyntaxKind.ColonToken &&
      (before === SyntaxKind.OpenBraceToken || before === SyntaxKind.CommaToken) &&
      tokens[inside[at] ?? -1]?.kind === SyntaxKind.OpenBraceToken
      ? [token.text]
      : undefined;
  };
  const literalsIn = (ranges: [number, number][], skip: ReadonlySet<number>): Literal[] => {
    const starts = new Set<number>();
    for (const [from, to] of ranges) {
      for (let at = from; at <= to; at++) if (!skip.has(at)) starts.add(at);
    }
    return [...starts]
      .toSorted((a, b) => a - b)
      .map((at) => literalAt(tokens, closing, at) ?? keyAt(at))
      .filter((literal) => literal !== undefined);
  };
  const titles = new Set(
    spans.flatMap((span) => (span.titleAt === undefined ? [] : [span.titleAt])),
  );
  const own = spans.filter((span) => span.title === title);
  const ownReach = new Set(own.flatMap((span) => [...(reaches[spans.indexOf(span)] ?? [])]));
  for (const helper of everyone) ownReach.delete(helper);
  return {
    own: literalsIn(
      own.map((span) => [span.start, span.close]),
      titles,
    ),
    reached: literalsIn(
      [...ownReach].map((d) => [d.start, d.end]),
      inCalls,
    ),
    others: literalsIn(
      spans.filter((span) => span.title !== title).map((span) => [span.start, span.close]),
      titles,
    ),
    all: literalsIn([[0, tokens.length - 1]], new Set()),
  };
}

/** What `answer` reads a request with. */
export const READERS = { testCalls, codeTokens, testLiterals };

/**
 * The answer to one request of `--serve`: `{"calls": source}`, `{"tokens": source}` or
 * `{"literals": source, "title": title}`, answered `{"ok": …}` with what `testCalls`, `codeTokens`
 * or `testLiterals` read, or `{"unreadable": why}`. A request of no such shape, or one whose reader
 * throws, is answered `{"refused": why}`, so the caller fails rather than reading it as a file with
 * no tests, and the server goes on to the next request.
 */
export function answer(line: string, read: typeof READERS = READERS): string {
  let request: unknown;
  try {
    request = JSON.parse(line);
  } catch {
    return JSON.stringify({ refused: "the request isn't JSON" });
  }
  const field = (key: string): unknown =>
    typeof request === "object" && request !== null ? Reflect.get(request, key) : undefined;
  const [calls, tokens, literals, title] = ["calls", "tokens", "literals", "title"].map(field);
  let found: unknown;
  try {
    if (typeof calls === "string") found = read.testCalls(calls);
    else if (typeof tokens === "string") found = read.codeTokens(tokens);
    else if (typeof literals === "string" && typeof title === "string") {
      found = read.testLiterals(literals, title);
    } else {
      return JSON.stringify({ refused: "the request is none of calls, tokens or literals" });
    }
  } catch (error) {
    return JSON.stringify({ refused: `reading it threw: ${String(error)}` });
  }
  return JSON.stringify(typeof found === "string" ? { unreadable: found } : { ok: found });
}

/**
 * Answers each request line of `input` through `write`, a line each. A line ends only at `\n`:
 * JSON may hold U+2028 and U+2029 unescaped, which readline would take for line ends.
 */
export async function serve(
  input: AsyncIterable<string>,
  write: (line: string) => void,
): Promise<void> {
  let pending = "";
  for await (const chunk of input) {
    pending += chunk;
    let end = pending.indexOf("\n");
    while (end !== -1) {
      write(`${answer(pending.slice(0, end))}\n`);
      pending = pending.slice(end + 1);
      end = pending.indexOf("\n");
    }
  }
  if (pending !== "") write(`${answer(pending)}\n`);
}

if (isMain(import.meta) && process.argv.slice(2).join(" ") === "--serve") {
  process.stdin.setEncoding("utf8");
  await serve(process.stdin, (line) => process.stdout.write(line));
}
