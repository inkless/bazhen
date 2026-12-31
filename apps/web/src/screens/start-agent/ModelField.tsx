import type { HarnessModel } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { useEffect, useId, useRef } from "react";
import type { ModelLists, OfferedModels } from "../../subjects/models.ts";
import { failureOf } from "../../subjects/refusal.ts";
import { OrDefault } from "./fields.tsx";
import { modelsOf, ownDefault, type StartWith } from "./start-with.ts";

/** The models of `found`, none until they are read. */
const listedIn = (found: OfferedModels) => (found.status === "ready" ? found.models : []);

/** The words for `model` among those of `found`: its name, and its id if another has that name. */
export function modelLabel(model: HarnessModel, found: OfferedModels): string {
  const isShared = listedIn(found).some(({ id, name }) => name === model.name && id !== model.id);
  return isShared ? `${model.name} (${model.id})` : model.name;
}

/** What the model chosen is. A harness may keep to the model of a conversation it goes on from. */
function choiceWords({ startWith, model, isContinued, hasEffort }: ModelFieldProps): string {
  // Ended as a sentence, as another may follow it.
  if (model !== null) return (model.description ?? "").replace(/[^.!?…]$/, "$&.");
  const { name, launcher } = startWith;
  if (isContinued) {
    return `Default leaves the model to ${name}, which may keep the conversation's own.`;
  }
  // An effort with a field of its own is said there.
  const isOfEffort = hasEffort && startWith.own?.model === undefined;
  const own = isOfEffort ? null : ownDefault(startWith, hasEffort);
  if (own !== null) return `Default is ${own}, as config.toml says for ${name}.`;
  return launcher === null
    ? `Default is the model that ${name}'s own settings pick.`
    : `Default is the model that ${name} picks.`;
}

/** What there is to say of the list, whatever is chosen; nothing when it is as it should be. */
function listWords({ startWith, model }: ModelFieldProps, found: OfferedModels): string {
  const { name, launcher } = startWith;
  if (found.status === "reading") return `Asking ${name} for its models…`;
  if (found.status === "failed") return `Couldn't read its models: ${failureOf(found.error)}`;
  if (model !== null && !found.models.some(({ id }) => id === model.id)) {
    return `${name} doesn't list ${model.name} now.`;
  }
  return found.models.length === 0 && launcher === null ? `${name} offered no models.` : "";
}

export interface ModelFieldProps {
  readonly startWith: StartWith;
  readonly models: ModelLists;
  /** The model chosen, or null to name none, which leaves it to the harness. */
  readonly model: HarnessModel | null;
  /** Whether the agent goes on from a past conversation. */
  readonly isContinued: boolean;
  /** Whether the effort is asked for beside it. */
  readonly hasEffort: boolean;
  readonly isDisabled: boolean;
  readonly onModel: (model: HarnessModel | null) => void;
}

/** The model to start on, among those offered; a harness is asked for its own as this is drawn. */
export function ModelField(props: ModelFieldProps) {
  const { startWith, models, model, isDisabled, onModel } = props;
  const { harness, launcher } = startWith;
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const { ask } = models;
  const isAsked = launcher === null;
  useEffect(() => {
    if (isAsked) ask(harness);
  }, [ask, harness, isAsked]);
  const found = modelsOf(startWith, models);
  const listed = listedIn(found);
  // The one chosen is offered whatever the list says, so what shows is what a start asks for.
  const isListed = model === null || listed.some((one) => one.id === model.id);
  const offered = isListed ? listed : [model, ...listed];
  return (
    <div className="start-agent-field">
      <OrDefault
        ref={button}
        label="Model"
        choices={offered.map((one) => ({
          id: one.id,
          label: modelLabel(one, found),
          note: one.description,
        }))}
        chosen={model?.id ?? null}
        onChoose={(chosen) => onModel(offered.find((one) => one.id === chosen) ?? null)}
        isReading={found.status === "reading"}
        describedBy={id}
        isDisabled={isDisabled}
      />
      <p id={id} role="status" className="start-agent-hint">
        {[choiceWords(props), listWords(props, found)].filter(Boolean).join(" ")}
      </p>
      {found.status === "failed" && (
        <Button
          size="sm"
          isDisabled={isDisabled}
          onPress={() => {
            // The button goes as the harness is asked, so focus goes to what it asks for.
            button.current?.focus();
            ask(harness);
          }}
        >
          Ask for its models again
        </Button>
      )}
    </div>
  );
}
