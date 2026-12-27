import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { LinkNotice } from "./LinkNotice.tsx";
import type { LinkShown } from "./links.ts";
import "./terminal.css";

export default { title: "Link notice", component: LinkNotice } satisfies StoryMeta;

const ADDRESS = "https://github.com/example/cart/pull/214";

/** The notice in an empty terminal's well. */
const Shown = ({ theme = "dark", ...link }: Partial<LinkShown> & { theme?: TuiTheme }) => (
  <div className="terminal" data-terminal={theme} style={{ height: "8rem" }}>
    <div className="terminal-well">
      <LinkNotice
        link={{ address: ADDRESS, by: "click", isLow: false, ...link }}
        onOpen={() => {}}
      />
    </div>
  </div>
);

export const Hovered = () => <Shown />;

export const HoveredLight = () => <Shown theme="light" />;

export const HeldByProgram = () => <Shown by="ctrl" isLow />;

export const Tapped = () => <Shown by="button" />;

/** A site that starts as another's. */
export const LongSite = () => (
  <Shown address={`https://${"github.com.example.".repeat(8)}site.example/login`} />
);

export const TappedLong = () => (
  <Shown by="button" address={`${ADDRESS}/files?from=${"0123456789".repeat(40)}`} />
);
