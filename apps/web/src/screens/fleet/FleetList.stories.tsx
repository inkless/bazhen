import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { RailLists } from "../../shell/RailLists.tsx";
import { LEAD, roleDefinition } from "../../subjects/roles.fixture.ts";
import { NOW, fleetLine } from "./fleet.fixture.ts";
import { FleetList } from "./FleetList.tsx";

export default { title: "Fleet list", component: FleetList } satisfies StoryMeta;

const AGENTS = ["lark-1", "lark-2", "lark-3"].map((id) => fleetLine(id));
const TITLES: ReadonlyMap<string, string> = new Map();
const ROLES = new Map([LEAD, roleDefinition("worker")].map((role) => [role.key, role]));
const nothing = () => undefined;
const ENDED = { count: 0, asked: 0, lines: [], loading: false, problem: null, onToggle: nothing };

const List = ({ agents = AGENTS }: { agents?: typeof AGENTS }) => (
  <FleetList
    project="lark"
    agents={agents}
    read={agents.length}
    liveCount={agents.length}
    ended={ENDED}
    titles={TITLES}
    roles={ROLES}
    now={NOW}
    current="lark-2"
    onOpen={nothing}
    onRename={() => Promise.resolve(null)}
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

/** F2 on the open agent's line: its name is changed in the line's place. */
export const Renaming = () => (
  <ShownOnce selector="form">
    <Rail drive={pressF2}>
      <List />
    </Rail>
  </ShownOnce>
);
