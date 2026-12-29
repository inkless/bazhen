import type { Spending, SpendingAmount, SpendingProject } from "../../subjects/spending.ts";

/** What a page's amounts are compared in: tokens only where nothing on it has dollars. */
export type Unit = "dollars" | "tokens";

const MICROS = 1_000_000;

const tokensOf = ({ inputTokens, outputTokens }: SpendingAmount) => inputTokens + outputTokens;

export const unitOf = (total: SpendingAmount): Unit =>
  total.usdMicros === 0 && tokensOf(total) > 0 ? "tokens" : "dollars";

/** How much of `unit` `spent` is, to compare with another. */
export const amountIn = (spent: SpendingAmount, unit: Unit): number =>
  unit === "dollars" ? spent.usdMicros : tokensOf(spent);

function dollars(micros: number): string {
  if (micros > 0 && micros < MICROS) return "under $1";
  return `$${Math.round(micros / MICROS).toLocaleString("en")}`;
}

/** `tokens` as `900`, `12.3K` or `4.5M`, cut and not rounded, as `bazhen spending` says them. */
function short(tokens: number): string {
  const [unit, letter] = tokens < MICROS ? [1000, "K"] : [MICROS, "M"];
  if (tokens < 1000) return String(tokens);
  return `${(Math.floor((tokens * 10) / unit) / 10).toFixed(1)}${letter}`;
}

/** `spent` in `unit` alone. */
export const amountSaid = (spent: SpendingAmount, unit: Unit): string =>
  unit === "dollars" ? dollars(spent.usdMicros) : short(tokensOf(spent));

/** {@link amountSaid}, no wider than a day of seven is on a phone. */
export function amountOverBar(spent: SpendingAmount, unit: Unit): string {
  const { usdMicros } = spent;
  if (unit === "tokens" || usdMicros === 0) return amountSaid(spent, unit);
  if (usdMicros < MICROS) return "<$1";
  const whole = Math.round(usdMicros / MICROS);
  return whole < 10_000 ? dollars(usdMicros) : `$${short(whole)}`;
}

/** `spent` where it stands alone: in dollars, or else in tokens, which it names. */
export const figureOf = (spent: SpendingAmount): string =>
  spent.usdMicros === 0 && tokensOf(spent) > 0
    ? `${short(tokensOf(spent))} tokens`
    : dollars(spent.usdMicros);

/** The tokens `spent` has beside its dollars, which can't be added to them; null for none. */
const besideOf = (spent: SpendingAmount): string | null =>
  spent.usdMicros > 0 && tokensOf(spent) > 0 ? `${short(tokensOf(spent))} tokens` : null;

type Told = Pick<Spending, "total" | "projects">;

const unknownIn = ({ projects }: Told) => projects.reduce((sum, { unknown }) => sum + unknown, 0);

/** What was spent `when`, such as "in 7 days", in one line. */
export function headlineOf(told: Told, when: string): string {
  const { total } = told;
  if (tokensOf(total) === 0 && total.usdMicros === 0) {
    return `${unknownIn(told) > 0 ? "Not known" : "Nothing spent"} ${when}`;
  }
  if (unitOf(total) === "tokens") return `${figureOf(total)} ${when}`;
  if (total.usdMicros < MICROS) return `Under $1 ${when}`;
  return `About ${dollars(total.usdMicros)} ${when}`;
}

/** What the headline's amount is, and what isn't in it. */
export function notesOf(told: Told): readonly string[] {
  const { total } = told;
  const notes: string[] = [];
  if (total.usdMicros > 0) {
    notes.push(
      "Claude Code’s own estimate at list price. A guide, not your bill: with a subscription you don’t pay this.",
    );
  }
  if (tokensOf(total) > 0) {
    notes.push(
      total.usdMicros > 0
        ? `Not in it: ${short(tokensOf(total))} tokens of Codex, which gives no dollars.`
        : "Codex gives tokens, no dollars.",
    );
  }
  const unknown = unknownIn(told);
  if (unknown > 0) {
    const [who, says] =
      unknown === 1
        ? ["1 agent", "doesn’t say what it spends"]
        : [`${unknown} agents`, "don’t say what they spend"];
    notes.push(notes.length > 0 ? `Not in it: ${who} that ${says}.` : `${who} ${says}.`);
  }
  return notes;
}

/** Whether nothing is known of what a project's agents spent. */
export const isUnknown = ({ agents, unknown }: SpendingProject): boolean =>
  agents > 0 && unknown === agents;

/** How many agents a project's amount is of, and what it leaves out. */
export function agentsIn(project: SpendingProject, unit: Unit): string {
  const { agents, unknown, spentNothing } = project;
  const beside = unit === "dollars" ? besideOf(project.spent) : null;
  const said = [
    agents === 1 ? "1 agent" : `${agents} agents`,
    project.project === null && `${agents === 1 ? "its" : "their"} project isn’t known`,
    unknown > 0 && !isUnknown(project) && `${unknown} of them not known`,
    spentNothing > 0 && `${spentNothing} more spent nothing`,
  ]
    .filter(Boolean)
    .join(", ");
  return beside === null ? said : `${said} · also ${beside}`;
}

const WAYS = {
  short: { weekday: "short", day: "numeric" },
  date: { month: "short", day: "numeric" },
  long: { weekday: "long", month: "long", day: "numeric" },
} as const satisfies Record<string, Intl.DateTimeFormatOptions>;

/** The day `day`, as the daemon writes one: "Sun 27", "Dec 27" or "Sunday, December 27". */
export function dayName(day: string, way: keyof typeof WAYS): string {
  const at = new Date(`${day}T00:00:00Z`);
  const parts = new Intl.DateTimeFormat("en-US", { ...WAYS[way], timeZone: "UTC" });
  if (way !== "short") return parts.format(at);
  const part = (type: string) => parts.formatToParts(at).find((one) => one.type === type)?.value;
  return `${part("weekday")} ${part("day")}`;
}
