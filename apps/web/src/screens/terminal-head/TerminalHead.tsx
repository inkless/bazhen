import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import type { LampState } from "@bazhen/web-ui/tone.ts";
import type { ReactNode } from "react";
import "./terminal-head.css";

export type TerminalHeadProps = {
  lamp: LampState;
  /** The lamp's word, for a reader who can't see it. */
  word: string;
  name: string;
  /** What it is and where it works, cut to one line. */
  subtitle: string;
  /** Which other view drives the terminal, as the terminal says it; nothing when this one does. */
  driven?: ReactNode;
};

/** The strip over a terminal. It takes the terminal's colours, so it is drawn in `data-terminal`. */
export const TerminalHead = ({ lamp, word, name, subtitle, driven = null }: TerminalHeadProps) => (
  <header className="terminal-head">
    <Lamp state={lamp} />
    <h1 className="terminal-head-name">
      {name}
      <span className="visually-hidden">{`, ${word}`}</span>
    </h1>
    <p className="terminal-head-sub" title={subtitle}>
      {subtitle}
    </p>
    {driven !== null && <span className="terminal-head-driven">{driven}</span>}
  </header>
);
