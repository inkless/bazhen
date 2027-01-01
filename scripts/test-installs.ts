// Which of the tests' files start an installed Bazhen that would look for a newer one. An install of a
// release's version asks GitHub, through the proxy its person's shell names, so whatever lays one out for a
// test names one there on which nothing listens.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

/** What names the file that makes a folder an install, lays one out, or is the app that brings one. */
const LAYS_OUT = /install\.json|lay_flat\(|\.AppImage|\.dmg|bazhen-versions\/current/;
/** The proxy, under a comment that says what for, as other things are kept from the network by it too. */
const KEPT_HOME = /for a newer one\.\n[^;]*HTTPS_PROXY[^;]*http:\/\/127\.0\.0\.1:9\b/;

/** Those that name one, and start none that would ask, each with why. */
const START_NONE: Readonly<Record<string, string>> = {
  "crates/bazhen-daemon-bin/tests/api/login_env.rs":
    "gives a daemon of a checkout what an AppImage has in its environment",
  "crates/bazhen-daemon-bin/tests/api/page/install.rs":
    "starts them on a home of Daemon::installed or installed_at, which name the proxy",
  "tests/desktop/setup.spec.ts":
    "its programs are stand-ins of its own, but for one that asks the login shell, puts itself in place " +
    "and starts none",
  "tests/packed/try-mac.ts": "starts it as the person of trial.ts, who has the proxy",
  "tests/packed/try.ts": "starts it as the person of trial.ts, who has the proxy",
  "tests/page/owned-by-root.sh": "its tests start the programs by Daemon::installed_at",
  "tests/signed/look.sh": "looks at the .dmg of stand-in.sh, and starts its one tiny program",
  "tests/signed/made-up.sh": "signs a finished .dmg, and starts nothing of it",
  "tests/signed/stand-in.sh": "its programs are tiny ones of its own",
  "tests/signed/try.sh": "signs the programs of stand-in.sh",
  "tests/signed/xcrun.sh": "stands in for Apple, and starts nothing of what it is sent",
};

export interface Installs {
  /** The files that start an install and keep its look on this computer. */
  readonly quiet: string[];
  /** Those that would have GitHub asked, and those of `START_NONE` that name no install any more. */
  readonly wrong: string[];
}

/** The files of the checkout at `root` that start an install for a test. */
export function installs(root: string): Installs {
  const listed = execFileSync(
    "git",
    [
      "ls-files",
      "--cached",
      "--others",
      "--exclude-standard",
      "tests",
      "crates/bazhen-daemon-bin/tests",
    ],
    { cwd: root, encoding: "utf8" },
  );
  const files = listed
    .split("\n")
    .filter((file) => file !== "" && existsSync(join(root, file)))
    .toSorted()
    .map((file) => ({ file, text: readFileSync(join(root, file), "utf8") }))
    .filter(({ text }) => LAYS_OUT.test(text));
  const named = (keptHome: boolean) =>
    files.filter(({ text }) => KEPT_HOME.test(text) === keptHome).map(({ file }) => file);
  const [quiet, others] = [named(true), named(false)];
  return {
    quiet,
    wrong: [
      ...others.filter((file) => !(file in START_NONE)),
      ...Object.keys(START_NONE).filter((file) => !others.includes(file)),
    ],
  };
}
