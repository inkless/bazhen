import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useEffect, useRef, useState } from "react";
import { NOW, ago } from "../shells/shells.fixture.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { ScreenLine } from "../../shell/ScreenLine.tsx";
import { AgentHead } from "./AgentHead.tsx";
import { AgentTabs } from "./AgentTabs.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { agentSummary } from "./agent.fixture.ts";
import { DockedRoom } from "./DockedRoom.tsx";
import type { DockedShell } from "./dock-shells.ts";
import { busyShell, dockedShell } from "./dock.fixture.ts";
import { type DockPosition, ShellDock } from "./ShellDock.tsx";
import { ShellsButton } from "./ShellsButton.tsx";

export default { title: "Shells dock", component: ShellDock } satisfies StoryMeta;

const nothing = () => undefined;
const SCREEN = "$ pnpm dev\r\n  ready in 312 ms\r\n";
const TERMINAL = { id: "term_agent", generation: 1 };

const PAIR = [busyShell("web", "pnpm dev", { label: "web · pnpm dev" }), dockedShell("tests")];

type RoomProps = {
  shells?: DockedShell[];
  position?: DockPosition;
  expanded?: boolean;
  theme?: TuiTheme;
  unlisted?: number;
  picked?: string;
  width?: number;
  height?: number;
};

/** An agent's page with its dock, whose controls work; a close is taken at once. */
function Room({
  shells = PAIR,
  position: at = "bottom",
  expanded: wide = false,
  theme = "dark",
  unlisted = 0,
  picked: first,
  width = 900,
  height = 480,
}: RoomProps) {
  const [streams] = useState(() => fakeStreams({ screen: SCREEN }));
  const [rows, setRows] = useState(() => shells.map((shell) => ({ ...shell, theme })));
  const [picked, setPicked] = useState(first ?? null);
  const [position, setPosition] = useState(at);
  const [expanded, setExpanded] = useState(wide);
  const [shown, setShown] = useState(true);
  const button = (
    <ShellsButton
      count={rows.length + unlisted}
      shown={shown}
      onToggle={() => setShown((on) => !on)}
    />
  );
  const dock = (
    <ShellDock
      shells={rows}
      unlisted={unlisted}
      picked={picked}
      onPick={setPicked}
      onOpen={nothing}
      onLeave={nothing}
      now={NOW}
      closedAt={new Map()}
      pending={new Set()}
      onOffer={nothing}
      onNew={nothing}
      opening={false}
      theme={theme}
      onClose={(shell) => {
        setRows((all) => all.filter(({ id }) => id !== shell.id));
        return Promise.resolve(null);
      }}
      position={position}
      onMove={() => setPosition((was) => (was === "right" ? "bottom" : "right"))}
      expanded={expanded}
      onExpand={() => setExpanded((was) => !was)}
      onHide={() => setShown(false)}
    />
  );
  return (
    <StreamsContext value={streams}>
      <div style={{ display: "flex", flexDirection: "column", maxWidth: width, height }}>
        <ScreenLine theme={theme}>
          <AgentHead agent={agentSummary()} action={button} />
        </ScreenLine>
        <div className="agent-room">
          <DockedRoom dock={shown ? dock : null} position={position} expanded={expanded}>
            <AgentWell agent={agentSummary()} theme={theme} terminal={TERMINAL} drivenAt={null} />
          </DockedRoom>
        </div>
      </div>
    </StreamsContext>
  );
}

/** Under the terminal, one shell busy and one at its prompt. */
export const Bottom = () => <Room />;

/** The same in the light terminal theme. */
export const Light = () => <Room theme="light" />;

/** Beside the terminal. */
export const Right = () => <Room position="right" />;

/** Given two thirds of the height. */
export const Expanded = () => <Room expanded />;

/** Set to the right, in a centre too narrow for it: it stays under, and offers no move. */
export const TooNarrowForRight = () => <Room position="right" width={560} />;

/** With no shells yet. */
export const Empty = () => <Room shells={[]} />;

/** Names that are long, or the same, and more shells than are listed. */
export const Names = () => (
  <Room
    shells={[
      dockedShell("a", { label: "lark" }),
      dockedShell("b", { label: "lark" }),
      busyShell("c", "vitest", { label: "conflicts-resolve-without-a-reload · vitest --watch" }),
    ]}
    unlisted={4}
  />
);

/** Asking whether to end what runs in the shell whose × was clicked. */
export const Asking = () => {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Tabs are drawn a moment after what holds them.
    const soon = setTimeout(() => {
      box.current?.querySelector<HTMLElement>(".tab-close")?.click();
    });
    return () => clearTimeout(soon);
  }, []);
  return (
    <div ref={box}>
      <Room />
    </div>
  );
};

const WRONG: DockedShell[] = [
  dockedShell("starting", { state: "creating", started: false, creatingSince: ago(2) }),
  dockedShell("slow", {
    state: "creating",
    started: false,
    creatingSince: ago(48),
    givesUpAt: ago(-72),
  }),
  dockedShell("failed", {
    state: "failed",
    started: false,
    failure: { reason: "daemon_restart" },
  }),
  dockedShell("lost", { state: "lost" }),
];

/** Each way a shell can be without a terminal, picked in turn. */
export const WithoutTerminal = () => (
  <>
    {WRONG.map(({ id }) => (
      <Room key={id} shells={WRONG} picked={id} height={360} />
    ))}
  </>
);

/** As many shells as are listed, at a phone's width. */
export const Crowded = () => (
  <Room
    width={390}
    picked="shell-12"
    shells={Array.from({ length: 19 }, (_, i) => dockedShell(`shell-${i + 1}`))}
  />
);

type PhoneProps = { theme?: TuiTheme; shells?: DockedShell[]; picked?: string };

function Phone({ theme = "dark", shells = PAIR, picked: first }: PhoneProps) {
  const [streams] = useState(() => fakeStreams({ screen: SCREEN }));
  const [picked, setPicked] = useState<string | null>(first ?? null);
  const agent = agentSummary();
  return (
    <StreamsContext value={streams}>
      <div style={{ display: "flex", maxWidth: 390, height: 480 }}>
        <AgentTabs
          agent={agent}
          theme={theme}
          shells={shells.map((shell) => ({ ...shell, theme }))}
          unlisted={0}
          picked={picked}
          onPick={setPicked}
          onOpen={nothing}
          onClose={async () => null}
          onLeave={nothing}
          now={NOW}
          closedAt={new Map()}
          pending={new Set()}
          onOffer={nothing}
          onNew={nothing}
          opening={false}
          terminal={<AgentWell agent={agent} theme={theme} terminal={TERMINAL} />}
          isOnlyLine
        />
      </div>
    </StreamsContext>
  );
}

/** On a phone: the agent and its shells as tabs. */
export const PhoneTabs = () => <Phone />;

/** The same in the light terminal theme. */
export const PhoneTabsLight = () => <Phone theme="light" />;

/** On a phone, with a lost shell picked rather than the agent. */
export const PhoneTabsLost = () => (
  <Phone theme="light" picked="lost" shells={[...PAIR, dockedShell("lost", { state: "lost" })]} />
);
