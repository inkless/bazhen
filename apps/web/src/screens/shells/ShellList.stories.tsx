import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ShellLineRow } from "./folders.ts";
import { ShellList } from "./ShellList.tsx";
import { NOW, ago, foldersOf, shellRow } from "./shells.fixture.ts";

export default { title: "Shell list", component: ShellList } satisfies StoryMeta;

const nothing = () => undefined;

/** The list at the rail's width, on its surface. */
function Rail({ shells, shellCount }: { shells: ShellLineRow[]; shellCount?: number }) {
  return (
    <div
      style={{ maxWidth: 340, padding: "var(--space-8)", background: "var(--color-surface-rail)" }}
    >
      <ShellList
        folders={foldersOf(shells)}
        shells={shells}
        shellCount={shellCount ?? shells.length}
        now={NOW}
        onOffer={nothing}
        place="/home/dev/src/larkspur"
        places={[]}
        onNew={nothing}
        onNewAt={nothing}
        onNewBeside={nothing}
        onShowMore={nothing}
      />
    </div>
  );
}

const DEV = shellRow("dev", { label: "larkspur · pnpm dev", busy: true, openedAt: ago(10_800) });

/** Two folders: one with a program running and a named shell, one at its prompt. */
export const Folders = () => (
  <Rail
    shells={[
      DEV,
      shellRow("log", { label: "sync log · tail", busy: true }),
      shellRow("home", { label: "dev", cwd: "/home/dev", openedAt: ago(172_800) }),
    ]}
  />
);

/** No standalone shell open. */
export const Empty = () => <Rail shells={[]} />;

/** Every state around running, with what each offers. */
export const Lifecycle = () => (
  <Rail
    shells={[
      shellRow("starting", {
        state: "creating",
        started: false,
        openedAt: ago(2),
        creatingSince: ago(2),
      }),
      shellRow("stuck", {
        state: "creating",
        started: false,
        openedAt: ago(48),
        creatingSince: ago(48),
      }),
      shellRow("old-holder", { needsRestart: true }),
      shellRow("unread", { state: "unknown" }),
      shellRow("closing", { state: "closing" }),
      shellRow("given-up", { state: "closing", started: false, givenUp: true }),
      shellRow("hung", { state: "closing", started: false }),
      shellRow("failed", { state: "failed", started: false }),
      shellRow("lost", { state: "lost" }),
      shellRow("lost-with-command", { state: "lost", retypeable: true }),
    ]}
  />
);

/** A label and a folder too long for the rail. */
export const LongNames = () => (
  <Rail
    shells={[
      shellRow("long", {
        label: "watching the staging deploy's logs for the sync regression · journalctl",
        busy: true,
        cwd: "/home/dev/src/larkspur/.worktrees/conflicts-resolve-without-a-reload/packages/sync-core",
      }),
    ]}
  />
);

/** More shells open than the view shows. */
export const MoreThanShown = () => <Rail shells={[DEV]} shellCount={130} />;
