import type { StreamEnv } from "../client/terminal-stream.ts";

/**
 * How long what is typed before a shell can take it waits for that, from the first key on: a person
 * no longer expects a command to run on its own after that.
 */
export const KEPT_FOR_MS = 3_000;

/** Something typed: what a key sends, or a text pasted, which only the terminal knows how to send. */
export interface Typed {
  readonly text: string;
  readonly isPaste?: boolean;
}

/** What a person typed for one shell before it could take it. It is held here and nowhere else. */
export interface TypedEarly {
  /** Keeps `typed` after the rest, unless what came before it was dropped: a command's end is another command. */
  keep(typed: Typed): void;
  isEmpty(): boolean;
  /** Drops all of it, and all that comes. `isUntold` says the person is yet to be told. */
  drop(isUntold?: boolean): void;
  /** Hands over what is kept, and keeps no more. */
  end(): { readonly all: readonly Typed[]; readonly isUntold: boolean };
}

export function keepTyped({
  setTimeout,
  clearTimeout,
}: Pick<StreamEnv, "setTimeout" | "clearTimeout">): TypedEarly {
  let all: Typed[] = [];
  let timer: number | null = null;
  let isDropped = false;
  let isUntold = false;
  const clear = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    all = [];
  };
  const drop = (untold = false) => {
    clear();
    isDropped = true;
    isUntold ||= untold;
  };
  return {
    keep(typed) {
      if (isDropped) return;
      all.push(typed);
      timer ??= setTimeout(() => drop(true), KEPT_FOR_MS);
    },
    isEmpty: () => all.length === 0,
    drop,
    end() {
      const kept = { all, isUntold };
      clear();
      isDropped = true;
      return kept;
    },
  };
}

/** What each terminal's input does with what was typed for it before it had focus. */
const takers = new WeakMap<Element, (typed: TypedEarly) => void>();

/** Has `take` given what is typed for the terminal of `input` before it has focus. */
export const takeTyped = (input: Element, take: (typed: TypedEarly) => void): void =>
  void takers.set(input, take);

/** Gives the terminal of `input`, which has focus now, what was typed for it until then. */
export function giveTyped(input: Element, typed: TypedEarly): void {
  const take = takers.get(input);
  if (take === undefined) typed.drop();
  else take(typed);
}
