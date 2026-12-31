/** `name` with each character that isn't drawn, or turns the text around it, spelled out. */
export function spelled(name: string): string {
  return name.replace(
    /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu,
    (char) => `\\u{${(char.codePointAt(0) ?? 0).toString(16)}}`,
  );
}

/** `text` as `spelled` has it, but in its lines and with its tabs. */
export const spelledLines = (text: string) =>
  text
    .split("\n")
    .map((line) => line.split("\t").map(spelled).join("\t"))
    .join("\n");
