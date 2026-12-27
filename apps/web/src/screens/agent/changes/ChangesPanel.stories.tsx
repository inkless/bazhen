import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { ChangesPanel, type ChangesPanelProps } from "./ChangesPanel.tsx";
import { LARK, LARK_WEB, RECOLOURED, UNSHOWN, changesOf, repositoryOf } from "./changes.fixture.ts";

export default { title: "Changes", component: ChangesPanel } satisfies StoryMeta;

const nothing = () => undefined;

/** The panel, whose Expand and Restore work, `width` wide at first. */
function Panel({
  width = 560,
  isTab = false,
  ...over
}: Partial<ChangesPanelProps> & { width?: number; isTab?: boolean }) {
  const [isFull, setFull] = useState(over.isFull ?? false);
  return (
    <div style={{ display: "flex", height: 520, maxWidth: isFull ? 1100 : width }}>
      <ChangesPanel
        agent="@LK-214"
        data={changesOf(LARK)}
        failure={null}
        isReading={false}
        onReload={nothing}
        onHide={isTab ? undefined : () => undefined}
        onResize={isTab ? undefined : () => setFull((on) => !on)}
        {...over}
        isFull={isFull}
      />
    </div>
  );
}

/** Beside the agent's terminal: the files one under another. */
export const Half = () => <Panel />;

/** In the terminal's place, with its files listed. */
export const Full = () => <Panel isFull />;

/** An agent in a folder of several repositories: each is named over its files. */
export const TwoRepositories = () => <Panel data={changesOf(LARK, LARK_WEB)} isFull />;

/** A lock file, one too large, one that isn't text, one renamed and one deleted. */
export const NotShown = () => <Panel data={changesOf(UNSHOWN)} />;

/** A word of each colour that code has, changed: each is read on the strongest colours a line has. */
export const EveryColour = () => <Panel data={changesOf(RECOLOURED)} />;

/** On a phone, as a tab, which has the name. */
export const AsATab = () => <Panel width={390} isTab />;

/** An agent that has changed nothing yet. */
export const Nothing = () => <Panel data={changesOf(repositoryOf("lark", []))} />;

/** An agent in a folder git doesn't keep. */
export const NoRepository = () => <Panel data={changesOf()} />;

/** Still being read for the first time. */
export const Loading = () => <Panel data={null} isReading />;

/** One of the repositories can't be read. */
export const OneUnread = () => (
  <Panel
    data={changesOf(LARK, repositoryOf("lark-web", [], { failed: "git took longer than 10 s." }))}
  />
);
