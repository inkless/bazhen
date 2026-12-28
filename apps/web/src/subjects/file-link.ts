import { useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** How often a link is given another ticket, which opens its file for a minute. */
export const TICKET_AGAIN_MS = 45_000;

/**
 * The link that opens the notebook's file at `address` in a tab of its own; null until there is one.
 * A link can show no pass, so it carries a ticket, asked for before it is pressed: a tab opened after
 * a wait is blocked as a pop-up.
 */
export function useFileLink(address: string): string | null {
  const { client } = useStores();
  const [ticket, setTicket] = useState<{ readonly of: string; readonly ticket: string } | null>(
    null,
  );
  useEffect(() => {
    let isGone = false;
    const ask = () => {
      if (document.visibilityState !== "visible") return;
      client.ticket(address).then(
        (given) => {
          if (!isGone) setTicket({ of: address, ticket: given });
        },
        // The link stays as it is, and the next ask may be answered.
        () => undefined,
      );
    };
    ask();
    const again = setInterval(ask, TICKET_AGAIN_MS);
    document.addEventListener("visibilitychange", ask);
    return () => {
      isGone = true;
      clearInterval(again);
      document.removeEventListener("visibilitychange", ask);
    };
  }, [client, address]);
  return ticket?.of === address ? `/v1/files/${address}?ticket=${ticket.ticket}` : null;
}
