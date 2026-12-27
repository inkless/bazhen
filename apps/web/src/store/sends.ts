/**
 * What came of sending an agent's comments. `occupied` and `unseen` sent nothing, as its prompt held
 * text or wasn't to be seen; `unsure` may have. A `refused` one keeps its key, so that the same words
 * tried again can't arrive twice.
 */
export type Send =
  | { readonly status: "sending" }
  | { readonly status: "sent"; readonly count: number; readonly at: number }
  | { readonly status: "occupied" | "unseen" | "unsure" }
  | {
      readonly status: "refused";
      readonly why: string;
      readonly key: string;
      readonly body: string;
    };

/** The last send to each agent, by its id. */
export interface Sends {
  readonly of: (agentId: string) => Send | null;
  /** Takes the agent for one send; false while another is on its way. */
  readonly begin: (agentId: string) => boolean;
  readonly end: (agentId: string, came: Exclude<Send, { status: "sending" }>) => void;
  /** Forgets what came of the last one, unless it is still on its way. */
  readonly clear: (agentId: string) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** One for the whole page: a send can take the panel it was begun in off the page. */
export function createSends(): Sends {
  const sends = new Map<string, Send>();
  const wakes = new Set<() => void>();
  const wake = () => {
    for (const each of wakes) each();
  };
  const isOnItsWay = (agentId: string) => sends.get(agentId)?.status === "sending";
  return {
    of: (agentId) => sends.get(agentId) ?? null,
    begin(agentId) {
      if (isOnItsWay(agentId)) return false;
      sends.set(agentId, { status: "sending" });
      wake();
      return true;
    },
    end(agentId, came) {
      sends.set(agentId, came);
      wake();
    },
    clear(agentId) {
      if (isOnItsWay(agentId) || !sends.delete(agentId)) return;
      wake();
    },
    watch(each) {
      wakes.add(each);
      return () => {
        wakes.delete(each);
      };
    },
  };
}
