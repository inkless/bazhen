import { Button } from "@bazhen/web-ui/Button.tsx";
import { useScrollFocus } from "@bazhen/web-ui/scroll-focus.ts";
import { type RefObject, useRef, useState } from "react";
import {
  type ProgramChangeRow,
  type ProgramRow,
  type TryProgramResponse,
  useProgramActions,
  usePrograms,
  waits,
} from "../../subjects/programs.ts";
import { PairFirst, ProgramSheet } from "./ProgramSheet.tsx";
import { messageOf, standing, tried, when } from "./program-words.ts";
import "./programs.css";

const NONE = { problem: null, mayAct: true, programs: [], changes: [] };

/** The programs the person lets Bazhen run, drawn once one is named or was ever confirmed. */
export function Programs() {
  const read = usePrograms();
  const heading = useRef<HTMLHeadingElement>(null);
  if (read.status === "loading") return null;
  const { problem, mayAct, programs, changes } = read.data ?? NONE;
  const failed = read.status === "error" ? read.error.message : null;
  if (failed === null && problem === null && programs.length === 0 && changes.length === 0) {
    return null;
  }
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
      {!mayAct && <PairFirst />}
      {programs.length > 0 && (
        <ul className="programs-list">
          {programs.map((program) => (
            <Program key={program.id} program={program} mayAct={mayAct} heading={heading} />
          ))}
        </ul>
      )}
      {changes.length > 0 && <Latest changes={changes} />}
    </section>
  );
}

/** What was last pressed on a program, and what came of it. */
type Act =
  | { readonly kind: "stop" | "try"; readonly state: "pending" }
  | { readonly kind: "stop" | "try"; readonly state: "refused"; readonly why: string }
  | { readonly kind: "try"; readonly state: "ran"; readonly ran: TryProgramResponse };

interface ProgramProps {
  readonly program: ProgramRow;
  readonly mayAct: boolean;
  /** Takes the focus from a button that goes once it has done its work. */
  readonly heading: RefObject<HTMLElement | null>;
}

function Program({ program, mayAct, heading }: ProgramProps) {
  const actions = useProgramActions();
  const [isOpen, setOpen] = useState(false);
  const [act, setAct] = useState<Act | null>(null);
  const { id: name, file, timeLimitSeconds } = program;
  const { said, read, runs } = standing(program);

  const start = (kind: Act["kind"], run: () => Promise<Act | null>) => {
    setAct({ kind, state: "pending" });
    run().then(setAct, (error: unknown) => {
      setAct({ kind, state: "refused", why: messageOf(error) });
    });
  };
  const stop = () =>
    start("stop", async () => {
      await actions.stop(name);
      heading.current?.focus();
      return null;
    });
  const tryNow = () =>
    start("try", async () => ({ kind: "try", state: "ran", ran: await actions.tryNow(name) }));

  const pending = act?.state === "pending" ? act.kind : null;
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
          <>
            <Button
              aria-label={`Try, ${name}`}
              isPending={pending === "try"}
              isDisabled={pending === "stop"}
              onPress={tryNow}
            >
              Try
            </Button>
            <Button aria-label={`Stop, ${name}`} isPending={pending === "stop"} onPress={stop}>
              Stop
            </Button>
          </>
        )}
      </div>
      {act?.state === "refused" && (
        <p role="alert" className="settings-problem">
          {act.why}
        </p>
      )}
      <div role="status">{act?.state === "ran" && <p>{tried(act.ran)}</p>}</div>
      {act?.state === "ran" && (
        <>
          <Output label="Output" text={act.ran.stdout} />
          <Output label="Errors" text={act.ran.stderr} />
        </>
      )}
      <ProgramSheet name={name} mayAct={mayAct} isOpen={isOpen} onOpenChange={setOpen} />
    </li>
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
function Latest({ changes }: { changes: readonly ProgramChangeRow[] }) {
  return (
    <>
      <h3>Latest confirmations and stops</h3>
      <p>
        If you didn&apos;t make one of these, stop the program, then run{" "}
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
