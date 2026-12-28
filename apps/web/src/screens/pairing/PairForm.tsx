import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, type SubmitEvent, useId, useState } from "react";
import { useConnection } from "../../subjects/connection.ts";
import { usePairing } from "../../subjects/pairing.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import "./pairing.css";

/** The most the daemon takes of each field (`PairRequest`). */
const LONGEST = { code: 32, name: 64 };

/** Said by a form drawn again after its code was taken, as another code alone would go the same way. */
const STILL_REFUSED =
  "Bazhen took that code but still refuses this browser. Reload this page before you use another code.";

/** Why a browser that was paired is asked again. */
const AGAIN = {
  new: null,
  removed: "This browser is no longer paired: it was removed, or wasn't used for 30 days.",
  here: "This browser was paired on Bazhen's own computer, which counts only there. Pair it again from here.",
} as const;

/** Why the daemon didn't pair this browser, in words that say what to do next. */
function whyNot(error: unknown): ReactNode {
  switch (refusalOf(error).code) {
    case "pairing_failed":
      return (
        <>
          That code is wrong, used or expired. Run <code>bazhen devices pair</code> again for a new
          one.
        </>
      );
    case "origin_not_allowed":
      return "Bazhen doesn't accept pairing from this address.";
    default:
      return error instanceof Error ? error.message : String(error);
  }
}

export interface PairFormProps {
  /** The element its title is: `h1` where it is the page. */
  readonly title: "h1" | "h3";
  readonly onPaired?: () => void;
}

/** Where the code that `bazhen devices pair` prints is entered. */
export function PairForm({ title: Title, onPaired }: PairFormProps) {
  const pair = usePairing();
  const { stillRefused, unpairedAs } = useConnection();
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [problem, setProblem] = useState<ReactNode>(null);
  const [pending, setPending] = useState(false);
  const id = useId();
  const said = problem ?? (stillRefused && !pending ? STILL_REFUSED : null);
  const again = AGAIN[unpairedAs];

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (pending) return;
    setPending(true);
    setProblem(null);
    pair(code, name)
      .then(onPaired)
      .catch((error: unknown) => setProblem(whyNot(error)))
      .finally(() => setPending(false));
  };

  return (
    <form className="pairing-form" aria-labelledby={`${id}-title`} onSubmit={submit}>
      <Title id={`${id}-title`}>Pair this browser</Title>
      {again !== null && <p>{again}</p>}
      <p>
        Run <code>bazhen devices pair</code> in a terminal on the computer Bazhen runs on, then
        enter the code it prints.
      </p>
      <label className="pairing-field">
        Code
        <input
          autoFocus
          className="pairing-code"
          value={code}
          placeholder="ABCDE-FGHIJ"
          required
          maxLength={LONGEST.code}
          readOnly={pending}
          aria-invalid={problem !== null}
          aria-describedby={said === null ? undefined : `${id}-problem`}
          autoComplete="one-time-code"
          autoCapitalize="characters"
          autoCorrect="off"
          spellCheck={false}
          onChange={(event) => setCode(event.target.value)}
        />
      </label>
      <label className="pairing-field">
        Device name
        <input
          value={name}
          placeholder="Browser"
          maxLength={LONGEST.name}
          readOnly={pending}
          autoComplete="off"
          onChange={(event) => setName(event.target.value)}
        />
      </label>
      {said !== null && (
        <p id={`${id}-problem`} className="pairing-problem" role="alert">
          {said}
        </p>
      )}
      <Button type="submit" variant="primary" isPending={pending}>
        Pair
      </Button>
    </form>
  );
}
