import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useState } from "react";
import { desktopComputers, fakeBridge } from "../host/app-computers.fixture.ts";
import { appComputers } from "../host/app-computers.ts";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import type { ThisBazhen, Update } from "../subjects/updates.ts";
import { thisBazhen, update, updatesBody } from "../subjects/updates.fixture.ts";
import { ConnectionBanner } from "./Connection.tsx";
import { ToastsProvider } from "./toasts.tsx";

export default { title: "Banner", component: ConnectionBanner } satisfies StoryMeta;

const nothing = () => undefined;
const DUE = { isDue: true, reload: nothing, close: nothing };
const NOT_DUE = { ...DUE, isDue: false };

/** A centre's head, with a line of its screen under the banner. */
const Head = ({ children }: { children: ReactNode }) => (
  <div>
    {children}
    <p style={{ margin: "var(--space-12)" }}>The screen under it.</p>
  </div>
);

const Up = fakeSubjects().Provide;
const cut = fakeSubjects();
cut.down();
const Cut = cut.Provide;
const other = fakeSubjects();
other.anotherBuild(true);
const Other = other.Provide;

/** The page can't reach Bazhen. */
export const CantReach = () => (
  <Cut>
    <Head>
      <ConnectionBanner renewal={DUE} />
    </Head>
  </Cut>
);

/** Bazhen is back and serves a newer page: as high as the one before it. */
export const Updated = () => (
  <Up>
    <Head>
      <ConnectionBanner renewal={DUE} />
    </Head>
  </Up>
);

/** The newer page's daemon speaks another protocol, so this page's terminals have stopped. */
export const TerminalsStopped = () => (
  <Other>
    <Head>
      <ConnectionBanner renewal={DUE} />
    </Head>
  </Other>
);

/** The banner over a daemon that knows of `newer`, in the desktop app where it says what `runs`. */
function Newer({ newer, runs = null }: { newer: Update | null; runs?: ThisBazhen | null }) {
  const [{ host, Provide }] = useState(() => ({
    host: {
      ...fakeHost().host,
      computers: runs && appComputers(fakeBridge(desktopComputers()).bridge),
    },
    Provide: fakeSubjects(undefined, () => ({ body: updatesBody(newer, "on", runs) })).Provide,
  }));
  return (
    <ShownOnce selector="button">
      <HostContext value={host}>
        <Provide>
          <ToastsProvider>
            <Head>
              <ConnectionBanner renewal={NOT_DUE} />
            </Head>
          </ToastsProvider>
        </Provide>
      </HostContext>
    </ShownOnce>
  );
}

/** A newer Bazhen is here, and Homebrew's command gets it, which a phone has in What's new alone. */
export const NewVersion = () => <Newer newer={update()} />;

/** The same where no command updates: installed by the app, from an archive or nobody knows how. */
export const NewVersionAlone = () => <Newer newer={update({ command: null })} />;

/** The longest version, and the longest command. */
export const NewVersionLongest = () => (
  <Newer newer={update({ version: "0.10.12-beta.10", command: "npm install -g bazhen@latest" })} />
);

/** The desktop app is older than the Bazhen it shows, as after each update of that. */
export const OlderApp = () => <Newer newer={null} runs={thisBazhen({ version: "0.3.0" })} />;
