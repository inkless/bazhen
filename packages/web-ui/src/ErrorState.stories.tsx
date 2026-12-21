import { ErrorState } from "./ErrorState.tsx";
import { Case, type StoryMeta } from "./story-kit.tsx";

export default { title: "ErrorState", component: ErrorState } satisfies StoryMeta;

export const Retryable = () => (
  <ErrorState message="Bazhen isn't answering. It may be restarting." onRetry={() => {}} />
);

export const Final = () => (
  <Case label="no retry">
    <ErrorState message="This page was built for another version of Bazhen. Reload it." />
  </Case>
);
