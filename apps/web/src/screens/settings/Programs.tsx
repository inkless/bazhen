import { Button } from "@bazhen/web-ui/Button.tsx";
import { useScrollFocus } from "@bazhen/web-ui/scroll-focus.ts";
import { type ReactNode, type RefObject, useLayoutEffect, useRef, useState } from "react";
import { useApprover } from "../../subjects/needs-you.ts";
import {
  APPROVER,
  LIST,
  type ProgramChangeRow,
  type ProgramRow,
  type TryProgramResponse,
  useProgramActions,
  usePrograms,
  waits,
} from "../../subjects/programs.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { ApproverSwitch } from "./ApproverSwitch.tsx";
import { PairFirst, ProgramSheet } from "./ProgramSheet.tsx";
import { changeOf, messageOf, standing, stopWords, tried, when } from "./program-words.ts";
import "./programs.css";

const NONE = {
  problem: null,
  mayAct: true,
  asked: null,
  askedFile: null,
  programs: [],
  changes: [],
};

/**
 * Who is asked, which always holds and so always stands, then the approver and the other programs
 * the person lets Bazhen run, each drawn once one is named or was ever confirmed. The approver's
 * switch is there while a script is confirmed, or while it is on without one, as the next script
 * confirmed would then answer at once.
 */
export function Programs() {
  const read = usePrograms();
  const approver = useApprover();
  if (read.status === "loading") return null;
  const { problem, mayAct, asked, askedFile, programs, changes } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  const sorts = [LIST, APPROVER];
  const list = programs.filter(({ id }) => id === LIST);
  const script = programs.filter(({ id }) => id === APPROVER);
  const hasSwitch = approver !== undefined && (approver.isOn || approver.isConfirmed);
  // The one section that asks the browser to pair: the first with something only a paired one can do.
  const asksToPair = [
    { id: LIST, asks: list.length > 0 },
    { id: APPROVER, asks: script.length > 0 || hasSwitch },
    { id: "programs", asks: true },
  ].find(({ asks }) => !mayAct && asks)?.id;
  return (
    <>
      <Confirmed
        id="asked"
        title="Who is asked"
        about="What happens when an agent asks for permission."
        asked={asked}
        askedFile={askedFile}
        mayAct={mayAct}
        asksToPair={asksToPair === LIST}
        rows={list}
        changes={changes.filter(({ name }) => name === LIST)}
      />
      <Confirmed
        id="approver"
        title="Approver"
        about="A script of yours that is asked about each permission request before you are. Its yes or no is your answer, and anything else comes to you."
        mayAct={mayAct}
        asksToPair={asksToPair === APPROVER}
        rows={script}
        changes={changes.filter(({ name }) => name === APPROVER)}
      >
        {hasSwitch && <ApproverSwitch approver={approver} mayTurnOn={mayAct} />}
      </Confirmed>
      <Confirmed
        id="programs"
        title="Programs"
        about="Programs named in config.toml, which Bazhen runs as you once you confirm them."
        failed={failed}
        problem={problem}
        mayAct={mayAct}
        asksToPair={asksToPair === "programs"}
        rows={programs.filter(({ id }) => !sorts.includes(id))}
        changes={changes.filter(({ name }) => !sorts.includes(name))}
      />
    </>
  );
}

interface ConfirmedProps {
  readonly id: string;
  readonly title: string;
  readonly about: string;
  /** Who is asked now, in words, whatever waits to be confirmed, and the file that changes it. */
  readonly asked?: string | null;
  readonly askedFile?: string | null;
  readonly failed?: string | null;
  readonly problem?: string | null;
  readonly mayAct: boolean;
  /** Whether this section is the one that asks the browser to pair. */
  readonly asksToPair: boolean;
  readonly rows: readonly ProgramRow[];
  readonly changes: readonly ProgramChangeRow[];
  /** A setting of what is confirmed, over it; false where there is none. */
  readonly children?: ReactNode;
}

/** What the person confirms of one sort, with its latest changes; nothing when there is none. */
function Confirmed({
  id,
  title,
  about,
  asked = null,
  askedFile = null,
  failed = null,
  problem = null,
  mayAct,
  asksToPair,
  rows,
  changes,
  children = false,
}: ConfirmedProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  const isEmpty = rows.length === 0 && changes.length === 0 && children === false;
  if (failed === null && problem === null && asked === null && isEmpty) return null;
  return (
    <section className="programs" aria-labelledby={`${id}-heading`}>
      <h2 ref={heading} id={`${id}-heading`} tabIndex={-1}>
        {title}
      </h2>
      <p>{about}</p>
      {asked !== null && <p className="program-said">{asked}</p>}
      {askedFile !== null && (
        <p>
          To change it, write <code>{askedFile}</code>, then confirm it here. Bazhen&apos;s README
          says how.
        </p>
      )}
      {failed !== null && (
        <p role="alert" className="settings-problem">
          Who is asked and your programs can&apos;t be shown: {failed}
        </p>
      )}
      {problem !== null && (
        <p role="alert" className="settings-problem">
          The programs in config.toml can&apos;t be used: {problem}.
        </p>
      )}
      {children !== false && <Setting heading={heading}>{children}</Setting>}
      {asksToPair && <PairFirst isSaid={children !== false} />}
      {rows.length > 0 && (
        <ul className="programs-list">
          {rows.map((program) => (
            <Program key={program.id} program={program} mayAct={mayAct} heading={heading} />
          ))}
        </ul>
      )}
      {changes.length > 0 && <Latest changes={changes} words={stopWords(changes[0]?.name ?? "")} />}
    </section>
  );
}

