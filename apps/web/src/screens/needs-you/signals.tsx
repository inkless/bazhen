import { useEffect, useRef } from "react";
import { useHost } from "../../host/hooks.ts";
import { type NeedRow, useNeedsYou } from "../../subjects/needs-you.ts";

/** Where a notification of something that needs the person takes them. */
export const NEEDS_YOU_ROUTE = "/needs-you";

/** The most items told one notification each; more, after a sleep say, are told as one. */
const ONE_BY_ONE = 3;

/**
 * The attention items open in `open` that weren't in `seen`. With `seen` null, the first body the
 * page reads, there are none: what was open before the page loaded isn't news.
 */
export function freshItems(
  seen: ReadonlySet<string> | null,
  open: readonly NeedRow[],
): readonly NeedRow[] {
  if (seen === null) return [];
  return open.filter((row) => row.source === "attention" && !seen.has(row.id));
}

/**
 * What needs the person, told outside the page: the count on the badge, and a notification of
 * each item opened while the page is out of sight. A lock screen shows a notification to anyone,
 * so it names the agent and the kind, never the summary, which can carry a command or a token.
 * More than three at once are one notification of how many. Draws nothing, and clears the badge
 * when it goes; the app mounts it once, whatever screen is open.
 */
export function NeedsYouSignals(): null {
  const host = useHost();
  const needs = useNeedsYou(0);
  const seen = useRef<ReadonlySet<string> | null>(null);
  const open = needs.status === "loading" ? undefined : needs.data?.open;
  const count = open?.length;

  useEffect(() => {
    if (count !== undefined) host.badge(count);
  }, [host, count]);

  useEffect(() => () => host.badge(0), [host]);

  useEffect(() => {
    if (open === undefined) return;
    const fresh = freshItems(seen.current, open);
    seen.current = new Set(open.map((row) => row.id));
    if (fresh.length === 0 || host.shown()) return;
    if (fresh.length > ONE_BY_ONE) {
      host.notify("Needs you", `${fresh.length} need you`, NEEDS_YOU_ROUTE);
      return;
    }
    for (const row of fresh) {
      host.notify(row.agentLabel ?? row.label, `${row.label}: needs you`, NEEDS_YOU_ROUTE);
    }
  }, [host, open]);

  return null;
}
