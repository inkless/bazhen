import type { HarnessId, HarnessModel } from "@bazhen/protocol/web";
import { useId } from "react";
import { type OfferedModels, useModels } from "../../subjects/models.ts";
import { harnessName } from "../agent/agent.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/** What there is to say of the model chosen, and of the list it is chosen from. */
function wordsOf(harness: HarnessId, model: HarnessModel | null, found: OfferedModels): string {
  if (model !== null) return model.description ?? "";
  const byDefault = `Default is the model that ${harnessName(harness)}'s own settings pick.`;
  if (found.status === "reading") return `${byDefault} Asking it for the others…`;
  if (found.status === "failed") {
    return `${byDefault} Couldn't read the others: ${failureOf(found.error)}`;
  }
  return byDefault;
}

export interface ModelFieldProps {
  readonly harness: HarnessId;
  /** The model chosen, or null to name none, which leaves it to the harness's settings. */
  readonly model: HarnessModel | null;
  readonly isDisabled: boolean;
  readonly onModel: (model: HarnessModel | null) => void;
}

/** The model to start on, among those the harness offers, which it is asked for as this is drawn. */
export function ModelField({ harness, model, isDisabled, onModel }: ModelFieldProps) {
  const id = useId();
  const found = useModels(harness);
  const listed = found.status === "ready" ? found.models : [];
  // The one chosen is offered whatever the list says, so what shows is what a start asks for.
  const isListed = model === null || listed.some((one) => one.id === model.id);
  const offered = isListed ? listed : [model, ...listed];
  return (
    <div className="start-agent-field">
      <label className="start-agent-field">
        <span className="start-agent-label">Model</span>
        <select
          value={model?.id ?? ""}
          disabled={isDisabled}
          aria-describedby={id}
          onChange={(event) =>
            onModel(offered.find((one) => one.id === event.target.value) ?? null)
          }
        >
          <option value="">Default</option>
          {offered.map((one) => (
            <option key={one.id} value={one.id}>
              {one.name}
            </option>
          ))}
        </select>
      </label>
      <p id={id} role="status" className="start-agent-hint">
        {wordsOf(harness, model, found)}
      </p>
    </div>
  );
}
