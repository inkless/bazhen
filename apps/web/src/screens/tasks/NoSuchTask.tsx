import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { RouteLink } from "../../shell/router.tsx";

/** Shown at an address of no task. */
export const NoSuchTask = () => (
  <EmptyState title="There's no such task.">
    <RouteLink to={{ name: "tasks" }}>Go to Tasks</RouteLink>
  </EmptyState>
);
