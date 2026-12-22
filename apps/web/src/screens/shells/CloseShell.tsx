import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { useEffect, useRef, useState } from "react";

export type CloseShellProps = {
  label: string;
  /** What runs in it, or null at its prompt. */
  program: string | null;
  /**
   * Closes it, ending `confirmed` alone if a program is named. It gives null once closed, or the
   * program found running that wasn't confirmed; the caller says any other failure itself, and
   * rejects.
   */
  onClose: (confirmed: string | null) => Promise<string | null>;
};

/**
 * Closes a shell: at once at its prompt, and asking first while a program runs, naming it. The
 * daemon refuses to end a program the person wasn't shown, and then the next close asks by its name.
 */
export function CloseShell({ label, program, onClose }: CloseShellProps) {
  const [pending, setPending] = useState(false);
  const [found, setFound] = useState<{ program: string; seen: string | null } | null>(null);
  const [asked, setAsked] = useState("");
  const actions = useRef<HTMLDivElement>(null);
  // The button pressed may be gone or disabled by the time a close comes to nothing, and focus with it.
  const [failures, setFailures] = useState(0);
  useEffect(() => {
    if (failures > 0 && document.activeElement === document.body) {
      actions.current?.querySelector("button")?.focus();
    }
  }, [failures]);
  // What was found stands until the page sees something else running, or nothing.
  if (found !== null && found.seen !== program) setFound(null);
  const refused = found?.program ?? null;
  const running = refused ?? program;
  const close = (confirmed: string | null) => {
    setPending(true);
    onClose(confirmed).then(
      (other) => {
        setPending(false);
        if (other === null) return;
        setFound({ program: other, seen: program });
        setFailures((count) => count + 1);
      },
      () => {
        setPending(false);
        setFailures((count) => count + 1);
      },
    );
  };
  return (
    <div ref={actions} className="shell-details-actions">
      {running === null ? (
        <Button isPending={pending} onPress={() => close(null)}>
          Close
        </Button>
      ) : (
        <ConfirmDialog
          isDisabled={pending}
          trigger="Close…"
          title={`Close ${label}?`}
          message={`${asked} is running in it, and ends with it.`}
          confirm="Close shell"
          destructive
          onOpen={() => setAsked(running)}
          onConfirm={() => close(asked)}
        />
      )}
      {refused !== null && <CloseRefused program={refused} />}
    </div>
  );
}

/** Why a shell wasn't closed: the program found running in it. */
export const CloseRefused = ({ program }: { program: string }) => (
  <p role="alert" className="shell-details-note">
    {`It wasn't closed: ${program} is running in it.`}
  </p>
);