/** A setting that goes once it has nothing to set: focus in it goes to the heading then. */
function Setting({
  heading,
  children,
}: {
  readonly heading: RefObject<HTMLElement | null>;
  readonly children: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const [drawn, title] = [box.current, heading.current];
    return () => {
      if (drawn?.contains(document.activeElement)) title?.focus();
    };
  }, [heading]);
  return (
    <div ref={box} className="program-setting">
      {children}
    </div>
  );
}

/** What came of the last Try; and of the last Stop, with when what it was to stop was confirmed. */
type Tried = "pending" | { readonly why: string } | { readonly ran: TryProgramResponse };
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
  const [run, setRun] = useState<Tried | null>(null);
  const [stopping, setStopping] = useState<Stopping | null>(null);
  const { id: name, file, timeLimitSeconds } = program;
  const { said, read, runs } = standing(program);
  const words = stopWords(name);
  const confirmedAt = program.confirmation?.at;
  // Once the row shows another confirmation, or none, what came of a Stop is of the past.
  const refused = stopping !== "pending" && stopping?.of === confirmedAt ? stopping : null;
  const ran = run !== null && run !== "pending" && "ran" in run ? run.ran : null;

  const stop = () => {
    setStopping("pending");
    actions.stop(name).then(
      () => {
        setStopping(null);
        setRun((last) => (last === "pending" ? last : null));
        heading.current?.focus();
      },
      (error: unknown) => setStopping({ why: notStopped(name, error), of: confirmedAt }),
    );
  };
  const tryNow = () => {
    setRun("pending");
    actions.tryNow(name).then(
      (answer) => setRun({ ran: answer }),
      (error: unknown) => setRun({ why: messageOf(error) }),
    );
  };

  return (
    <li className="program" data-waits={waits(program)}>
      <h3>{name}</h3>
      <p className="program-said">{said}</p>
      {file !== null && name !== LIST && (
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
            isPending={run === "pending"}
            isDisabled={stopping === "pending"}
            onPress={tryNow}
          >
            Try
          </Button>
        )}
        {program.confirmation !== null && mayAct && (
          <Button
            aria-label={`${words.button}, ${name}`}
            isPending={stopping === "pending"}
            onPress={stop}
          >
            {words.button}
          </Button>
        )}
      </div>
      <Refused by={refused} />
      <Refused by={run} />
      <div role="status">{ran !== null && <p>{tried(ran)}</p>}</div>
      {ran !== null && (
        <>
          <Output label="Output" text={ran.stdout} />
          <Output label="Errors" text={ran.stderr} />
        </>
      )}
      <ProgramSheet name={name} mayAct={mayAct} isOpen={isOpen} onOpenChange={setOpen} />
    </li>
  );
}

/** Why a Stop didn't work, or that nobody knows: a lost answer has no code of the daemon's. */
function notStopped(name: string, error: unknown): string {
  const { refused, unknown } = stopWords(name);
  return `${typeof refusalOf(error).code === "string" ? refused : unknown}: ${messageOf(error)}`;
}

/** Why a Try or a Stop didn't happen, if it was refused. */
function Refused({ by }: { by: Tried | Stopping | null }) {
  if (by === null || by === "pending" || !("why" in by)) return null;
  return (
    <p role="alert" className="settings-problem">
      {by.why}
    </p>
  );
}

function Output({ label, text }: { label: string; text: string }) {
  const scroll = useScrollFocus();
  if (text === "") return null;
  return (
    <div className="program-output" role="group" aria-label={label} {...scroll}>
      <pre className="program-text">{text}</pre>
    </div>
  );
}

/** Each opens to the id of its device, as `bazhen devices revoke` takes it whole. */
function Latest({
  changes,
  words,
}: {
  changes: readonly ProgramChangeRow[];
  words: ReturnType<typeof stopWords>;
}) {
  return (
    <>
      <h3>{words.latest}</h3>
      <p>
        If you didn&apos;t make one of these, press {words.button}, then run{" "}
        <code>bazhen devices revoke &lt;id&gt;</code>. Open its line for the id.
      </p>
      <ul className="programs-changes">
        {changes.map(({ id, name, stopped, at, deviceId, deviceName, devicePairedAt }) => (
          <li key={id}>
            <details>
              <summary>
                {changeOf(name, stopped)} on {deviceName}, {when(at)}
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
