import { parseJson } from "@bazhen/protocol/web";

const STRING = /"(?:[^"\\\n]|\\.)*"/y;
const VALUE = /"(?:[^"\\\n]|\\.)*"|[\w.+-]+/y;

/**
 * What is wrong with `text` as a JSON object of chords to text, by its line, or null if it is one.
 * Browsers word a JSON error each in their own way, and Safari gives no place. It never repeats the
 * text, as what a key sends may be a secret.
 */
export function misplaced(text: string): string | null {
  const end = text.trimEnd().length;
  let at = 0;
  const skip = () => {
    while (" \t\r\n".includes(text[at] ?? "-")) at += 1;
  };
  const takes = (mark: string): boolean => {
    skip();
    if (text[at] !== mark) return false;
    at += 1;
    return true;
  };
  const takesJson = (token: RegExp): boolean => {
    skip();
    token.lastIndex = at;
    const found = token.exec(text)?.[0];
    if (found === undefined || parseJson(found) === undefined) return false;
    at += found.length;
    return true;
  };
  const line = () => `line ${text.slice(0, Math.min(at, end)).split("\n").length}`;
  const needs = (what: string) => `${line()} needs ${what}`;
  const needsText = (what: string) => {
    if (text[at] !== '"') return needs(what);
    STRING.lastIndex = at;
    const quoted = STRING.exec(text)?.[0];
    if (quoted === undefined) return `${line()} has a quote that isn't closed`;
    return /\p{Cc}/u.test(quoted)
      ? String.raw`${line()} has a tab or a control character in quotes, where JSON wants \t or \u001b`
      : String.raw`${line()} has a \ that JSON doesn't know (Esc is \u001b)`;
  };

  if (!takes("{")) return needs("a { to start with");
  if (!takes("}")) {
    do {
      if (!takesJson(STRING)) return needsText("a key in double quotes");
      if (!takes(":")) return needs("a colon after its key");
      if (!takesJson(VALUE)) return needsText("text in double quotes, or null, after its colon");
    } while (takes(","));
    if (!takes("}")) return needs("a comma or a } before what comes next");
  }
  skip();
  return at === text.length ? null : `${line()} has more after the last }`;
}
