import { Button } from "@bazhen/web-ui/Button.tsx";
import { useHost } from "../../host/hooks.ts";
import { useToast } from "../../shell/toasts.tsx";
import { CLOSED_STEP, type Outcome, useNeedsYou } from "../../subjects/needs-you.ts";

/** What came of a denial's reason, by its outcome. */
export const DENIED: Partial<Record<Outcome, string>> = {
  told: "Denied. The agent has your reason.",
  untold: "Denied. The agent may not have got your reason.",
  unknown: "Denied. It isn't known whether the agent got your reason.",
};

/** What a card holds that was never sent: words alone, or an answer picked, with words or without. */
export type Unsent = "nothing" | "words" | "answer";

/** `Unsent` in a sentence: what it is called, what stands for it, and what becomes of it. */
const UNSENT = {
  words: { it: "them", were: "your words weren't", can: "your words can't" },
  answer: { it: "it", were: "your answer wasn't", can: "your answer can't" },
} as const;

/**
 * Why the words in a row's box can't be sent from it, or what came of them. `closed` is how the
 * daemon says its item closed, where that is known.
 */
export function whyOver(
  ended: boolean,
  outcome: Outcome,
  unsent: Unsent,
  denies: boolean,
  closed: string | null = null,
): string {
  const words = unsent === "nothing" ? null : UNSENT[unsent];
  const copyIt = words !== null ? " Copy it if you still need it." : "";
  const denied = DENIED[outcome];
  if (denied !== undefined) return `${denied}${copyIt}`;
  if (denies && !ended && outcome === "none") {
    return `This request can't be answered here now, so your reason can't be sent.${copyIt}`;
  }
  const copy = words === null ? "" : ` Copy ${words.it} if you still need ${words.it}.`;
  if (outcome === "unsure") {
    const why = ended ? "This has closed" : "This agent takes no messages now";
    return `${why}, and it isn't known whether your answer arrived. Look in the agent's terminal before you send it again.`;
  }
  if (outcome === "sent") {
    return words === null
      ? "Your reply was sent."
      : `Your reply was sent without ${unsent === "words" ? "these words" : "this answer"}.${copy}`;
  }
  if (!ended) {
    return words === null
      ? "This agent takes no messages now."
      : `This agent takes no messages now, so ${words.can} be sent.${copy}`;
  }
  const elsewhere =
    closed === null ? "This was closed or answered elsewhere" : `This has closed (${closed})`;
  const why = outcome === "dismissed" ? "You dismissed this" : elsewhere;
  return words === null ? `${why}.` : `${why}, so ${words.were} sent.${copy}`;
}

/** What `whyOver` says of a row that has ended, which the open rows no longer say anything of. */
export function EndedWhy({
  id,
  outcome,
  unsent,
  denies,
}: {
  id: string;
  outcome: Outcome;
  unsent: Unsent;
  denies: boolean;
}) {
  const needs = useNeedsYou(CLOSED_STEP);
  const shown = needs.status === "loading" ? undefined : needs.data;
  const closed = shown?.closed.find((row) => row.id === id);
  return whyOver(true, outcome, unsent, denies, closed?.closeText);
}

/** Copies the words of a box that can't be sent; not drawn where the page has no clipboard. */
export function CopyWords({ text }: { text: string }) {
  const host = useHost();
  const { show } = useToast();
  if (!host.capabilities.has("copy")) return null;
  const copy = () =>
    host.copy(text).then(
      () => show("Copied your words."),
      () =>
        show("Your words weren't copied.", {
          failure: true,
          detail: "Select them in their box and copy them from there.",
        }),
    );
  return (
    <Button data-stop="copy" onPress={() => void copy()}>
      Copy
    </Button>
  );
}
