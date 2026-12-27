import { useCameFrom } from "./router.tsx";
import { HOME } from "./routes.ts";
import { WayBack } from "./WayBack.tsx";

/** The way back to the page this one was opened from, or home where it was opened by its address. */
export const BackLink = () => <WayBack to={useCameFrom() ?? HOME}>Back</WayBack>;
