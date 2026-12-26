import "./links.css";
import { RouteLink, useCameFrom } from "./router.tsx";
import { HOME } from "./routes.ts";

/** The way back to the page this one was opened from, or home where it was opened by its address. */
export const BackLink = () => (
  <RouteLink to={useCameFrom() ?? HOME} className="bz-shell-back-link">
    Back
  </RouteLink>
);
