import type { UnaskedVerb } from "@bazhen/protocol/web";

/** What the commands of each first word are about. */
const ABOUT: Readonly<Record<string, string>> = {
  agents: "Agents",
  tasks: "Tasks",
  inbox: "Questions to you",
  presets: "Presets",
  terminals: "Terminals",
};

/** The commands whose own word says too little beside what they are about. */
const SAID: Readonly<Record<string, string>> = {
  "inbox escalate": "ask one",
  "inbox withdraw": "take one back",
  "terminals screen": "read a screen",
};

export interface VerbGroup {
  readonly about: string;
  /** Its commands in words, with commas between. */
  readonly verbs: string;
  /** Those left in a mode that only reads, "" for none; undefined where all are. */
  readonly reading: string | undefined;
}

/** `verb` less its first word, or every one of that word's where it is the word alone. */
const said = (verb: string): string =>
  SAID[verb] ?? (verb.includes(" ") ? verb.slice(verb.indexOf(" ") + 1) : "every command");

const words = (verbs: readonly UnaskedVerb[]): string =>
  verbs.map(({ verb }) => said(verb)).join(", ");

/** `verbs` by what they are about, in the order they come. */
export function grouped(verbs: readonly UnaskedVerb[]): readonly VerbGroup[] {
  const groups = new Map<string, UnaskedVerb[]>();
  for (const one of verbs) {
    const [first = one.verb] = one.verb.split(" ", 1);
    groups.set(first, [...(groups.get(first) ?? []), one]);
  }
  return [...groups].map(([first, own]) => {
    const reads = own.filter(({ readOnly }) => readOnly);
    return {
      about: ABOUT[first] ?? first,
      verbs: words(own),
      reading: reads.length === own.length ? undefined : words(reads),
    };
  });
}
