import type { PresetDefinition } from "@bazhen/protocol/web";
import { type ReactNode, useState } from "react";
import { HostContext } from "../host/hooks.ts";
import { fakeHost } from "../host/host.fixture.ts";
import type { Host, NotifyPermission } from "../host/host.ts";
import { ToastsProvider } from "../shell/toasts.tsx";
import type { Unpaired } from "../subjects/connection.ts";
import { type Serve, fakeSubjects } from "../subjects/subjects.fixture.ts";

export interface FakeAppProps {
  /** How each view opened is answered; without it every view stays loading. */
  readonly serve?: Serve;
  /** What each action is answered with, by its path; a promise that never settles keeps it in flight. */
  readonly answer?: (path: string) => unknown;
  /** The presets read already; null for none read yet. */
  readonly presets?: readonly PresetDefinition[] | null;
  /** What the person has let the browser notify. */
  readonly permission?: NotifyPermission;
  /** What the page is in; a browser unless given. */
  readonly where?: Host["platform"]["host"];
  /** Why the daemon refuses this browser; it is let in unless given. */
  readonly unpaired?: Unpaired;
  readonly children: ReactNode;
}

/**
 * The app a story draws a screen in: its subjects over a client with no daemon, which answers as
 * `serve` and `answer` say, a host with no browser behind it, and the shell's toasts. Each is made once per mount.
 */
export function FakeApp({
  serve,
  answer,
  presets,
  permission,
  where,
  unpaired,
  children,
}: FakeAppProps) {
  const [app] = useState(() => {
    const subjects = fakeSubjects(answer, serve, true, presets);
    if (unpaired !== undefined) subjects.unpair(unpaired);
    return { host: fakeHost(permission, where).host, subjects };
  });
  const { Provide } = app.subjects;
  return (
    <HostContext value={app.host}>
      <Provide>
        <ToastsProvider>{children}</ToastsProvider>
      </Provide>
    </HostContext>
  );
}
