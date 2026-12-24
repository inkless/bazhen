import { LAMP_STATES } from "@bazhen/web-ui/tone.ts";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { createRef } from "react";
import { DetailsButton, DetailsContext } from "../../shell/DetailsButton.tsx";
import { TerminalHead } from "./TerminalHead.tsx";

export default { title: "Terminal head", component: TerminalHead } satisfies StoryMeta;

/** Every lamp over a terminal in each theme, whatever the page's. */
export const Lamps = () =>
  (["dark", "light"] as const).map((theme) => (
    <div key={theme} data-terminal={theme}>
      {LAMP_STATES.map((lamp) => (
        <TerminalHead
          key={lamp}
          lamp={lamp}
          word={lamp}
          name={lamp}
          subtitle="Standalone shell · /home/dev/src/larkspur"
        />
      ))}
    </div>
  ));

const DOOR = { open: () => undefined, button: createRef<HTMLButtonElement>() };

/** A phone's way to a shell's Details, over a terminal in each theme, whatever the page's. */
export const WithDetails = () =>
  (["dark", "light"] as const).map((theme) => (
    <DetailsContext key={theme} value={DOOR}>
      <div data-terminal={theme}>
        <TerminalHead
          lamp="working"
          word="running"
          name="web"
          subtitle="Standalone shell · /home/dev/src/larkspur"
          action={<DetailsButton />}
        />
      </div>
    </DetailsContext>
  ));

/** A name and a folder too long for the strip, which another view drives. */
export const LongAndDriven = () => (
  <div data-terminal="dark" style={{ maxWidth: 480 }}>
    <TerminalHead
      lamp="working"
      word="running"
      name="larkspur · pnpm dev"
      subtitle="Standalone shell · /home/dev/src/larkspur/.worktrees/conflicts-resolve-without-a-reload"
      driven="Driven from iPad · 80×24"
    />
  </div>
);
