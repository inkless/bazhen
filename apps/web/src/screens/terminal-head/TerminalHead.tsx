import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import type { LampState } from "@bazhen/web-ui/tone.ts";
import type { ReactNode, Ref } from "react";
import "./terminal-head.css";

export type TerminalHeadProps = {
  lamp: LampState;
  /** The lamp's word, for a reader who can't see it. */
  word: string;
  name: string;
  /** The name as it is read out, where that isn't as it is drawn. */
  said?: string;
  /** What stands beside its name, whole. */
  tag?: ReactNode;
  /** What it is and where it works, cut to one line. */
  subtitle: string;
  /** Which other view drives the terminal, as the terminal says it; nothing when this one does. */
  driven?: ReactNode;
  /** Holds that instead, for a terminal that says it here from under a line of more than its own. */
  drivenRef?: Ref<HTMLSpanElement> | undefined;
  /** The controls at its end. */
  action?: ReactNode;
};

/** The strip over a terminal. It takes the terminal's colours, so it is drawn in `data-terminal`. */
export const TerminalHead = ({
  lamp,
  word,
  name,
  said = name,
  tag,
  subtitle,
  driven = null,
  drivenRef,
  action,
}: TerminalHeadProps) => (
  <header className="terminal-head">
    <Lamp state={lamp} />
    <div className="terminal-head-words">
      <h1 className="terminal-head-name" aria-label={`${said}, ${word}`}>
        {name}
      </h1>
      {tag}
      <p className="terminal-head-sub" title={subtitle}>
        {subtitle}
      </p>
      {(driven !== null || drivenRef !== undefined) && (
        <span ref={drivenRef} className="terminal-head-driven">
          {driven}
        </span>
      )}
    </div>
    {action}
  </header>
);
