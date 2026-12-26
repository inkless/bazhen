import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { RailShells } from "./RailShells.tsx";
import { NOW, ago, shellsBody, wireId, wireShell } from "./shells.fixture.ts";

export default { title: "Rail shells", component: RailShells } satisfies StoryMeta;

/** The rail's shells at its width, over a daemon that answers as `serve` says. */
const Rail = ({ serve }: { serve?: Serve }) => (
  <FakeApp {...(serve === undefined ? {} : { serve })}>
    <ProjectsProvider>
      <div
        style={{
          maxWidth: 340,
          padding: "var(--space-8)",
          background: "var(--color-surface-rail)",
        }}
      >
        <RailShells now={NOW} />
      </div>
    </ProjectsProvider>
  </FakeApp>
);

const ROWS = [
  wireShell(1, { label: "larkspur · pnpm dev", busy: true, openedAt: ago(10_800) }),
  wireShell(2, { label: "sync log", state: "lost", retypeable: true }),
  wireShell(3, { label: "lark-3", linkedAgentId: wireId("agent", 1) }),
  wireShell(4, { label: "dev", cwd: "/home/dev", state: "failed", started: false }),
];

/** What the daemon lists: a busy shell, a lost one, one that failed to start, and an agent's, left out. */
export const Listed = () => (
  <Rail serve={({ view }) => (view === "shells" ? { body: shellsBody(ROWS) } : undefined)} />
);

/** Before the daemon has answered. */
export const Loading = () => <Rail />;
