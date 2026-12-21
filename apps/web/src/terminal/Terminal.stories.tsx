import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useState } from "react";
import { Terminal } from "./Terminal.tsx";
import { StreamsContext } from "./streams.ts";
import { type Scene, fakeStreams } from "./terminal.fixture.ts";

export default { title: "Terminal", component: Terminal } satisfies StoryMeta;

const ESC = "\u001b";
const SCREEN = [
  `${ESC}[1m~/api${ESC}[0m on ${ESC}[35mmain${ESC}[0m`,
  "$ pnpm test",
  ` ${ESC}[32m✓${ESC}[0m routes ${ESC}[2m(12 tests)${ESC}[0m`,
  ` ${ESC}[31m✗${ESC}[0m session ${ESC}[2m(1 failed)${ESC}[0m`,
  "$ ",
].join("\r\n");

const headOf = (driven: ReactNode) => (
  <p
    style={{
      margin: 0,
      padding: "var(--space-12)",
      background: "var(--color-terminal-head)",
      color: "var(--color-terminal-text)",
      font: "var(--typography-body)",
    }}
  >
    api {driven}
  </p>
);

/** A terminal over a fake daemon in `scene`, under a head that says who drives. */
function Shown({
  scene,
  theme = "dark",
  kind = "shell",
}: {
  scene: Scene;
  theme?: TuiTheme;
  kind?: "agent" | "shell";
}) {
  const [streams] = useState(() => fakeStreams(scene));
  return (
    <StreamsContext value={streams}>
      <div style={{ display: "flex", height: "20rem" }}>
        <Terminal
          terminalId="term_story"
          generation={1}
          kind={kind}
          theme={theme}
          label="api shell"
          head={headOf}
        />
      </div>
    </StreamsContext>
  );
}

export const Driving = () => <Shown scene={{ screen: SCREEN }} />;

export const DrivingLight = () => <Shown scene={{ screen: SCREEN }} theme="light" />;

export const DrivenElsewhere = () => (
  <Shown
    scene={{
      // Its program asks for focus reports, which mustn't take the lease.
      screen: `${ESC}[?1004h${SCREEN}`,
      grid: { cols: 34, rows: 12 },
      drivenFrom: "Phone",
    }}
  />
);

export const Reconnecting = () => <Shown scene={{ screen: SCREEN, after: "lost" }} />;

export const Ended = () => <Shown scene={{ screen: SCREEN, after: { type: "closed" } }} />;

export const Refused = () => (
  <Shown
    scene={{
      screen: SCREEN,
      after: { type: "error", message: "that terminal is gone" },
    }}
  />
);

const PAGER = {
  screen: `${ESC}[?1049h${ESC}[Hline 1${ESC}[12;1H:`,
  grid: { cols: 34, rows: 12 },
  drivenFrom: "Phone",
};

export const ShellFullScreen = () => <Shown scene={PAGER} />;

export const AgentFullScreen = () => <Shown scene={PAGER} kind="agent" />;
