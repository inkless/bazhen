import { Button } from "@bazhen/web-ui/Button.tsx";
import { type RefObject, useRef, useState } from "react";
import { useApprover } from "../../subjects/needs-you.ts";
import {
  type ProgramChangeRow,
  type ProgramRow,
  useProgramActions,
  usePrograms,
  waits,
} from "../../subjects/programs.ts";
import { Approver } from "./Approver.tsx";
import { Latest } from "./LatestChanges.tsx";
import { ProgramSheet } from "./ProgramSheet.tsx";
import { Refused, TryOutcome, useTry } from "./Try.tsx";
import { standing } from "./program-words.ts";
import { useStop } from "./use-stop.ts";
import "./parts.css";

const NONE = {
  problem: null,
  approverFile: null,
  programs: [],
  changes: [],
};

/**
 * The approver, which always stands, then the programs the person lets Bazhen run, drawn once one
 * is named or was ever confirmed.
 */
export function Programs() {
  const read = usePrograms();
  const approver = useApprover();
  if (read.status === "loading") return null;
  const { problem, approverFile, programs, changes } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  return (
    <>
      {approver !== undefined && (
        <Approver approver={approver} rules={approverFile ?? "prompts/approver.md"} />
      )}
      <Listed failed={failed} problem={problem} rows={programs} changes={changes} />
    </>
  );
}

interface ListedProps {
  readonly failed: string | null;
  readonly problem: string | null;
  readonly rows: readonly ProgramRow[];
  readonly changes: readonly ProgramChangeRow[];
}

/** The programs, with their latest changes; nothing when there is none. */
function Listed({ failed, problem, rows, changes }: ListedProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const isEmpty = rows.length === 0 && changes.length === 0;
  if (failed === null && problem === null && isEmpty) return null;
  return (
    <section className="settings-part" aria-labelledby="programs-heading">
      <h2 ref={heading} id="programs-heading" tabIndex={-1}>
        Programs
      </h2>
      <p>Programs named in config.toml, which Bazhen runs as you once you confirm them.</p>
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Your programs can&apos;t be shown: {failed}
        </p>
      )}
      {problem !== null && (
        <p role="alert" className="settings-problem">
          The programs in config.toml can&apos;t be used: {problem}.
        </p>
      )}
      {rows.length > 0 && (
        <ul className="settings-list">
          {rows.map((program) => (
            <Program key={program.id} program={program} heading={heading} />
          ))}
        </ul>
      )}
      {changes.length > 0 && <Latest changes={changes} />}
    </section>
  );
}

interface ProgramProps {
  readonly program: ProgramRow;
  /** Takes the focus from a button that goes once it has done its work. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Program({ program, heading }: ProgramProps) {
  const actions = useProgramActions();
  const [isOpen, setOpen] = useState(false);
  const trial = useTry(() => actions.tryNow(program.id));
  const { id: name, file, timeLimitSeconds } = program;
  const { said, read, runs } = standing(program);
  const stop = useStop(
    () => actions.stop(name),
    program.confirmation?.at,
    () => {
      trial.clear();
      heading.current?.focus();
    },
  );

  return (
    <li className="settings-entry" data-waits={waits(program)}>
      <h3>{name}</h3>
      <p className="settings-said">{said}</p>
      {file !== null && (
        <p>
          <code>{file}</code>
          {timeLimitSeconds !== null && `, ${timeLimitSeconds} s at most`}
        </p>
      )}
      <div className="settings-actions">
        {read !== null && (
          <Button
            variant={waits(program) ? "primary" : "secondary"}
            aria-label={`${read}, ${name}`}
            onPress={() => setOpen(true)}
          >
            {read}
          </Button>
        )}
        {runs && (
          <Button
            aria-label={`Try, ${name}`}
            isPending={trial.run === "pending"}
            isDisabled={stop.isPending}
            onPress={trial.start}
          >
            Try
          </Button>
        )}
        {program.confirmation !== null && (
          <Button aria-label={`Stop, ${name}`} isPending={stop.isPending} onPress={stop.start}>
            Stop
          </Button>
        )}
      </div>
      <Refused by={stop.refused} />
      <TryOutcome run={trial.run} />
      <ProgramSheet name={name} isOpen={isOpen} onOpenChange={setOpen} />
    </li>
  );
}
