import { describe, expect, it } from "vitest";
import { type ClaudeTerminal, promptDrawn, sayToClaude } from "./say-to-claude.ts";

const SAID = { first: "Please act on my comments.", rest: "a.ts, line 3\nWhy?" };
const SEND = "\u0018\u0013";
const TYPED = `type ${SAID.first}`;
const PASTED = `paste \n\n${SAID.rest}`;

type Key = (typed: string, text: string) => string | null;

interface Ways {
  readonly was?: string | null;
  /** What the prompt shows after each. */
  readonly onType?: Key;
  readonly onPaste?: Key;
  readonly onSend?: Key;
  readonly takes?: (sent: string) => boolean;
}

/** A Claude Code that draws what it is sent a moment later, and what it was sent. */
function claude({
  was = "",
  onType = (typed, text) => typed + text,
  onPaste = (typed) => `${typed}[Pasted text #1 +3 lines]`,
  onSend = () => "",
  takes = () => true,
}: Ways = {}) {
  const sent: string[] = [];
  const watchers = new Set<() => void>();
  let prompt = was;
  const take = (what: string, next: () => string | null) => {
    if (!takes(what)) return false;
    sent.push(what);
    queueMicrotask(() => {
      prompt = next();
      for (const drawn of watchers) drawn();
    });
    return true;
  };
  const terminal: ClaudeTerminal = {
    prompt: () => prompt,
    type: (text) =>
      take(`type ${text}`, () => (text === SEND ? onSend : onType)(prompt ?? "", text)),
    paste: (text) => take(`paste ${text}`, () => onPaste(prompt ?? "", text)),
    onDrawn(drawn) {
      watchers.add(drawn);
      return () => void watchers.delete(drawn);
    },
  };
  return { terminal, sent, watchers };
}

/** Time that runs out once everything already on its way has been drawn. */
const timers = { setTimeout: (run: () => void) => setTimeout(run, 0) };

const say = async (ways?: Ways) => {
  const { terminal, sent, watchers } = claude(ways);
  return { said: await sayToClaude(terminal, timers, SAID), sent, watching: watchers.size };
};

describe("sayToClaude", () => {
  it("types the first line, pastes the rest and sends both", async () => {
    expect(await say()).toEqual({
      said: "left",
      sent: [TYPED, PASTED, `type ${SEND}`],
      watching: 0,
    });
  });

  it("knows a first line that the prompt broke in two", async () => {
    const { said } = await say({ onType: () => "Please act on my com ments." });
    expect(said).toBe("left");
  });

  it.each([
    ["holds text", "half a thought", "occupied"],
    ["can't be seen", null, "unseen"],
  ])("sends nothing where the prompt %s", async (_, was, said) => {
    expect(await say({ was })).toEqual({ said, sent: [], watching: 0 });
  });

  it("sends nothing where the stream is gone", async () => {
    expect(await say({ takes: () => false })).toEqual({ said: "unseen", sent: [], watching: 0 });
  });

  it.each<[string, Ways, string[]]>([
    ["a dialog opens as it types", { onType: () => null }, [TYPED]],
    ["the person types too", { onType: (_, text) => `${text} oh` }, [TYPED]],
    ["a dialog opens as it pastes", { onPaste: () => null }, [TYPED, PASTED]],
    ["the paste isn't drawn", { onPaste: (typed) => typed }, [TYPED, PASTED]],
    ["the prompt keeps it", { onSend: (typed) => typed }, [TYPED, PASTED, `type ${SEND}`]],
    ["a dialog opens as it is sent", { onSend: () => null }, [TYPED, PASTED, `type ${SEND}`]],
    ["the stream goes before the paste", { takes: (what) => what === TYPED }, [TYPED]],
  ])("goes no further, and isn't sure, when %s", async (_, ways, sent) => {
    expect(await say(ways)).toEqual({ said: "unsure", sent, watching: 0 });
  });
});

const oneByOne = (found: (ClaudeTerminal | null)[]) => () => found.shift() ?? null;

describe("promptDrawn", () => {
  it("waits for a terminal that comes, and for its prompt", async () => {
    const [undrawn, drawn] = [claude({ was: null }).terminal, claude().terminal];
    expect(await promptDrawn(oneByOne([null, undrawn, drawn]), timers)).toBe(drawn);
  });

  it("gives up on one that never shows a prompt", async () => {
    const { terminal } = claude({ was: null });
    expect(await promptDrawn(() => terminal, timers)).toBeNull();
  });
});
