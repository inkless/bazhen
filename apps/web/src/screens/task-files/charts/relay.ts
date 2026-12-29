import { type Answer, type Ask, MOST_PICTURE, READY } from "./drawing-says.ts";

/** The most characters of an answer: a picture for each scheme, and what is said of them. */
const MOST_ANSWER = 2 * MOST_PICTURE + 1_000;

/** What the relay says once the worker has ended for a message that wasn't the answer. */
export const BROKEN = "broken";

/** What the app tells the relay: the library, which starts the worker, then a chart at a time. */
export type Told = { readonly library: string } | Ask;

/** The worker, as the relay has it. */
export interface Running {
  readonly ask: (ask: Ask) => void;
  readonly end: () => void;
}

/** Whether `said` is an answer to the chart `id`, no longer than one is; what it says is the app's to check. */
function answers(id: number, said: unknown): said is Answer {
  if (typeof said !== "object" || said === null || Reflect.get(said, "id") !== id) return false;
  let length = 0;
  for (const [name, value] of Object.entries(said)) {
    if (typeof value !== "string" && typeof value !== "number" && value !== null) return false;
    length += name.length + (typeof value === "string" ? value.length : 1);
  }
  return length <= MOST_ANSWER;
}

/**
 * Has the worker answer the app once for each chart. The worker reads a stranger's text, so it is
 * ended at the first message that isn't the one awaited. This runs in a worker of its own between the
 * two: whatever comes without end, or takes long to unpack, holds up neither the frame nor the app,
 * which may share a thread.
 */
export function relay(
  app: { hear: (heard: (told: Told) => void) => void; say: (said: unknown) => void },
  start: (library: string, heard: (said: unknown) => void, failed: () => void) => Running,
): void {
  let worker: Running | null = null;
  let awaited: number | typeof READY | null = null;
  const end = () => {
    if (worker === null) return;
    worker.end();
    worker = null;
    app.say(BROKEN);
  };
  const heard = (said: unknown) => {
    if (worker === null) return;
    const isAwaited =
      awaited === READY ? said === READY : awaited !== null && answers(awaited, said);
    if (!isAwaited) {
      end();
      return;
    }
    awaited = null;
    app.say(said);
  };
  app.hear((told) => {
    if ("library" in told) {
      awaited = READY;
      worker = start(told.library, heard, end);
      return;
    }
    awaited = told.id;
    worker?.ask(told);
  });
}
