/** How the last send of a page's answers went; what was sent is told by the answers themselves. */
export type AnswerSend =
  | { readonly status: "none" | "sending" }
  /** The daemon said no. `isOther` where the page or the agent isn't as it was shown. */
  | { readonly status: "refused"; readonly why: string; readonly isOther: boolean }
  /** No answer came, so they may have arrived. */
  | { readonly status: "unsure"; readonly why: string };

/** Whom a page's answers go to: the person's choice, or the one it `isUsual` to send them to. */
export interface SendTo {
  readonly id: string;
  readonly label: string;
  readonly isUsual: boolean;
}

/** Whom each page's answers go to and how the last send went, by the page's path in the notebook. */
export interface PageSends {
  readonly of: (page: string) => AnswerSend;
  /**
   * Takes the page for one send of `body`, and answers its key: the one before's while that didn't
   * arrive for sure and the body is the same, so that it arrives once. Null while one is on its way.
   */
  readonly begin: (page: string, body: string) => string | null;
  /** `none` where it arrived. */
  readonly end: (page: string, came: Exclude<AnswerSend, { status: "sending" }>) => void;
  /** Null until one was chosen. */
  readonly to: (page: string) => SendTo | null;
  readonly choose: (page: string, to: SendTo | null) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

const NONE: AnswerSend = { status: "none" };
const SENDING: AnswerSend = { status: "sending" };

/** One for the whole app: turning the device or leaving the page takes away what a send began in. */
export function createPageSends(newKey: () => string): PageSends {
  const sends = new Map<string, { send: AnswerSend; body: string; key: string }>();
  const chosen = new Map<string, SendTo>();
  const wakes = new Set<() => void>();
  const wake = () => {
    for (const each of wakes) each();
  };
  return {
    of: (page) => sends.get(page)?.send ?? NONE,
    begin(page, body) {
      const last = sends.get(page);
      if (last?.send.status === "sending") return null;
      const key = last?.body === body ? last.key : newKey();
      sends.set(page, { send: SENDING, body, key });
      wake();
      return key;
    },
    end(page, came) {
      const last = sends.get(page);
      if (came.status === "none" || last === undefined) sends.delete(page);
      else sends.set(page, { ...last, send: came });
      wake();
    },
    to: (page) => chosen.get(page) ?? null,
    choose(page, to) {
      if (to === null) chosen.delete(page);
      else chosen.set(page, to);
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
