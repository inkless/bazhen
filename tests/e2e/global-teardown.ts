import { chmodSync, existsSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { chosenRoot, tmuxDir } from "./env.ts";
import { homeOf, restartableHome, RUNTIMES } from "./daemons.ts";
import { onDisposableHost, teardown as endDaemons } from "./support/testkit.ts";

/** Makes `folder` and those in it writable: a confirmed plugin's copy isn't, so it can't be removed. */
function open(folder: string): void {
  chmodSync(folder, 0o700);
  for (const entry of readdirSync(folder, { withFileTypes: true }))
    if (entry.isDirectory()) open(join(folder, entry.name));
}

// Ends what each daemon started, then removes the run's directory. Playwright stops its web servers
// only after this, and holders outlive their daemon by design. Each step runs whatever an
// earlier one threw, so one refusal can't leave the rest running; the errors are thrown at the end.
export default function teardown(): void {
  // The config refused to start the run, so nothing here is this run's.
  if (!onDisposableHost()) return;
  const errors: unknown[] = [];
  const attempt = (step: () => unknown) => {
    try {
      step();
    } catch (error) {
      errors.push(error);
    }
  };
  const root = chosenRoot();
  if (root) attempt(() => endDaemons([...RUNTIMES.map(homeOf), restartableHome()]));
  const tmux = tmuxDir();
  if (tmux) attempt(() => rmSync(tmux, { recursive: true, force: true }));
  const copies = root ? join(restartableHome(), "data/plugins") : "";
  if (existsSync(copies)) attempt(() => open(copies));
  // An agent's process may still be writing its state as its terminal goes down.
  if (root)
    attempt(() => rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }));
  if (errors.length > 0) throw new AggregateError(errors, "e2e teardown left something running");
}
