import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useRef, useState } from "react";
import { type ProgramOffer, useProgramActions } from "../../subjects/programs.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { covered } from "./program-words.ts";
import { messageOf } from "./words.ts";
import { Changes, Fact, seconds, useSeen } from "./ReadText.tsx";
import "./parts.css";

const VIEWS = [
  { id: "changes", label: "Changes" },
  { id: "whole", label: "Whole file" },
] as const;

export interface ProgramSheetProps {
  readonly name: string;
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** The text of a program, to read whole and then confirm. */
export const ProgramSheet = ({ name, isOpen, onOpenChange }: ProgramSheetProps) => (
  <Sheet side="end" title={name} isOpen={isOpen} onOpenChange={onOpenChange}>
    <Reading name={name} onConfirmed={() => onOpenChange(false)} />
  </Sheet>
);

interface ReadingProps {
  readonly name: string;
  readonly onConfirmed: () => void;
}

/** The sheet's body, drawn afresh at each opening. */
function Reading({ name, onConfirmed }: ReadingProps) {
  const [asked, setAsked] = useState({ nth: 0, changed: false });
  return (
    <Asked
      key={asked.nth}
      name={name}
      changed={asked.changed}
      onAgain={(changed) => setAsked({ nth: asked.nth + 1, changed })}
      onConfirmed={onConfirmed}
    />
  );
}

interface AskedProps extends ReadingProps {
  /** Whether it is read again because what was read first is no longer what the file holds. */
  readonly changed: boolean;
  /** Reads it again, afresh. */
  readonly onAgain: (changed: boolean) => void;
}

/** The program as the daemon offers it now, asked for once. */
function Asked({ name, changed, onAgain, onConfirmed }: AskedProps) {
  const { offer } = useProgramActions();
  const [read, setRead] = useState<ProgramOffer | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    let left = false;
    offer(name).then(
      (offered) => {
        if (!left) setRead(offered);
      },
      (error: unknown) => {
        if (!left) setFailed(messageOf(error));
      },
    );
    return () => {
      left = true;
    };
  }, [offer, name]);

  if (failed !== null) return <ErrorState message={failed} onRetry={() => onAgain(changed)} />;
  if (read === null) return <Skeleton label="Reading the file" />;
  return (
    <Offered
      offer={read}
      changed={changed}
      onChanged={() => onAgain(true)}
      onConfirmed={onConfirmed}
    />
  );
}

interface OfferedProps {
  readonly offer: ProgramOffer;
  readonly changed: boolean;
  readonly onChanged: () => void;
  readonly onConfirmed: () => void;
}

function Offered({ offer, changed, onChanged, onConfirmed }: OfferedProps) {
  const { confirm } = useProgramActions();
  const { name, digest, now, confirmed, altered } = offer;
  const textChanged = confirmed !== null && confirmed.text !== now.text;
  const isNew =
    confirmed === null ||
    textChanged ||
    confirmed.file !== now.file ||
    confirmed.timeLimitSeconds !== now.timeLimitSeconds;
  const [view, setView] = useState<"changes" | "whole">(textChanged ? "changes" : "whole");
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const foot = useRef<HTMLDivElement>(null);
  const { end, seen } = useSeen(foot);

  const press = () => {
    setPending(true);
    setProblem(null);
    confirm(name, digest)
      .then(onConfirmed, (error: unknown) => {
        if (refusalOf(error).code === "conflict") onChanged();
        else setProblem(messageOf(error));
      })
      .finally(() => setPending(false));
  };

  const said =
    problem ??
    (changed && !seen ? "The file changed while you were reading. Read it again." : null);
  return (
    <div className="read-sheet">
      <AboutProgram offer={offer} isNew={isNew} />
      {altered && (
        <p>
          The text you confirmed was changed in Bazhen&apos;s database. It no longer runs, and there
          is nothing to compare this with.
        </p>
      )}
      {textChanged && (
        <SegmentedControl
          mode="radio"
          label="Show"
          items={VIEWS}
          selected={view}
          onSelect={setView}
        />
      )}
      {isNew && confirmed !== null && !textChanged && (
        <p>The text is the same as what you confirmed.</p>
      )}
      {textChanged && view === "changes" ? (
        <Changes before={confirmed.text} after={now.text} />
      ) : (
        <pre className="shown-text">{now.text}</pre>
      )}
      <div ref={end} />
      {isNew && (
        <div ref={foot} className="read-foot">
          {said === null ? (
            <p>{seen ? "" : "Read to the end to confirm it."}</p>
          ) : (
            <p role="alert" className="settings-problem">
              {said}
            </p>
          )}
          <Button variant="primary" isDisabled={!seen} isPending={pending} onPress={press}>
            Confirm
          </Button>
        </div>
      )}
    </div>
  );
}

interface AboutProps {
  readonly offer: ProgramOffer;
  /** Whether it differs from what is confirmed, and so can be. */
  readonly isNew: boolean;
}

function AboutProgram({ offer: { now, confirmed }, isNew }: AboutProps) {
  return (
    <>
      {isNew && (
        <p>
          Bazhen will run this as you. Agents can edit this file, so read it before you confirm.
        </p>
      )}
      <dl>
        <Fact name="File" now={now.file} was={confirmed?.file} />
        <Fact
          name="Time limit"
          now={seconds(now.timeLimitSeconds)}
          was={confirmed === null ? undefined : seconds(confirmed.timeLimitSeconds)}
        />
      </dl>
      <p>{covered(now.text)}</p>
      <p>Bazhen runs its own copy, so the script won&apos;t find files kept beside the original.</p>
    </>
  );
}
