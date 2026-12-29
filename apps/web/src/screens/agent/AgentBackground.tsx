import type { AgentLive, BackgroundItem, HarnessId } from "@bazhen/protocol/web";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useId, useState } from "react";
import { KINDS, dueAt, inShort } from "../fleet/background.ts";
import { ago } from "../fleet/line.ts";
import { PageSection } from "../tasks/PageSection.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";

/** How many are shown as they are: more are folded under one line, until a person opens it. */
const SHOWN = 2;

/** The agents whose folded list a person has open, while the page lives. */
const opened = new Set<string>();

export type AgentBackgroundProps = {
  agentId: string;
  harness: HarnessId;
  background: NonNullable<AgentLive["background"]>;
  now: number;
};

const due = ({ nextAt, repeats }: BackgroundItem, now: number) => {
  if (nextAt === null) return repeats ? "Repeats" : null;
  return repeats ? `Next at ${dueAt(nextAt, now)}, repeats` : `At ${dueAt(nextAt, now)}`;
};

/** One of them; a press shows all of its command, which else is one line. */
function Item({ item, now }: { item: BackgroundItem; now: number }) {
  const [open, setOpen] = useState(false);
  const { kind, title, command } = item;
  const says = title ?? command;
  const when = kind === "job" ? due(item, now) : null;
  const drawn = (
    <>
      <span
        className="agent-background-title"
        data-code={title === null || undefined}
        data-open={open || undefined}
      >
        {says ?? "Unnamed"}
      </span>
      <span className="agent-background-kind">{KINDS[kind]}</span>
      {when !== null && <span className="agent-background-more">{when}</span>}
      {title !== null && command !== null && (
        <span className="agent-background-more" data-code data-open={open || undefined}>
          {command}
        </span>
      )}
    </>
  );
  if (command === null) return <div className="agent-background-item">{drawn}</div>;
  return (
    <button
      type="button"
      className="agent-background-item"
      aria-expanded={open}
      onClick={() => setOpen(!open)}
    >
      {drawn}
    </button>
  );
}

const Items = ({ items, now }: { items: BackgroundItem[]; now: number }) => (
  <ul className="task-rows">
    {items.map((item) => (
      <li key={item.id}>
        <Item item={item} now={now} />
      </li>
    ))}
  </ul>
);

/** How old what is said is; null for what is so now. */
const age = ({ asOf, live }: AgentBackgroundProps["background"], now: number) => {
  if (live) return null;
  return asOf === null ? "as its last turn ended" : `as of ${ago(asOf, now)}`;
};

/** Codex alone starts no turn as a command ends, so its agent doesn't go on by itself. */
const Unwoken = ({ of, count }: { of: HarnessId; count: number }) =>
  of === "codex" && (
    <p className="agent-background-note">
      {`Codex doesn\u2019t wake the agent when ${count === 1 ? "it" : "one"} ends.`}
    </p>
  );

/**
 * What an agent has in the background, now or as its last turn ended. One or two are shown;
 * more are folded under how many of each kind there are, and stay as the person left them. Give it
 * the agent's id as its key.
 */
export function AgentBackground({ agentId, harness, background, now }: AgentBackgroundProps) {
  const [open, setOpen] = useState(opened.has(agentId));
  const id = useId();
  const { items, asOf, live } = background;
  if (items.length <= SHOWN) {
    return (
      <PageSection title="In the background" level={3} count={age(background, now) ?? undefined}>
        <Items items={items} now={now} />
        <Unwoken of={harness} count={items.length} />
      </PageSection>
    );
  }
  const toggle = () => {
    if (open) opened.delete(agentId);
    else opened.add(agentId);
    setOpen(!open);
  };
  return (
    <section className="agent-background-many">
      <h3>
        <button
          type="button"
          className="agent-messages-toggle"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={toggle}
        >
          <Icon name={open ? "chevron-down" : "chevron-right"} size="sm" />
          <span className="agent-section-title">In the background</span>{" "}
          <span>
            {inShort(items, now) + (live || asOf === null ? "" : ` · as of ${ago(asOf, now)}`)}
          </span>
        </button>
      </h3>
      {open && (
        <div id={id}>
          <Items items={items} now={now} />
          <Unwoken of={harness} count={items.length} />
        </div>
      )}
    </section>
  );
}
