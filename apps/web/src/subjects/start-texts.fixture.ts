import type { StartTextsResponse, TextPiece } from "@bazhen/protocol/web";

const words = (text: string): TextPiece => ({ kind: "words", text });
const filled = (
  name: "folder" | "name" | "worktree" | "repository" | "branch" | "start",
): TextPiece => ({
  kind: "filled",
  with: name,
});

const SHARED: TextPiece[] = [
  words("Your project's folder is\n"),
  filled("folder"),
  words(
    ".\n\nOther agents work beside you. Ask the one who started you before you widen your task.\n\n## Words to the person\n\n- Say what you found first.\n- Ask one question at a time, with `bazhen inbox escalate`.\n",
  ),
];

/** What agents start with: a built-in preset, and one of the person's own that names a folder. */
export const START_TEXTS: StartTextsResponse = {
  shared: SHARED,
  minimal: "You run in Bazhen, beside other agents. `bazhen --help` says how to reach them.",
  own: "",
  presets: [
    {
      key: "lead",
      parts: [
        { of: "shared", pieces: SHARED },
        {
          of: "preset",
          pieces: [
            words(
              "You were started as: Lead.\n\nYou run a body of work through other agents and deliver it whole.\n\n1. Break it into tasks.\n2. Start an agent for each.\n",
            ),
          ],
        },
      ],
    },
    {
      key: "release-writer",
      parts: [
        { of: "shared", pieces: SHARED },
        {
          of: "preset",
          pieces: [
            words(
              "You were started as: Release writer.\n\nYou write the release notes.\n\nRead what was merged since the last release, and say what changed for the people who use it, not how. One line each, the largest first.\n",
            ),
          ],
        },
        {
          of: "folder",
          pieces: [
            words("Your own folder: "),
            filled("folder"),
            words("/releases/"),
            filled("name"),
          ],
        },
      ],
    },
  ],
  worktree: [
    words("You work in a worktree of your own, "),
    filled("worktree"),
    words(", made for you from "),
    filled("repository"),
    words(". Its branch is "),
    filled("branch"),
    words(", from "),
    filled("start"),
    words("."),
  ],
  reminders: {
    nearlyFull: { kind: "sent", text: "Your memory is nearly full. Write down where you are." },
    shortened: { kind: "sent", text: "Your memory was shortened. Read your notes first." },
  },
  tools: [
    {
      harness: "claude-code",
      opening: null,
      verbs: [
        { verb: "agents list", readOnly: true },
        { verb: "agents send", readOnly: true },
        { verb: "tasks", readOnly: true },
        { verb: "inbox escalate", readOnly: true },
        { verb: "inbox withdraw", readOnly: true },
        { verb: "terminals screen", readOnly: true },
      ],
    },
    {
      harness: "codex",
      opening: "Bazhen's tools are how you reach the other agents.",
      verbs: [
        { verb: "tasks list", readOnly: true },
        { verb: "tasks start", readOnly: false },
        { verb: "inbox escalate", readOnly: false },
      ],
    },
  ],
};
