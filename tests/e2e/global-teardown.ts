import { rmSync } from "node:fs";
import { chosenRoot, tmuxDir } from "./env.ts";
import { homeOf, restartableHome, RUNTIMES } from "./daemons.ts";
import { onDisposableHost, teardown as endDaemons } from "./support/testkit.ts";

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
  // An agent's process may still be writing its state as its terminal goes down.
  if (root)
    attempt(() => rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }));
  if (errors.length > 0) throw new AggregateError(errors, "e2e teardown left something running");
}
