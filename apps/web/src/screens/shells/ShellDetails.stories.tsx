import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { CloseRefused } from "./CloseShell.tsx";
import { ShellDetails, type ShellDetailsProps } from "./ShellDetails.tsx";
import { NOW, shellDetails } from "./shells.fixture.ts";

export default { title: "Shell details", component: ShellDetails } satisfies StoryMeta;

/** Details at its panel's width; a close is refused for vim, unless vim is what was confirmed. */
const Shown = ({ over = {} }: { over?: Partial<ShellDetailsProps["shell"]> }) => (
  <div style={{ maxWidth: 340 }}>
    <ShellDetails
      shell={shellDetails(over)}
      now={NOW}
      onRename={() => Promise.resolve("The daemon refused this name.")}
      onClose={(confirmed) => Promise.resolve(confirmed === "vim" ? null : "vim")}
    />
  </div>
);

/** At its prompt, in the folder it was opened in. */
export const Idle = () => <Shown />;

/** A program running, in another folder than it was opened in. */
export const Busy = () => (
  <Shown
    over={{
      label: "larkspur · pnpm dev",
      program: "pnpm dev",
      currentCwd: "/home/dev/src/larkspur/packages/sync-core",
    }}
  />
);

/** Opened beside an agent. */
export const OfAnAgent = () => <Shown over={{ agent: { id: "agent_lark", label: "@lark-3" } }} />;

/** One that can be opened from a terminal window too. */
export const Attachable = () => (
  <FakeApp>
    <Shown
      over={{ attachCommand: "bazhen terminals attach term_0190000000007000800000000000000a" }}
    />
  </FakeApp>
);

/** Lost, so there is nothing to close: the strip over its terminal offers what can be done. */
export const Lost = () => <Shown over={{ state: "lost" }} />;

/** A close refused for a program whose name alone is wider than the panel. */
export const RefusedLong = () => (
  <div className="shell-details" style={{ maxWidth: 340 }}>
    <div className="shell-details-actions">
      <CloseRefused program="/opt/larkspur/bin/larkspur_sync_core_worker_with_incremental_snapshot_replay" />
    </div>
  </div>
);
