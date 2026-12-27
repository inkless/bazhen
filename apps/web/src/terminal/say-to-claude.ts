/** What is used here of a terminal that Claude Code runs in. */
export interface ClaudeTerminal {
  /** What is typed in its prompt, or null where none is drawn. */
  prompt(): string | null;
  /** Sends `text` as keys, and says whether it could be sent. */
  type(text: string): boolean;
  /** Sends `text` as a paste, and says whether it could be sent. */
  paste(text: string): boolean;
  /** Calls `drawn` each time its screen has changed, until the returned stop. */
  onDrawn(drawn: () => void): () => void;
}

interface Timers {
  readonly setTimeout: (run: () => void, ms: number) => unknown;
}

/**
 * What came of it: it left the prompt; nothing was sent, as the prompt held text or wasn't to be
 * seen; or it was begun and not seen to leave, so it may be in the prompt still.
 */
export type Said = "left" | "occupied" | "unseen" | "unsure";

/** How long each key's effect may take to be drawn. */
export const DRAWN_WITHIN_MS = 5000;

/**
 * Claude Code's own keys to send what is in the prompt at once. Unlike Enter they act on the prompt
 * alone, whatever else is on the screen.
 */
const SEND = "\u0018\u0013";

/** How often a terminal that isn't drawn yet is looked for. */
const LOOK_EVERY_MS = 100;

/**
 * The terminal that `find` gives, once its prompt is to be seen, as one just brought back on the
 * page takes a moment to draw; null if that takes too long.
 */
export async function promptDrawn(
  find: () => ClaudeTerminal | null,
  timers: Timers,
): Promise<ClaudeTerminal | null> {
  for (let waited = 0; waited <= DRAWN_WITHIN_MS; waited += LOOK_EVERY_MS) {
    const terminal = find();
    if (terminal !== null && terminal.prompt() !== null) return terminal;
    await new Promise<void>((resolve) => void timers.setTimeout(resolve, LOOK_EVERY_MS));
  }
  return null;
}

const squeezed = (text: string) => text.replaceAll(/\s/g, "");

/**
 * Sends `first` and `rest` to Claude Code as one message, by its prompt. `first` is typed, so that
 * the model reads it as the person's own words and `rest` as a paste of theirs. It goes on only while
 * the prompt shows what it should, and does nothing twice.
 */
export async function sayToClaude(
  terminal: ClaudeTerminal,
  timers: Timers,
  { first, rest }: { readonly first: string; readonly rest: string },
): Promise<Said> {
  /** Whether the prompt comes to be as `isRight` says in time. A dialog may cover it meanwhile. */
  const comes = (isRight: (typed: string) => boolean) =>
    new Promise<boolean>((resolve) => {
      const watching = new AbortController();
      const end = (came: boolean) => {
        watching.abort();
        resolve(came);
      };
      const look = () => {
        const typed = terminal.prompt();
        if (typed !== null && isRight(typed)) end(true);
      };
      watching.signal.addEventListener("abort", terminal.onDrawn(look));
      timers.setTimeout(() => end(false), DRAWN_WITHIN_MS);
      look();
    });

  const was = terminal.prompt();
  if (was === null) return "unseen";
  if (was !== "") return "occupied";
  const steps = [
    {
      send: () => terminal.type(first),
      isRight: (typed: string) => squeezed(typed) === squeezed(first),
    },
    {
      send: () => terminal.paste(`\n\n${rest}`),
      isRight: (typed: string) =>
        squeezed(typed).startsWith(squeezed(first)) && squeezed(typed) !== squeezed(first),
    },
    { send: () => terminal.type(SEND), isRight: (typed: string) => typed === "" },
  ];
  for (const [nth, { send, isRight }] of steps.entries()) {
    if (!send()) return nth === 0 ? "unseen" : "unsure";
    if (!(await comes(isRight))) return "unsure";
  }
  return "left";
}
