import { useState } from "react";
import { Case } from "../gallery/kit.tsx";
import type { StoryMeta } from "../gallery/gallery.ts";
import { SegmentedControl, type Segment } from "./SegmentedControl.tsx";

export default { title: "SegmentedControl", component: SegmentedControl } satisfies StoryMeta;

type View = "terminal" | "prs" | "task";
const VIEWS: readonly Segment<View>[] = [
  { id: "terminal", label: "Terminal" },
  { id: "prs", label: "PRs" },
  { id: "task", label: "Task" },
];

type Filter = "all" | "you" | "agents" | "waiting";
const FILTERS: readonly Segment<Filter>[] = [
  { id: "all", label: "All" },
  { id: "you", label: "You" },
  { id: "agents", label: "Agents" },
  { id: "waiting", label: "Waiting" },
];

export const Tabs = () => {
  const [view, setView] = useState<View>("terminal");
  return (
    <SegmentedControl mode="tabs" label="Agent" items={VIEWS} selected={view} onSelect={setView}>
      <p>The {view} panel.</p>
    </SegmentedControl>
  );
};

export const Radio = () => {
  const [filter, setFilter] = useState<Filter>("all");
  return (
    <SegmentedControl
      mode="radio"
      label="Show"
      items={FILTERS}
      selected={filter}
      onSelect={setFilter}
    />
  );
};

export const WithCounts = () => {
  const [filter, setFilter] = useState<Filter>("waiting");
  const counts: Record<Filter, number> = { all: 12, you: 2, agents: 7, waiting: 3 };
  return (
    <SegmentedControl
      mode="radio"
      label="Show"
      items={FILTERS.map((item) => ({ ...item, count: counts[item.id] }))}
      selected={filter}
      onSelect={setFilter}
    />
  );
};

const without = <Id extends string>(items: readonly Segment<Id>[], id: Id) =>
  items.map((item) => (item.id === id ? { ...item, isDisabled: true } : item));

export const Disabled = () => {
  const [view, setView] = useState<View>("terminal");
  const [filter, setFilter] = useState<Filter>("all");
  return (
    <>
      <Case label="tabs, PRs disabled">
        <SegmentedControl
          mode="tabs"
          label="Agent"
          items={without(VIEWS, "prs")}
          selected={view}
          onSelect={setView}
        >
          <p>The {view} panel.</p>
        </SegmentedControl>
      </Case>
      <Case label="radio, Waiting disabled">
        <SegmentedControl
          mode="radio"
          label="Show"
          items={without(FILTERS, "waiting")}
          selected={filter}
          onSelect={setFilter}
        />
      </Case>
    </>
  );
};

/** The chosen segment turned disabled: drawn as no choice, and Tab still reaches the group. */
export const ChosenDisabled = () => {
  const [filter, setFilter] = useState<Filter>("waiting");
  return (
    <SegmentedControl
      mode="radio"
      label="Show"
      items={without(FILTERS, "waiting")}
      selected={filter}
      onSelect={setFilter}
    />
  );
};
