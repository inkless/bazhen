import { useEffect, useState } from "react";
import { useStores } from "../store/hooks.ts";

/** How often a link is given another ticket, which opens its file for a minute. */
export const TICKET_AGAIN_MS = 45_000;

/**
 * The link that opens the notebook's file at `address` in a tab of its own. A link shows no pass,
 * so where this page needs one, or `elsewhere` says another browser opens it, the link carries a
 * ticket, asked for before it is pressed: a tab opened after a wait is blocked as a pop-up.
 */
export function useFileLink(address: string, elsewhere: boolean): string {
  const { client } = useStores();
  const [ticket, setTicket] = useState<{ readonly of: string; readonly ticket: string } | null>(
    null,
  );
  useEffect(() => {
    let isGone = false;
    const ask = () => {
      if (document.visibilityState !== "visible") return;
      client.ticket(address, elsewhere).then(
        (given) => {
          if (!isGone) setTicket(given === null ? null : { of: address, ticket: given });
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
  }, [client, address, elsewhere]);
  const plain = `/v1/files/${address}`;
  return ticket?.of === address ? `${plain}?ticket=${ticket.ticket}` : plain;
}
