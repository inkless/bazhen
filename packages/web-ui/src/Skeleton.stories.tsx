import { Skeleton } from "./Skeleton.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "Skeleton", component: Skeleton } satisfies StoryMeta;

export const Rows = () => (
  <>
    <Case label="three rows">
      <Skeleton label="Loading what needs you" delay={0} />
    </Case>
    <Case label="one row">
      <Skeleton label="Loading" rows={1} delay={0} />
    </Case>
  </>
);
