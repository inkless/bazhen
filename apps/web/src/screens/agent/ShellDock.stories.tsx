import type { TuiTheme } from "@bazhen/protocol/web";
import { ResizeEdge } from "@bazhen/web-ui/ResizeEdge.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { NOW, ago } from "../shells/shells.fixture.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { ScreenLine } from "../../shell/ScreenLine.tsx";
import type { Place } from "../../subjects/panels.ts";
import "../../shell/panel-room.css";
import { AgentHead } from "./AgentHead.tsx";
import { AgentTabs } from "./AgentTabs.tsx";
import { AgentWell } from "./AgentWell.tsx";
import { agentSummary } from "./agent.fixture.ts";
import type { DockedShell } from "./dock-shells.ts";
import { busyShell, dockedShell } from "./dock.fixture.ts";
import { ShellDock } from "./ShellDock.tsx";
import { ShellsButton } from "./ShellsButton.tsx";

export default { title: "Shells dock", component: ShellDock } satisfies StoryMeta;

const nothing = () => undefined;
const SCREEN = "$ pnpm dev\r\n  ready in 312 ms\r\n";
const TERMINAL = { id: "term_agent", generation: 1 };

const PAIR = [busyShell("web", "pnpm dev", { label: "web · pnpm dev" }), dockedShell("tests")];

type RoomProps = {
  shells?: DockedShell[];
  place?: Place;
  isFull?: boolean;
  hasRoom?: boolean;
  theme?: TuiTheme;
  unlisted?: number;
  picked?: string;
  width?: number;
  height?: number;
};

/** An agent's page with its dock, whose controls work; a close is taken at once. */
function Room({
  shells = PAIR,
  place: at = "bottom",
  isFull: isWhole = false,
  hasRoom = true,
  theme = "dark",
  unlisted = 0,
  picked: first,
  width = 900,
  height = 480,
}: RoomProps) {
  const [streams] = useState(() => fakeStreams({ screen: SCREEN }));
  const [rows, setRows] = useState(() => shells.map((shell) => ({ ...shell, theme })));
  const [picked, setPicked] = useState(first ?? null);
  const [place, setPlace] = useState(at);
  const [isFull, setFull] = useState(isWhole);
  const [size, setSize] = useState<number | null>(null);
  const move = () => {
    setPlace(place === "right" ? "bottom" : "right");
    setSize(null);
    setFull(false);
  };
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
      place={place}
      onMove={hasRoom ? move : undefined}
      isFull={isFull}
      hasRoom={hasRoom}
      onResize={hasRoom ? () => setFull(!isFull) : undefined}
      edge={
        !isFull && (
          <ResizeEdge
            label="Size of Shells"
            side={place === "right" ? "start" : "top"}
            size={size ?? (place === "right" ? width * 0.42 : height * 0.38)}
            least={place === "right" ? 320 : 170}
            most={place === "right" ? width - 380 : height - 200}
            onResize={setSize}
            onReset={() => setSize(null)}
          />
        )
      }
      onHide={() => setShown(false)}
    />
  );
  const sizes: CSSProperties & Record<`--${string}`, string> = {
    "--panel-width": size === null ? "42%" : `${size}px`,
    "--panel-height": size === null ? "38%" : `${size}px`,
    "--least-terminal": "0px",
  };
  return (
    <StreamsContext value={streams}>
      <div style={{ display: "flex", flexDirection: "column", maxWidth: width, height }}>
        <ScreenLine theme={theme}>
          <AgentHead agent={agentSummary()} action={button} />
        </ScreenLine>
        <div className="bz-shell-under-line" style={sizes}>
          <div className="bz-shell-screen">
            <div className="agent-room">
              <div className="docked-room-main">
                <AgentWell
                  agent={agentSummary()}
                  theme={theme}
                  terminal={TERMINAL}
                  drivenAt={null}
                />
              </div>
              {shown && dock}
            </div>
          </div>
        </div>
      </div>
    </StreamsContext>
  );
}

/** Under the terminal, one shell busy and one at its prompt. */
export const Bottom = () => <Room />;

/** The same in the light terminal theme. */
export const Light = () => <Room theme="light" />;

/** At the right of the terminal. */
export const Right = () => <Room place="right" />;

/** With the whole room, over the terminal. */
export const FullSize = () => <Room isFull />;

/** With no room beside the terminal: over it, with no other size or place. */
export const NoRoom = () => <Room isFull hasRoom={false} width={560} />;

/** In a narrow room, where the button for another shell has its sign alone. */
export const Narrow = () => <Room width={448} />;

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
