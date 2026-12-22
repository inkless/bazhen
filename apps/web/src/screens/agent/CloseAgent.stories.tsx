import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { CloseAgent } from "./CloseAgent.tsx";
import { SHELLS } from "./agent.fixture.ts";

export default {
  title: "Agent close",
  component: CloseAgent,
  overlay: true,
} satisfies StoryMeta;

/** The close asked for, naming what runs in the shells that close with it. */
export const Asked = () => (
  <Overlaid>
    <Pressed names={["Close…"]}>
      <CloseAgent
        agent={{ name: "lark-3", state: "running" }}
        shells={SHELLS}
        isDisabled={false}
        onClose={() => undefined}
      />
    </Pressed>
  </Overlaid>
);
