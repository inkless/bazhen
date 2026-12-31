import type { AnswerOption, AskedQuestion } from "@bazhen/protocol/web";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type KeyboardEvent, type MouseEvent, useId } from "react";
import { ARROWS } from "../row-keys.ts";
import { pickedAfter } from "./asked-text.ts";
import { answerStop } from "./card-stops.ts";

/** The arrows move among the answers, as in any such list, and not from card to card. */
const keepArrows = (event: KeyboardEvent) => {
  if (Object.hasOwn(ARROWS, event.key)) event.stopPropagation();
};

/** What an answer is, and what it means under it. */
const Said = ({ option: { label, why, recommended } }: { option: AnswerOption }) => (
  <>
    <span className="need-choice-label">
      {label}
      {recommended && <StatusChip tone="neutral" label="Recommended" />}
    </span>
    {why !== null && <span className="need-choice-why">{why}</span>}
  </>
);

/**
 * The answers a question offers, to pick one from, or several where it takes them. A radio alone
 * can't be taken back, so a second press of the one picked does it, and a space, which not every
 * browser makes a press there. The second click of a double click is no second press.
 */
export function Choices({
  ask,
  at = 0,
  name,
  picks,
  isShown = false,
  isDisabled,
  onPick,
}: {
  ask: AskedQuestion;
  /** Its place among the questions asked with it. */
  at?: number;
  /** What the list is called to a screen reader: the question. */
  name: string;
  /** The labels picked. */
  picks: readonly string[];
  /** Only to read, as where the agent's terminal takes the answer. */
  isShown?: boolean;
  isDisabled: boolean;
  onPick: (picks: readonly string[]) => void;
}) {
  const id = useId();
  const again = useId();
  const press = (label: string) => onPick(pickedAfter(ask, picks, label));
  const takingBack = (label: string) => ({
    "aria-describedby": again,
    onClick: ({ detail }: MouseEvent) => {
      if (detail < 2) press(label);
    },
    onKeyDown: (event: KeyboardEvent) => {
      if (event.key !== " " || event.repeat) return;
      event.preventDefault();
      press(label);
    },
  });
  if (isShown) {
    return (
      <ul className="need-choices" aria-label={name}>
        {ask.options.map((option) => (
          <li key={option.label} className="need-choice" data-shown="">
            <Said option={option} />
          </li>
        ))}
      </ul>
    );
  }
  return (
    <div
      className="need-choices"
      role={ask.many ? "group" : "radiogroup"}
      aria-label={name}
      onKeyDown={keepArrows}
    >
      {ask.options.map((option, place) => {
        const { label } = option;
        return (
          <label key={label} className="need-choice picks">
            <input
              type={ask.many ? "checkbox" : "radio"}
              name={id}
              data-stop={answerStop(at, place)}
              checked={picks.includes(label)}
              disabled={isDisabled}
              onChange={() => press(label)}
              {...(!ask.many && picks.includes(label) && takingBack(label))}
            />
            <Said option={option} />
          </label>
        );
      })}
      <span id={again} hidden>
        Press it again to take it back.
      </span>
    </div>
  );
}
