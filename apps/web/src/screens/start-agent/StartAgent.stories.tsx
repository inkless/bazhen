import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { shellsBody, wireShell } from "../shells/shells.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

export default {
  title: "Start an agent",
  component: StartAgent,
  overlay: true,
} satisfies StoryMeta;

/** As it opens: Start waits for a directory. */
export const Empty = () => (
  <FakeApp>
    <Overlaid>
      <StartAgent isOpen onOpenChange={() => undefined} onStarted={() => undefined} />
    </Overlaid>
  </FakeApp>
);

const SHELLS = shellsBody([
  wireShell(1, { cwd: "/home/ana/src/lark" }),
  wireShell(2, { cwd: "/home/ana/src/lark/packages/protocol/src/generated" }),
]);

/** With shells open, whose folders it offers under Directory. */
export const Recent = () => (
  <FakeApp serve={({ view }) => (view === "shells" ? { body: SHELLS } : undefined)}>
    <Overlaid>
      <StartAgent isOpen onOpenChange={() => undefined} onStarted={() => undefined} />
    </Overlaid>
  </FakeApp>
);
