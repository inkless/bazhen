import { PageLink, PageMessage } from "../../shell/PageMessage.tsx";

/** Shown at an address of no task. */
export const NoSuchTask = () => (
  <PageMessage title="There's no such task.">
    <PageLink to={{ name: "tasks" }}>Go to Tasks</PageLink>
  </PageMessage>
);
