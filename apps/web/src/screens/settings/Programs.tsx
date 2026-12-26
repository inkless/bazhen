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
import { refusalOf } from "../../subjects/refusal.ts";
import { Approver } from "./Approver.tsx";
import { PairFirst, ProgramSheet } from "./ProgramSheet.tsx";
import { Refused, TryOutcome, useTry } from "./ProgramTry.tsx";
import { messageOf, standing, when } from "./program-words.ts";
import "./programs.css";

const NONE = {
  problem: null,
  mayAct: true,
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
  const { problem, mayAct, approverFile, programs, changes } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  return (
    <>
      {approver !== undefined && (
        <Approver
          approver={approver}
          rules={approverFile ?? "prompts/approver.md"}
          mayAct={mayAct}
          asksToPair={!mayAct}
        />
      )}
      <Listed
        failed={failed}
        problem={problem}
        mayAct={mayAct}
        asksToPair={!mayAct && approver === undefined}
        rows={programs}
        changes={changes}
      />
    </>
  );
}

interface ListedProps {
  readonly failed: string | null;
  readonly problem: string | null;
  readonly mayAct: boolean;
  /** Whether this section is the one that asks the browser to pair. */
  readonly asksToPair: boolean;
  readonly rows: readonly ProgramRow[];
  readonly changes: readonly ProgramChangeRow[];
}

/** The programs, with their latest changes; nothing when there is none. */
function Listed({ failed, problem, mayAct, asksToPair, rows, changes }: ListedProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const isEmpty = rows.length === 0 && changes.length === 0;
  if (failed === null && problem === null && isEmpty) return null;
  return (
    <section className="programs" aria-labelledby="programs-heading">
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
      {asksToPair && <PairFirst />}
      {rows.length > 0 && (
        <ul className="programs-list">
          {rows.map((program) => (
            <Program key={program.id} program={program} mayAct={mayAct} heading={heading} />
          ))}
        </ul>
      )}
      {changes.length > 0 && <Latest changes={changes} />}
    </section>
  );
}

/** What came of the last Stop, with when what it was to stop was confirmed. */
type Stopping = "pending" | { readonly why: string; readonly of: string | undefined };

interface ProgramProps {
  readonly program: ProgramRow;
  readonly mayAct: boolean;
  /** Takes the focus from a button that goes once it has done its work. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Program({ program, mayAct, heading }: ProgramProps) {
  const actions = useProgramActions();
  const [isOpen, setOpen] = useState(false);
  const trial = useTry(() => actions.tryNow(program.id));
  const [stopping, setStopping] = useState<Stopping | null>(null);
  const { id: name, file, timeLimitSeconds } = program;
  const { said, read, runs } = standing(program);
  const confirmedAt = program.confirmation?.at;
  // Once the row shows another confirmation, or none, what came of a Stop is of the past.
  const refused = stopping !== "pending" && stopping?.of === confirmedAt ? stopping : null;

  const stop = () => {
    setStopping("pending");
    actions.stop(name).then(
      () => {
        setStopping(null);
        trial.clear();
        heading.current?.focus();
      },
      (error: unknown) => setStopping({ why: notStopped(error), of: confirmedAt }),
    );
  };

  return (
    <li className="program" data-waits={waits(program)}>
      <h3>{name}</h3>
      <p className="program-said">{said}</p>
      {file !== null && (
        <p>
          <code>{file}</code>
          {timeLimitSeconds !== null && `, ${timeLimitSeconds} s at most`}
        </p>
      )}
      <div className="settings-actions">
        {read !== null && (
          <Button
            variant={waits(program) && mayAct ? "primary" : "secondary"}
            aria-label={`${mayAct ? read : "Read"}, ${name}`}
            onPress={() => setOpen(true)}
          >
            {mayAct ? read : "Read"}
          </Button>
        )}
        {runs && mayAct && (
          <Button
            aria-label={`Try, ${name}`}
            isPending={trial.run === "pending"}
            isDisabled={stopping === "pending"}
            onPress={trial.start}
          >
            Try
          </Button>
        )}
        {program.confirmation !== null && mayAct && (
          <Button aria-label={`Stop, ${name}`} isPending={stopping === "pending"} onPress={stop}>
            Stop
          </Button>
        )}
      </div>
      <Refused by={refused} />
      <TryOutcome run={trial.run} />
      <ProgramSheet name={name} mayAct={mayAct} isOpen={isOpen} onOpenChange={setOpen} />
    </li>
  );
}

/** Why a Stop didn't work, or that nobody knows: a lost answer has no code of the daemon's. */
function notStopped(error: unknown): string {
  const isRefused = typeof refusalOf(error).code === "string";
  return `${isRefused ? "It wasn't stopped" : "It isn't known whether it stopped"}: ${messageOf(error)}`;
}

/** Each opens to the id of its device, as `bazhen devices revoke` takes it whole. */
function Latest({ changes }: { changes: readonly ProgramChangeRow[] }) {
  return (
    <>
      <h3>Latest confirmations and stops</h3>
      <p>
        If you didn&apos;t make one of these, press Stop, then run{" "}
        <code>bazhen devices revoke &lt;id&gt;</code>. Open its line for the id.
      </p>
      <ul className="programs-changes">
        {changes.map(({ id, name, stopped, at, deviceId, deviceName, devicePairedAt }) => (
          <li key={id}>
            <details>
              <summary>
                {name} {stopped ? "stopped" : "confirmed"} on {deviceName}, {when(at)}
              </summary>
              <p>
                Paired {when(devicePairedAt)}, <code>{deviceId}</code>
              </p>
            </details>
          </li>
        ))}
      </ul>
    </>
  );
}
