import { useId } from "react";
import type { EffortChoice } from "./efforts.ts";
import { OrDefault } from "./fields.tsx";
import { ownEffort, type StartWith } from "./start-with.ts";

export interface EffortFieldProps extends Pick<EffortChoice, "offered" | "effort"> {
  readonly startWith: StartWith;
  /** The id of the model chosen; null for Default. */
  readonly model: string | null;
  /** Whether the agent goes on from a past conversation. */
  readonly isContinued: boolean;
  readonly isDisabled: boolean;
  readonly onEffort: (effort: string | null) => void;
}

/** What Default stands for. */
function defaultWords({ startWith, model, isContinued }: EffortFieldProps): string {
  const { name } = startWith;
  if (isContinued) {
    return `Default leaves the effort to ${name}, which may keep the conversation's own.`;
  }
  const own = ownEffort(startWith, model);
  return own === null
    ? `Default is the effort that ${name}'s own settings pick.`
    : `Default is ${own}, as config.toml says for ${name}.`;
}

/** How hard the model is to think, among what it takes; nothing where that is nothing. */
export function EffortField(props: EffortFieldProps) {
  const { offered, effort, model, isDisabled, onEffort } = props;
  const id = useId();
  if (offered === null || offered.efforts.length === 0) return null;
  return (
    <div className="start-agent-field">
      <OrDefault
        label="Effort"
        choices={offered.efforts.map((one) => ({ id: one, label: one }))}
        chosen={effort}
        onChoose={onEffort}
        describedBy={id}
        isDisabled={isDisabled}
      />
      <p id={id} className="start-agent-hint">
        {defaultWords(props)}
        {model === null && offered.hasMore && " Pick a model for more levels."}
      </p>
    </div>
  );
}
