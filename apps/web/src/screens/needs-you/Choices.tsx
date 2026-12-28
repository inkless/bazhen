import type { AskedQuestion } from "@bazhen/protocol/web";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type KeyboardEvent, useId } from "react";
import { ARROWS } from "../row-keys.ts";
import { pickedAfter } from "./asked-text.ts";

/** The arrows move among the answers, as in any such list, and not from card to card. */
const keepArrows = (event: KeyboardEvent) => {
  if (Object.hasOwn(ARROWS, event.key)) event.stopPropagation();
};

/** The answers a question offers, to pick one from, or several where it takes them. */
export function Choices({
  ask,
  name,
  picks,
  isDisabled,
  onPick,
}: {
  ask: AskedQuestion;
  /** What the list is called to a screen reader: the question. */
  name: string;
  /** The labels picked. */
  picks: readonly string[];
  isDisabled: boolean;
  onPick: (picks: readonly string[]) => void;
}) {
  const id = useId();
  return (
    <div
      className="need-choices"
      role={ask.many ? "group" : "radiogroup"}
      aria-label={name}
      onKeyDown={keepArrows}
    >
      {ask.options.map(({ label, why, recommended }) => (
        <label key={label} className="need-choice picks">
          <input
            type={ask.many ? "checkbox" : "radio"}
            name={id}
            checked={picks.includes(label)}
            disabled={isDisabled}
            onChange={() => onPick(pickedAfter(ask, picks, label))}
          />
          <span className="need-choice-label">
            {label}
            {recommended && <StatusChip tone="neutral" label="Recommended" />}
          </span>
          {why !== null && <span className="need-choice-why">{why}</span>}
        </label>
      ))}
    </div>
  );
}
