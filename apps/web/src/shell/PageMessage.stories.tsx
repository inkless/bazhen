import { Button } from "@bazhen/web-ui/Button.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { FrameContext } from "./frame.ts";
import { FleetWay, PageMessage, WayOut } from "./PageMessage.tsx";

export default { title: "Page message", component: PageMessage } satisfies StoryMeta;

/** A page's centre. */
const Region = ({ children }: { children: ReactNode }) => (
  <div style={{ display: "flex", flexDirection: "column", blockSize: 480 }}>{children}</div>
);

/** What a phone's frame gives a screen: its Fleet tab to go to. */
const PHONE = { dropDetails: () => () => {}, leaveDetails: () => {}, showFleet: () => {} };

/** A closed shell's, where the shells are listed beside it. */
export const Closed = () => (
  <Region>
    <PageMessage title="This shell is closed.">
      <Button>New shell</Button>
      <FleetWay />
    </PageMessage>
  </Region>
);

/** The same on a phone, whose list is in a tab. */
export const ClosedOnAPhone = () => (
  <FrameContext value={PHONE}>
    <Closed />
  </FrameContext>
);

/** An address of nothing, with the one way on. */
export const Nowhere = () => (
  <Region>
    <PageMessage title="There's no such agent.">
      <WayOut />
    </PageMessage>
  </Region>
);
