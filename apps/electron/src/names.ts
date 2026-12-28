/** Letters of other scripts, small, that are drawn as a Latin one, and the Latin one of each. */
const DRAWN_AS: ReadonlyMap<string, string> = new Map(
  Object.entries({
    // Cyrillic
    а: "a",
    в: "b",
    е: "e",
    к: "k",
    м: "m",
    н: "h",
    о: "o",
    р: "p",
    с: "c",
    т: "t",
    у: "y",
    х: "x",
    і: "i",
    ј: "j",
    ѕ: "s",
    ԁ: "d",
    һ: "h",
    ԛ: "q",
    ԝ: "w",
    ɡ: "g",
    // Greek
    α: "a",
    β: "b",
    ε: "e",
    ζ: "z",
    η: "h",
    ι: "i",
    κ: "k",
    μ: "m",
    ν: "n",
    ο: "o",
    ρ: "p",
    τ: "t",
    υ: "y",
    χ: "x",
    // And within Latin
    l: "i",
    ı: "i",
    "1": "i",
    "|": "i",
    "0": "o",
  }),
);

/** How `name` looks: two that a person could take for each other look the same. */
export function looksOf(name: string): string {
  const plain = name
    .normalize("NFKD")
    // Marks on a letter, what draws as nothing, and spaces.
    .replaceAll(/[\p{M}\p{Cc}\p{Default_Ignorable_Code_Point}\u2800\s]/gu, "")
    .toLowerCase();
  return Array.from(plain, (letter) => DRAWN_AS.get(letter) ?? letter).join("");
}
