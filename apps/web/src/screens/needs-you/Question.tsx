import type { AskedQuestion } from "@bazhen/protocol/web";
import { TextArea } from "@bazhen/web-ui/TextArea.tsx";
import type { ReactNode } from "react";
import type { Answered } from "../../subjects/needs-you.ts";
import { AskedText } from "./AskedText.tsx";
import { Choices } from "./Choices.tsx";
import { firstLineOf } from "./asked-text.ts";
import { boxStop } from "./card-stops.ts";

/**
 * Where one question of a card is answered: the answers it offers, and the box for the person's own
 * words, where it takes any. One of `several` is drawn with what it asks above them, as the card
 * then has no title of its own.
 */
export function Question({
  ask,
  at,
  several,
  name,
  answered,
  label,
  maxLength,
  boxed,
  isDisabled,
  isFixed,
  onPick,
  onWrite,
}: {
  /** None for an item that says nothing of what it asks. */
  ask: AskedQuestion | undefined;
  /** Its place among the card's questions. */
  at: number;
  several: boolean;
  /** What a card of one question asks, for a screen reader. */
  name: string;
  answered: Answered;
  /** What the box is called where the question offers nothing to pick. */
  label: ReactNode;
  maxLength: number | undefined;
  /** It can be answered here, or something was answered before it couldn't. */
  boxed: boolean;
  /** Nothing can be picked now. */
  isDisabled: boolean;
  /** What is written can't be changed. */
  isFixed: boolean;
  onPick: (picks: readonly string[]) => void;
  onWrite: (words: string) => void;
}) {
  const asked = ask?.question ?? null;
  const offers = ask !== undefined && ask.options.length > 0;
  const parts = (
    <>
      {offers && (
        <Choices
          ask={ask}
          at={at}
          name={asked === null ? name : firstLineOf(asked)}
          picks={answered.picks}
          isShown={!boxed}
          isDisabled={isDisabled}
          onPick={onPick}
        />
      )}
      {boxed && ask?.picksOnly !== true && (
        <TextArea
          data-stop={boxStop(at)}
          rows={offers || several ? 1 : 3}
          label={offers ? "Add to it, or answer in your own words" : label}
          value={answered.text}
          maxLength={maxLength}
          isReadOnly={isFixed}
          onChange={onWrite}
        />
      )}
    </>
  );
  if (!several) return parts;
  return (
    <div
      className="need-question"
      data-question={at}
      role="group"
      aria-label={asked === null ? undefined : firstLineOf(asked)}
    >
      {asked !== null && <AskedText text={asked} isCut={false} />}
      {parts}
    </div>
  );
}
