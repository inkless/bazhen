// Vitest globalSetup for the api and soak projects (docs/standards/testing.md).
// - They run only on a disposable host (./disposable-host.ts). That check comes before anything
//   else, and teardown does nothing unless setup got past it.
// - Every run gets a temporary BAZHEN_HOME, so no test touches the user's real data.
// - Every run gets its own tmux socket directory (TMUX_TMPDIR) and runs outside any tmux client
//   (TMUX unset), so a tmux command anything in a test runs lands on a throwaway server and can
//   never reach the user's sessions. That isolation comes next, before anything in setup that can
//   fail, because teardown runs even when setup failed. Teardown removes only the directory this
//   run made, never TMUX_TMPDIR or /tmp.
// - The run refuses to start when the machine is close to running out of PTYs: a leak there
//   starves every terminal on the machine, not just Bazhen's.

import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { requireDisposableHost } from "./disposable-host.ts";
import { requirePtyHeadroom } from "./ptys.ts";
import { installGitShim, reportGitShim } from "./git-shim-control.ts";

// Under /tmp, not os.tmpdir(): a Unix socket path must fit in about 104 bytes on macOS, and the
// per-user temp directory there is already over 50.
function privateTmuxDir(): string {
  return mkdtempSync("/tmp/bz-tmux-");
}

let home: string | undefined;
let tmuxDir: string | undefined;

export function setup(): void {
  requireDisposableHost();
  installGitShim();
  // Next, before anything that can fail: teardown runs even after a failed setup.
  tmuxDir = privateTmuxDir();
  process.env["TMUX_TMPDIR"] = tmuxDir;
  delete process.env["TMUX"];
  delete process.env["TMUX_PANE"];
  requirePtyHeadroom();
  home = mkdtempSync(join(tmpdir(), "bz-test-home-"));
  process.env["BAZHEN_HOME"] = home;
  process.env["BZ_TEST_RUN"] = `${process.pid}`;
}

export function teardown(): void {
  reportGitShim();
  if (home) rmSync(home, { recursive: true, force: true });
  home = undefined;
  if (tmuxDir) rmSync(tmuxDir, { recursive: true, force: true });
  tmuxDir = undefined;
}
