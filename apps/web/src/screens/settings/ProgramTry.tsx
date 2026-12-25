import { useScrollFocus } from "@bazhen/web-ui/scroll-focus.ts";
import { useState } from "react";
import type { TryProgramResponse } from "../../subjects/programs.ts";
import { messageOf, tried } from "./program-words.ts";

/** What came of the last Try. */
type Tried = "pending" | { readonly why: string } | { readonly ran: TryProgramResponse };

/** Tries by `tryNow`, once a press. */
export function useTry(tryNow: () => Promise<TryProgramResponse>) {
  const [run, setRun] = useState<Tried | null>(null);
  const start = () => {
    setRun("pending");
    tryNow().then(
      (ran) => setRun({ ran }),
      (error: unknown) => setRun({ why: messageOf(error) }),
    );
  };
  /** Forgets how the last one ended, but not one under way. */
  const clear = () => setRun((last) => (last === "pending" ? last : null));
  return { run, start, clear };
}

/** How a Try ended and what it printed, or why it was refused. */
export function TryOutcome({ run }: { readonly run: Tried | null }) {
  const ran = run !== null && run !== "pending" && "ran" in run ? run.ran : null;
  return (
    <>
      <Refused by={run} />
      <div role="status">{ran !== null && <p>{tried(ran)}</p>}</div>
      {ran !== null && (
        <>
          <Output label="Output" text={ran.stdout} />
          <Output label="Errors" text={ran.stderr} />
        </>
      )}
    </>
  );
}

/** Why a Try or a Stop didn't happen, if it was refused. */
export function Refused({ by }: { readonly by: Tried | { readonly why: string } | null }) {
  if (by === null || by === "pending" || !("why" in by)) return null;
  return (
    <p role="alert" className="settings-problem">
      {by.why}
    </p>
  );
}

function Output({ label, text }: { readonly label: string; readonly text: string }) {
  const scroll = useScrollFocus();
  if (text === "") return null;
  return (
    <div className="program-output" role="group" aria-label={label} {...scroll}>
      <pre className="program-text">{text}</pre>
    </div>
  );
}
