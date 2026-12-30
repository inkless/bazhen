import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { DesktopComputer } from "../../host/desktop-bridge.ts";
import { useState } from "react";
import { desktopComputer, desktopComputers, fakeBridge } from "../../host/app-computers.fixture.ts";
import { appComputers } from "../../host/app-computers.ts";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import type { Host } from "../../host/host.ts";
import {
  byItself,
  computerRow,
  computersBody,
  heldRow,
  turnedAwayRow,
} from "../../subjects/computers.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { OtherComputers } from "./OtherComputers.tsx";

export default {
  title: "OtherComputers",
  component: OtherComputers,
  overlay: true,
} satisfies StoryMeta;

const LISTED: readonly DesktopComputer[] = [
  desktopComputer("mac", { name: "Mac", destination: "mac" }),
  desktopComputer("nas", {
    name: "The build machine in the basement, the one with the two screens",
    destination: "ssh://someone@build-machine-in-the-basement.internal.example.com:2222",
    isAway: true,
  }),
  desktopComputer("box", { name: "dev box", destination: "me@my-dev-box" }),
];

const REFUSED =
  "Nothing was changed, and the old address is kept. ssh: connect to host my-dev-box port 22: " +
  "Connection refused. Try again once that computer is on, or remove it and add it again.";

interface OverProps {
  /** What the app has; none in a browser. */
  readonly others?: readonly DesktopComputer[];
  readonly body?: ReturnType<typeof computersBody>;
}

/** The section at the width Settings gives it, in a desktop app that adds and changes nothing. */
function Over({ others, body = computersBody([]) }: OverProps) {
  const [{ Provide }] = useState(() => fakeSubjects(undefined, () => ({ body })));
  const [host] = useState<Host>(() => {
    if (others === undefined) return fakeHost("granted", "browser").host;
    const { bridge } = fakeBridge(desktopComputers(...others), () => ({
      kind: "refused",
      why: REFUSED,
    }));
    return { ...fakeHost("granted", "desktop").host, computers: appComputers(bridge) };
  });
  return (
    <HostContext value={host}>
      <Provide>
        <Overlaid>
          <ShownOnce selector=".settings-part">
            <div className="settings-body">
              <OtherComputers />
            </div>
          </ShownOnce>
        </Overlaid>
      </Provide>
    </HostContext>
  );
}

/** None added yet. */
export const InTheDesktopApp = () => <Over others={[]} />;

/** Three, one of them away, with a name and an address too long for their line. */
export const Listed = () => <Over others={LISTED} />;

/** The arrows, and for a mouse the handle, on all but this computer. */
export const Reordering = () => (
  <Pressed names={["Reorder"]}>
    <Over others={LISTED} />
  </Pressed>
);

/** The window to add one. */
export const Adding = () => (
  <Pressed names={["Add a computer"]}>
    <Over others={LISTED} />
  </Pressed>
);

/** A change that ssh didn't get through with. */
export const EditRefused = () => (
  <Pressed names={["Edit dev box", "Save"]} until="[role=alert]">
    <Over others={LISTED} />
  </Pressed>
);

/** The window that names this computer, which goes by its host's name. */
export const Naming = () => (
  <Pressed names={["Edit studio-pc"]}>
    <Over others={LISTED} body={computersBody([], [], { name: null, host: "studio-pc" })} />
  </Pressed>
);

/** What a removal asks first. */
export const Removing = () => (
  <Pressed names={["Edit dev box", "Remove computer…"]}>
    <Over others={LISTED} />
  </Pressed>
);

const MAC = desktopComputer(wireId("host", 1), { name: "Mac", destination: "my-mac" });
const box = (n: number, name: string, more: Partial<DesktopComputer> = {}) =>
  desktopComputer(wireId("host", n), { name, destination: `my-${name}`, ...more });

/** One with messages on, one off, one asleep, and one that was turned on from its own side. */
export const Messages = () => (
  <Over
    others={[MAC, box(4, "dev box", { destination: "me@my-dev-box" }), box(5, "studio")]}
    body={computersBody([
      computerRow(),
      heldRow("unreachable", { id: wireId("host", 5), name: "studio", waiting: 2 }),
      byItself(),
    ])}
  />
);

/** What only the person can mend, and one whose ssh the app has otherwise. */
export const NeedsYou = () => (
  <Over
    others={[MAC, box(4, "devbox"), box(5, "studio"), box(6, "mini", { destination: "mini-new" })]}
    body={computersBody(
      [
        heldRow("not_let_in", { waiting: 1, said: "ada@mac: Permission denied (publickey)." }),
        heldRow("host_unknown", {
          id: wireId("host", 4),
          name: "devbox",
          said: "Host key verification failed.",
        }),
        heldRow("another_computer", { id: wireId("host", 5), name: "studio" }),
        computerRow({ id: wireId("host", 6), name: "mini", called: "mini-2" }),
      ],
      [turnedAwayRow()],
    )}
  />
);

/** In a browser or on a phone, which show those with messages on. */
export const Browser = () => (
  <Over body={computersBody([computerRow(), byItself({ state: "away" })])} />
);

/** In a browser, with messages on with none. */
export const BrowserAlone = () => <Over />;

/** On a device that may only look. */
export const NotPaired = () => (
  <Over body={computersBody([heldRow("not_running")], [], { mayAct: false })} />
);
