import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import type { OpenShell } from "./notice.ts";
import { ShellScreen } from "./ShellScreen.tsx";
import { NOW, ago, openShell } from "./shells.fixture.ts";

export default { title: "Open shell", component: ShellScreen } satisfies StoryMeta;

const nothing = () => undefined;
const SCREEN = "$ pnpm dev\r\n  ready in 312 ms\r\n";

/** Each of `shells` in a room of its own height, in the terminal set `theme`. */
function Shown({
  shells,
  theme = "dark",
  height,
}: {
  shells: Partial<OpenShell>[];
  theme?: TuiTheme;
  height: string;
}) {
  const [streams] = useState(() => fakeStreams({ screen: SCREEN }));
  return (
    <StreamsContext value={streams}>
      {shells.map((over, i) => (
        <div key={i} style={{ display: "flex", height, marginBlockEnd: "var(--space-12)" }}>
          <ShellScreen shell={openShell({ theme, ...over })} now={NOW} onOffer={nothing} />
        </div>
      ))}
    </StreamsContext>
  );
}

const STRIPS: Partial<OpenShell>[] = [
  { state: "creating", started: false, creatingSince: ago(2) },
  {
    state: "creating",
    started: false,
    creatingSince: ago(48),
    givesUpAt: ago(-72),
  },
  { state: "closing", started: false, givenUp: true },
  { state: "closing", started: false },
  { state: "failed", started: false, failure: { reason: "daemon_restart" } },
  { state: "lost" },
  { state: "lost", retypeable: true },
  { needsRestart: { holderPid: 4312, served: false }, openedAt: "2026-12-03T04:05:06Z" },
  { needsRestart: { holderPid: null, served: false } },
  { state: "closing" },
];

/** A program running, with its terminal. */
export const Running = () => (
  <Shown shells={[{ label: "larkspur · pnpm dev", busy: true }]} height="20rem" />
);

/** Every notice of a shell with no terminal to show, over a dark terminal. */
export const NoticesDark = () => <Shown shells={STRIPS} height="15rem" />;

/** The same over a light terminal. */
export const NoticesLight = () => <Shown shells={STRIPS} theme="light" height="15rem" />;

/** On an older holder Bazhen still serves: the notice, with the terminal under it. */
export const NeedsRestartServed = () => (
  <Shown shells={[{ needsRestart: { holderPid: 4312, served: true } }]} height="20rem" />
);

/** One Bazhen can't tell the state of, whose terminal it still tries to show. */
export const Unread = () => <Shown shells={[{ state: "unknown" }]} height="20rem" />;

/** An address of a shell that is closed, or was never there. */
export const Closed = () => <ShellScreen shell={null} now={NOW} onOffer={nothing} />;
