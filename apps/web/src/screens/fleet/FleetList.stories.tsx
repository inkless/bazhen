import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { RailLists } from "../../shell/RailLists.tsx";
import { LEAD, presetDefinition } from "../../subjects/presets.fixture.ts";
import { NOW, ago, fleetLine } from "./fleet.fixture.ts";
import { FleetList, type Unpinned } from "./FleetList.tsx";

export default { title: "Fleet list", component: FleetList } satisfies StoryMeta;

const AGENTS = ["lark-1", "lark-2", "lark-3"].map((id) => fleetLine(id));
const PRESETS = new Map([LEAD, presetDefinition("worker")].map((preset) => [preset.key, preset]));
const nothing = () => undefined;

const List = ({
  agents = AGENTS,
  onUnpin = nothing,
}: {
  agents?: typeof AGENTS;
  onUnpin?: (agent: Unpinned) => void;
}) => (
  <FleetList
    project="lark"
    agents={agents}
    read={agents.length}
    liveCount={agents.length}
    presets={PRESETS}
    now={NOW}
    current="lark-2"
    onOpen={nothing}
    onRename={() => Promise.resolve(null)}
    onUnpin={onUnpin}
  />
);

/** The rail at its width, which `drive` is handed once drawn. */
function Rail({ drive, children }: { drive: (box: HTMLElement) => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (box.current !== null) drive(box.current);
  }, [drive]);
  return (
    <div
      ref={box}
      style={{ maxWidth: 340, padding: "var(--space-8)", background: "var(--color-surface-rail)" }}
    >
      {children}
    </div>
  );
}

const pointAt = (box: HTMLElement) =>
  box.firstElementChild?.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));

const pressF2 = (box: HTMLElement) =>
  box
    .querySelector('.agent-line-open[tabindex="0"]')
    ?.dispatchEvent(new KeyboardEvent("keydown", { key: "F2", bubbles: true }));

/** An agent moved up while a pointer is over the rail: the order waits behind Re-sort. */
export const Held = () => {
  const [agents, setAgents] = useState(AGENTS);
  const [drive] = useState(() => (box: HTMLElement) => {
    pointAt(box);
    setTimeout(() => setAgents(AGENTS.toReversed().slice(0, 2)), 50);
  });
  return (
    <ShownOnce selector=".fleet-list-head .button">
      <Rail drive={drive}>
        <RailLists>
          <List agents={agents} />
        </RailLists>
      </Rail>
    </ShownOnce>
  );
};

const PINNED = [
  fleetLine("lark-lead", { labels: { preset: "lead" }, pinned: true }),
  fleetLine("lark-2", { pinned: true }),
  fleetLine("lark-3"),
];

/** Two pinned, the second the open one: with a mouse each pin is a button, and its line moves down. */
export const Pinned = () => {
  const [agents, setAgents] = useState(PINNED);
  const unpin = ({ id }: Unpinned) =>
    setAgents((all) =>
      all
        .map((agent) => (agent.id === id ? { ...agent, pinned: false } : agent))
        .toSorted((a, b) => Number(b.pinned) - Number(a.pinned)),
    );
  return (
    <Rail drive={nothing}>
      <RailLists>
        <List agents={agents} onUnpin={unpin} />
      </RailLists>
    </Rail>
  );
};

/** F2 on the open agent's line: its name is changed in the line's place. */
export const Renaming = () => (
  <ShownOnce selector="form">
    <Rail drive={pressF2}>
      <List />
    </Rail>
  </ShownOnce>
);

type Left = NonNullable<ReturnType<typeof fleetLine>["background"]>;

/** An idle agent that left something running, or waits for a job. */
const idle = (id: string, left: Partial<Left>, over: Parameters<typeof fleetLine>[1] = {}) =>
  fleetLine(id, {
    activity: "idle",
    headline: { text: "The suite runs in a container; I read its result next.", at: ago(720) },
    stateChangedAt: ago(720),
    background: { running: 0, kind: null, jobs: 0, nextJobAt: null, ...left },
    ...over,
  });

const LEFT = [
  idle(
    "lark-lead",
    { jobs: 1, nextJobAt: ago(-900) },
    { labels: { preset: "lead" }, pinned: true },
  ),
  idle("lark-2", { running: 1, kind: "shell" }),
  idle("lark-3", { running: 3, jobs: 1 }, { contextUsedPercent: 82, pinned: true }),
  idle("lark-4", { jobs: 2, nextJobAt: ago(-86_400) }),
  idle("the-longest-name-an-agent-was-ever-given", { running: 2, kind: "monitor" }),
  idle("lark-6", { running: 1, kind: "shell" }, { remote: true, model: "some-model" }),
  idle(
    "lark-7",
    { running: 1, kind: "shell" },
    { model: "bedrock/anthropic.claude-opus-5-6-v1:0" },
  ),
  fleetLine("lark-8", { background: { running: 2, kind: "shell", jobs: 1, nextJobAt: ago(-900) } }),
  fleetLine("lark-9"),
];

/** What each agent left running, idle or at work, or when an idle one's next job is due. */
export const InTheBackground = () => (
  <Rail drive={nothing}>
    <List agents={LEFT} />
  </Rail>
);
