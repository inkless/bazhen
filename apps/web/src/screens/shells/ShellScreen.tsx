import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { Terminal } from "../../terminal/Terminal.tsx";
import { TerminalHead } from "../terminal-head/TerminalHead.tsx";
import { type OpenShell, hasTerminal, shellNotice } from "./notice.ts";
import { ShellNotice } from "./ShellNotice.tsx";
import { OFFER_LABELS, type ShellOffer, shellStanding } from "./standing.ts";
import "./shell-screen.css";

export type ShellScreenProps = {
  /** Null once it is closed, or for an address that names none. */
  shell: OpenShell | null;
  /** The clock its waits are counted to. */
  now: number;
  /** When this page sent its close, if it did. */
  closedAt?: number | undefined;
  pending?: boolean;
  onOffer: (id: string, offer: ShellOffer) => void;
};

/** An open shell: its head, what is wrong with it and what can be done, and its terminal. */
export function ShellScreen({ shell, now, closedAt, pending = false, onOffer }: ShellScreenProps) {
  if (shell === null) {
    return (
      <EmptyState title="This shell is closed.">
        <RouteLink to={{ name: "needs-you" }}>Go to Needs you</RouteLink>
      </EmptyState>
    );
  }
  const facts = { ...shell, needsRestart: shell.needsRestart !== null };
  const { kind, lamp, word, offers } = shellStanding(facts, now, closedAt);
  const words = shellNotice(kind, shell, now);
  const whose = shell.linkedAgentId === null ? "Standalone shell" : "An agent's shell";
  const head = (driven: ReactNode) => (
    <>
      <TerminalHead
        lamp={lamp}
        word={word}
        name={shell.label}
        subtitle={`${whose} · ${shell.cwd}`}
        driven={driven}
      />
      <LiveStatus text={words?.title ?? ""} />
      {words !== null && (
        <ShellNotice
          words={words}
          acts={offers.map((offer) => ({
            label: OFFER_LABELS[offer],
            onPress: () => onOffer(shell.id, offer),
          }))}
          pending={pending}
        />
      )}
    </>
  );
  if (!hasTerminal(shell)) {
    return (
      <section aria-label={shell.label} className="shell-well" data-terminal={shell.theme}>
        {head(null)}
      </section>
    );
  }
  return (
    <Terminal
      terminalId={shell.id}
      generation={shell.generation}
      kind="shell"
      theme={shell.theme}
      label={shell.label}
      head={head}
    />
  );
}
