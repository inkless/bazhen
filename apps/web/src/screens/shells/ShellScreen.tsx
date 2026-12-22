import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { Terminal } from "../../terminal/Terminal.tsx";
import { TerminalHead } from "../terminal-head/TerminalHead.tsx";
import { type OpenShell, type ShellNoticeWords, hasTerminal, shellNotice } from "./notice.ts";
import { OFFER_LABELS, type ShellOffer, shellStanding } from "./standing.ts";
import "./shell-screen.css";

type OfferProps = {
  offers: readonly ShellOffer[];
  /** An action on it is on its way, so another can't be sent. */
  pending: boolean;
  onOffer: (offer: ShellOffer) => void;
};

/** Reads out its title alone: a countdown in its text would be read at every second. */
const ShellNotice = ({
  words: { tone, title, text, command },
  offers,
  pending,
  onOffer,
}: OfferProps & { words: ShellNoticeWords }) => (
  <div className="shell-notice" data-tone={tone}>
    <p>
      <strong>{title}</strong> {text}
      {command !== undefined && <code>{command}</code>}
    </p>
    {offers.length > 0 && (
      <div className="shell-notice-offers">
        {offers.map((offer, i) => (
          <Button
            key={offer}
            size="sm"
            variant={i === 0 ? "primary" : "secondary"}
            isDisabled={pending}
            onPress={() => onOffer(offer)}
          >
            {OFFER_LABELS[offer]}
          </Button>
        ))}
      </div>
    )}
  </div>
);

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
          offers={offers}
          pending={pending}
          onOffer={(offer) => onOffer(shell.id, offer)}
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
