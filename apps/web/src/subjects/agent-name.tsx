import type { AgentCard } from "@bazhen/protocol/web";
import type { ReactNode } from "react";

/** An id's last six characters, as `short_id` in crates/bazhen-protocol/src/views.rs says. */
export const shortId = (id: string) => Array.from(id).slice(-6).join("");

/** An agent's name as a screen draws it: after an `@`, which tells it from the task of that short id. */
export const atName = (name: string): string => (name === "" ? "" : `@${name}`);

/** What a screen calls an agent, as `agent_label` in crates/bazhen-protocol/src/views.rs says. */
export function agentLabel(
  { id, name, project }: Pick<AgentCard, "id" | "name" | "project">,
  isEnded: boolean,
): string {
  if (name === "") return `${project} (${shortId(id)})`;
  return isEnded ? `${atName(name)} (${shortId(id)})` : atName(name);
}

/** An agent's label as it is read out: "agent LK-203" for `@LK-203`. */
export const saidAgent = (label: string): string => label.replace(/^@/, "agent ");

/** An agent's label where its text is what is read out, so the `@` is drawn and the word heard. */
export function AgentLabel({ label }: { label: string }): ReactNode {
  if (!label.startsWith("@")) return label;
  return (
    <>
      <span className="visually-hidden">agent </span>
      <span aria-hidden="true">@</span>
      {label.slice(1)}
    </>
  );
}
