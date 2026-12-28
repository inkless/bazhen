import { type ReactNode, use } from "react";
import { addressesIn } from "../terminal/addresses-in.ts";
import "./addressed.css";
import { type Destination, DestinationContext, NotebookContext, shortName } from "./addresses.ts";
import { pathsIn } from "./notebook-paths.ts";
import { RouteLink } from "./router.tsx";

export type AddressedProps = {
  /** What someone else wrote, drawn as it is but for its addresses. */
  text: string;
  /** The text is only the start of what they wrote. */
  isCut?: boolean;
};

/**
 * Plain words with each address in them a link: a page of the app's by a short name, which opens in
 * place, and a site by its whole address as the browser reads it, so that no letter that looks like
 * another hides where it leads. An address the app doesn't open stays as it is written, and so does
 * one at the end of a cut text, as half an address leads elsewhere. A whole path in the notebook is
 * one too, where the app knows where that is.
 */
export function Addressed({ text, isCut = false }: AddressedProps) {
  const destinationOf = use(DestinationContext);
  const notebook = use(NotebookContext);
  const found = [
    ...addressesIn(text).map(({ address, at }) => ({
      at,
      length: address.length,
      to: destinationOf(address),
    })),
    ...(notebook === null ? [] : pathsIn(text, notebook)),
  ].toSorted((one, other) => one.at - other.at);
  const parts: ReactNode[] = [];
  let from = 0;
  for (const { at, length, to } of found) {
    const end = at + length;
    if (to === null || at < from || (isCut && !/\s/.test(text.slice(end)))) continue;
    parts.push(text.slice(from, at), <Address key={at} to={to} />);
    from = end;
  }
  return [...parts, text.slice(from)];
}

/** It reads from left to right, whatever the words around it do. */
function Address({ to }: { to: Destination }) {
  if ("route" in to) {
    return (
      <RouteLink to={to.route} going="into" className="addressed addressed-short">
        <bdi dir="ltr">{shortName(to.route) ?? to.address}</bdi>
      </RouteLink>
    );
  }
  return (
    <a href={to.outside} target="_blank" rel="noopener noreferrer" className="addressed">
      <bdi dir="ltr">{to.outside}</bdi>
    </a>
  );
}
