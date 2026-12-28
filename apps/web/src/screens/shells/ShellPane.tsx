import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import type { ReactNode } from "react";
import { Terminal } from "../../terminal/Terminal.tsx";
import { type OpenShell, hasTerminal, shellNotice } from "./notice.ts";
import { ShellNotice } from "./ShellNotice.tsx";
import { OFFER_LABELS, type ShellOffer, type Standing, shellStanding } from "./standing.ts";
import "./shell-screen.css";

/** How an open shell stands at `now`. */
export const standingOf = (shell: OpenShell, now: number, closedAt?: number): Standing =>
  shellStanding({ ...shell, needsRestart: shell.needsRestart !== null }, now, closedAt);

export type ShellPaneProps = {
  shell: OpenShell;
  /** The clock its waits are counted to. */
  now: number;
  /** When this page sent its close, if it did. */
  closedAt?: number | undefined;
  pending?: boolean;
  onOffer: (id: string, offer: ShellOffer) => void;
  /** Draws what goes over it all, given how it stands and which other view drives it. */
  head?: (standing: Standing, driven: ReactNode) => ReactNode;
  /** Drawn between its notice and its terminal. */
  children?: ReactNode;
};

/** A shell's terminal, or the room for one, under what is wrong with it and what can be done. */
export function ShellPane({
  shell,
  now,
  closedAt,
  pending = false,
  onOffer,
  head,
  children,
}: ShellPaneProps) {
  const standing = standingOf(shell, now, closedAt);
  const words = shellNotice(standing.kind, shell, now);
  const over = (driven: ReactNode) => (
    <>
      {head?.(standing, driven)}
      <LiveStatus text={words?.title ?? ""} />
      {words !== null && (
        <ShellNotice
          words={words}
          acts={standing.offers.map((offer) => ({
            label: OFFER_LABELS[offer],
            onPress: () => onOffer(shell.id, offer),
          }))}
          pending={pending}
        />
      )}
      {children}
    </>
  );
  if (!hasTerminal(shell)) {
    return (
      <section
        aria-label={shell.label}
        className="shell-well"
        data-shell-id={shell.id}
        data-terminal={shell.theme}
      >
        {over(null)}
      </section>
    );
  }
  return (
    <Terminal
      terminalId={shell.id}
      generation={shell.generation}
      kind="shell"
      keepsTyped={shell.state === "running" && !pending}
      theme={shell.theme}
      label={shell.label}
      head={over}
    />
  );
}
