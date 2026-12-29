import type { AgentLive, BackgroundItem } from "@bazhen/protocol/web";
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

const Items = ({ items, now, id }: { items: BackgroundItem[]; now: number; id?: string }) => (
  <ul id={id} className="task-rows">
    {items.map((item) => (
      <li key={item.id}>
        <Item item={item} now={now} />
      </li>
    ))}
  </ul>
);

/**
 * What an agent has in the background, as it was when its last turn ended. One or two are shown;
 * more are folded under how many of each kind there are, and stay as the person left them. Give it
 * the agent's id as its key.
 */
export function AgentBackground({ agentId, background, now }: AgentBackgroundProps) {
  const [open, setOpen] = useState(opened.has(agentId));
  const id = useId();
  const { items, asOf } = background;
  if (items.length <= SHOWN) {
    return (
      <PageSection
        title="In the background"
        level={3}
        count={asOf === null ? "as its last turn ended" : `as of ${ago(asOf, now)}`}
      >
        <Items items={items} now={now} />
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
          <span>{inShort(items, now) + (asOf === null ? "" : ` · as of ${ago(asOf, now)}`)}</span>
        </button>
      </h3>
      {open && <Items id={id} items={items} now={now} />}
    </section>
  );
}
