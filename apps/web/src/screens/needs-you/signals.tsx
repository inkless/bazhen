import { useEffect, useRef } from "react";
import { useHost } from "../../host/hooks.ts";
import { useConnection } from "../../subjects/connection.ts";
import {
  type NeedRow,
  type NeedsYou,
  useDraftsSeeOpen,
  useNeedsYou,
  useNeedsYouAt,
} from "../../subjects/needs-you.ts";

/** Where a notification of something that needs the person takes them. */
export const NEEDS_YOU_ROUTE = "/needs-you";

/** The most items told one notification each; more, after a sleep say, are told as one. */
const ONE_BY_ONE = 3;

/**
 * What was opened after the event `seen`: the attention items among the rows shown, and how many
 * more there are that no row shows. With `seen` null, the first body the page reads, there are
 * none: what was open before the page loaded isn't news.
 */
export function freshIn(
  seen: number | null,
  needs: NeedsYou,
): { items: readonly NeedRow[]; unshown: number } {
  if (seen === null) return { items: [], unshown: 0 };
  const items = needs.open.filter((row) => row.source === "attention" && row.openedEvent > seen);
  const opened = needs.openings.filter((event) => event > seen).length;
  return { items, unshown: Math.max(0, opened - items.length) };
}

/**
 * What needs the person, told outside the page: the count on the badge, and a notification of
 * each item opened while the page is out of sight. A lock screen shows a notification to anyone,
 * so it names the agent and the kind, never the summary, which can carry a command or a token.
 * More than three at once are one notification of how many, and so are those the view counts but
 * has no row for. Where the person named this computer, the title and each notification say which it
 * is. It also tells the words kept for dismissed items which are open again. Draws nothing, and clears the badge when it goes; the app mounts it once,
 * whatever screen is open.
 */
export function NeedsYouSignals(): null {
  const host = useHost();
  const needs = useNeedsYou(0);
  const at = useNeedsYouAt(0);
  const { computer } = useConnection();
  const seen = useRef<number | null>(null);
  const now = needs.status === "loading" ? undefined : needs.data;
  const count = now?.openCount;
  useDraftsSeeOpen(now);

  useEffect(() => {
    if (count !== undefined) host.badge(count);
  }, [host, count]);

  useEffect(() => () => host.badge(0), [host]);

  useEffect(() => host.named(computer), [host, computer]);

  useEffect(() => {
    if (now === undefined || at === null) return;
    const { items, unshown } = freshIn(seen.current, now);
    // Not the highest opening read: an item closed before the page loaded may open again, and
    // another store's events start lower.
    seen.current = at;
    if (host.shown()) return;
    const all = items.length + unshown;
    const notify = (title: string, body: string) =>
      host.notify(computer === null ? title : `${computer}: ${title}`, body, NEEDS_YOU_ROUTE);
    if (all > ONE_BY_ONE) {
      notify("Needs you", `${all} need you`);
      return;
    }
    for (const row of items) {
      notify(row.agentLabel ?? row.label, `${row.label}: needs you`);
    }
    if (unshown > 0) {
      const more = unshown === 1 ? "1 more needs you" : `${unshown} more need you`;
      notify("Needs you", more);
    }
  }, [host, now, at, computer]);

  return null;
}
