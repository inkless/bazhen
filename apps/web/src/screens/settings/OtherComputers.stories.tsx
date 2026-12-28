import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { HostContext } from "../../host/hooks.ts";
import { fakeHost } from "../../host/host.fixture.ts";
import type { Host } from "../../host/host.ts";
import { OtherComputers } from "./OtherComputers.tsx";

export default { title: "OtherComputers", component: OtherComputers } satisfies StoryMeta;

/** The section at the width Settings gives it, in the desktop app, which alone has it. */
export const InTheDesktopApp = () => {
  const [host] = useState<Host>(() => ({
    ...fakeHost().host,
    capabilities: new Set(["addComputer", "manageComputers"]),
  }));
  return (
    <HostContext value={host}>
      <ShownOnce selector=".other-computers">
        <div className="settings-body">
          <OtherComputers />
        </div>
      </ShownOnce>
    </HostContext>
  );
};
