import { useCameFrom } from "../shell/router.tsx";
import { WayBack } from "../shell/WayBack.tsx";
import { AgentLabel } from "../subjects/agent-name.tsx";
import { useNameOf } from "./page-name.ts";

/**
 * The way back from a page that Settings opens, among others: to the page the person came from, by its
 * name, or to Settings where they came by an address.
 */
export function FromLink() {
  const from = useCameFrom();
  const name = useNameOf(from);
  if (from === undefined) return <WayBack to={{ name: "settings" }}>Settings</WayBack>;
  return (
    <WayBack to={from}>
      <AgentLabel label={name ?? "Back"} />
    </WayBack>
  );
}
