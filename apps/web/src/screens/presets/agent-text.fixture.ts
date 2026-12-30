import type { AgentToldResponse, ToldPart } from "@bazhen/protocol/web";

const SHARED: ToldPart = {
  of: "shared",
  text: "Your project's folder is\n/home/ada/notes/projects/lark.\n\nOther agents work beside you.\n",
};
const OWN: ToldPart = {
  of: "preset",
  text: "\nYou write the release notes.\n\n- Read what was merged since the last release.\n- Say what changed for the people who use it.\n",
};
const FOLDER: ToldPart = {
  of: "folder",
  text: "\nYour own folder is /home/ada/notes/writers/ada.\n",
};
const FOR_PLAIN: ToldPart = {
  of: "plain",
  text: "You run in Bazhen, beside other agents. `bazhen --help` says how to reach them.",
};
const FOR_ALL: ToldPart = { of: "own", text: "\n\nNever push to a main branch." };
const WORKTREE: ToldPart = {
  of: "worktree",
  text: "\n\nYou work in /home/ada/src/lark-2, on the branch lark-214.",
};

/** What an agent of each kind was told. */
export const TOLD = {
  same: { kind: "told", parts: [SHARED, OWN], today: "same", plain: false },
  changed: {
    kind: "told",
    parts: [SHARED, OWN, FOLDER, FOR_ALL, WORKTREE],
    today: "different",
    plain: false,
  },
  gone: { kind: "told", parts: [SHARED, OWN], today: "gone", plain: false },
  noFolder: { kind: "told", parts: [SHARED, OWN, FOLDER], today: "noFolder", plain: false },
  whole: {
    kind: "told",
    parts: [{ of: "whole", text: SHARED.text + OWN.text + WORKTREE.text }],
    today: "unknown",
    plain: false,
  },
  noPreset: { kind: "told", parts: [SHARED], today: "same", plain: false },
  plain: { kind: "told", parts: [FOR_PLAIN, FOR_ALL], today: "same", plain: true },
  worktreeOnly: { kind: "nothing", worktree: "You work in /home/ada/src/lark-2." },
  nothing: { kind: "nothing" },
  unkept: { kind: "unkept" },
} as const satisfies Record<string, AgentToldResponse>;
