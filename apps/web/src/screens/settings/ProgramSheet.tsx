import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useMemo, useRef, useState } from "react";
import { type ProgramOffer, useProgramActions } from "../../subjects/programs.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { PairForm } from "../pairing/PairForm.tsx";
import { changedParts, type DiffLine, lineDiff, type Skipped } from "./line-diff.ts";
import { covered, messageOf } from "./program-words.ts";
import "./programs.css";

/** The unchanged lines shown on each side of a change. */
const CONTEXT = 3;

const VIEWS = [
  { id: "changes", label: "Changes" },
  { id: "whole", label: "Whole file" },
] as const;

export interface ProgramSheetProps {
  readonly name: string;
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** A program's text, to read whole and then confirm. */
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
  if (read === null) return <Skeleton label="Reading the program" />;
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
  const { name, digest, now, confirmed } = offer;
  const textChanged = confirmed !== null && confirmed.text !== now.text;
  const isNew =
    confirmed === null ||
    textChanged ||
    confirmed.file !== now.file ||
    confirmed.timeLimitSeconds !== now.timeLimitSeconds;
  const [view, setView] = useState<"changes" | "whole">(textChanged ? "changes" : "whole");
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [unpaired, setUnpaired] = useState(false);
  const foot = useRef<HTMLDivElement>(null);
  const { end, seen } = useSeen(foot);

  const press = () => {
    setPending(true);
    setProblem(null);
    confirm(name, digest)
      .then(onConfirmed, (error: unknown) => {
        const { code } = refusalOf(error);
        if (code === "conflict") onChanged();
        else if (code === "forbidden") setUnpaired(true);
        else setProblem(messageOf(error));
      })
      .finally(() => setPending(false));
  };

  const said =
    problem ??
    (changed && !seen ? "The file changed while you were reading. Read it again." : null);
  return (
    <div className="program-sheet">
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
      <p>It runs from a folder of its own, so it won&apos;t find files kept beside the original.</p>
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
        <pre className="program-text">{now.text}</pre>
      )}
      <div ref={end} />
      {unpaired && <PairFirst onPaired={() => setUnpaired(false)} />}
      {isNew && !unpaired && (
        <div ref={foot} className="program-foot">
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

/** Whether what `end` follows has been scrolled to its end, clear of the `foot` over it. */
function useSeen(foot: { readonly current: HTMLElement | null }) {
  const end = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const mark = end.current;
    if (mark === null) return undefined;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setSeen(true);
      },
      {
        root: mark.closest(".sheet-body"),
        rootMargin: `0px 0px -${foot.current?.offsetHeight ?? 0}px 0px`,
      },
    );
    observer.observe(mark);
    return () => observer.disconnect();
  }, [foot]);
  return { end, seen };
}

const seconds = (count: number) => `${count} ${count === 1 ? "second" : "seconds"}`;

/** One thing about a program, and what it was when it was confirmed, if that differs. */
function Fact({ name, now, was = now }: { name: string; now: string; was?: string | undefined }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>
        {now}
        {was !== now && <span className="program-was"> (was {was})</span>}
      </dd>
    </div>
  );
}

const SIGNS = { same: " ", removed: "-", added: "+" };

function Changes({ before, after }: { before: string; after: string }) {
  const parts = useMemo(() => changedParts(lineDiff(before, after), CONTEXT), [before, after]);
  return (
    <div className="program-text">
      {parts.map((part, at) => (
        <Part key={at} part={part} />
      ))}
    </div>
  );
}

function Part({ part }: { part: DiffLine | Skipped }) {
  if (part.kind === "skipped") {
    return (
      <div className="program-line" data-kind="skipped">
        {part.count} unchanged {part.count === 1 ? "line" : "lines"}
      </div>
    );
  }
  return (
    <div className="program-line" data-kind={part.kind}>
      <span className="program-sign">{SIGNS[part.kind]}</span>
      <span>{part.text}</span>
    </div>
  );
}

/** Asks a browser that was let in without pairing to pair before it acts on a program. */
export const PairFirst = ({ onPaired }: { onPaired: () => void }) => (
  <>
    <p role="alert">Only a paired browser can confirm, try or stop a program.</p>
    <PairForm title="h3" onPaired={onPaired} />
  </>
);
