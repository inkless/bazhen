import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { Uncopied } from "./clipboard-write.ts";
import { UncopiedNotice } from "./UncopiedNotice.tsx";
import "./terminal.css";

export default { title: "Uncopied notice", component: UncopiedNotice } satisfies StoryMeta;

const TEXT =
  "export function writtenText(data: string) {\n  const [, to, encoded] = parts(data);\n}";

/** The notice in an empty terminal's well. */
const Shown = ({ uncopied, theme = "dark" }: { uncopied: Uncopied; theme?: TuiTheme }) => (
  <div className="terminal" data-terminal={theme} style={{ height: "8rem" }}>
    <div className="terminal-well">
      <UncopiedNotice uncopied={uncopied} onCopy={() => {}} toTerminal={() => {}} />
    </div>
  </div>
);

export const Late = () => <Shown uncopied={{ text: TEXT, canCopy: true }} />;

export const LateLight = () => <Shown uncopied={{ text: TEXT, canCopy: true }} theme="light" />;

export const NoClipboard = () => <Shown uncopied={{ text: TEXT, canCopy: false }} />;

export const TooLong = () => <Shown uncopied="too long" />;
