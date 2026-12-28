import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { CloseAgent } from "./CloseAgent.tsx";
import { SHELLS } from "./agent.fixture.ts";

export default {
  title: "Close agent",
  component: CloseAgent,
  overlay: true,
} satisfies StoryMeta;

/** The close asked for, naming what runs in the shells that close with it. */
export const Asked = () => (
  <Pressed names={["Close…"]}>
    <Overlaid>
      <CloseAgent
        agent={{ label: "@lark-3", state: "running" }}
        shells={SHELLS}
        unlisted={2}
        found={[{ terminalId: "term_far", program: "cargo test" }]}
        isRemote={false}
        isDisabled={false}
        onClose={() => undefined}
      />
    </Overlaid>
  </Pressed>
);
