import { Button } from "@bazhen/web-ui/Button.tsx";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { PageLink, PageMessage } from "./PageMessage.tsx";

export default { title: "Page message", component: PageMessage } satisfies StoryMeta;

/** A page's centre, or a panel's body, `height` high. */
const Region = ({ height, children }: { height: number; children: ReactNode }) => (
  <div style={{ display: "flex", flexDirection: "column", blockSize: height }}>{children}</div>
);

/** A page's, with two ways on. */
export const Ways = () => (
  <Region height={480}>
    <PageMessage title="This shell is closed.">
      <Button>New shell</Button>
      <PageLink to={{ name: "needs-you" }}>Go to Needs you</PageLink>
    </PageMessage>
  </Region>
);

/** A panel's, with none. */
export const Alone = () => (
  <Region height={240}>
    <PageMessage title="No details to show." />
  </Region>
);
