/** The times a page of lists is narrowed to. */
export const WHENS = [
  { id: "any", label: "Any time" },
  { id: "today", label: "Today" },
  { id: "yesterday", label: "Yesterday" },
  { id: "week", label: "Last 7 days" },
  { id: "month", label: "Last 30 days" },
  { id: "older", label: "Before that" },
] as const;

export type When = (typeof WHENS)[number]["id"];

const DAY_MS = 86_400_000;

/** The time from `since` on, and before `before`. */
export interface Times {
  readonly since?: string;
  readonly before?: string;
}

const midnight = (now: number, daysBack: number) => {
  const day = new Date(now);
  return new Date(day.getFullYear(), day.getMonth(), day.getDate() - daysBack).toISOString();
};

const ago = (now: number, days: number) => new Date(now - days * DAY_MS).toISOString();

const TIMES: Readonly<Record<When, (now: number) => Times>> = {
  any: () => ({}),
  today: (now) => ({ since: midnight(now, 0) }),
  yesterday: (now) => ({ since: midnight(now, 1), before: midnight(now, 0) }),
  week: (now) => ({ since: ago(now, 7) }),
  month: (now) => ({ since: ago(now, 30) }),
  older: (now) => ({ before: ago(now, 30) }),
};

/** `when` at `now`, as the daemon is asked for it. */
export const timesOf = (when: When, now: number): Times => TIMES[when](now);
