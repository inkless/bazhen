import { type ReactNode, useCallback, useRef } from "react";
import { failedFor, stillClosing, useToast } from "../../shell/toasts.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import { type SeenShell, useShellActions } from "../../subjects/shells.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";

/** What a failure comes to that the caller answers itself; none leaves it to the toast. */
type Answers = (error: unknown) => { answer: string | null } | undefined;

/**
 * Runs the person's actions on a shell. A close that stands is said in a toast and gives null, as
 * one that is done. A failure its `answers` has nothing for is said in one too, and rejects. The
 * next action takes the toast away.
 */
export function useShellAttempts() {
  const { show, close } = useToast();
  const said = useRef<string>(undefined);
  return useCallback(
    async (what: string, whom: ReactNode, act: () => Promise<void>, answers: Answers) => {
      if (said.current !== undefined) close(said.current);
      try {
        await act();
        return null;
      } catch (error) {
        const { closing } = refusalOf(error);
        if (closing !== null) {
          said.current = show(...stillClosing(whom, closing));
          return null;
        }
        const known = answers(error);
        if (known !== undefined) return known.answer;
        said.current = show(failedFor(what, whom), {
          failure: true,
          detail: failureOf(error),
        });
        throw error;
      }
    },
    [show, close],
  );
}

/**
 * Closes a shell through `attempt`, ending `confirmed` alone if a program is named. It gives null
 * once the close is taken, or the program found running that wasn't confirmed.
 */
export function useShellClose(attempt: ReturnType<typeof useShellAttempts>) {
  const actions = useShellActions();
  return useCallback(
    (shell: SeenShell & { readonly label: string }, confirmed: string | null) =>
      attempt(
        "Close",
        shell.label,
        () => actions.close(shell, actions.newKey(), { confirmed }),
        (error) => {
          const { code, busy } = refusalOf(error);
          // Taken, though nothing yet proves the shell ended: its row goes on to say so.
          if (code === "server_unconfirmed") return { answer: null };
          const program = busy.find((found) => found.terminalId === shell.id)?.program;
          return code === "busy" && program !== undefined ? { answer: program } : undefined;
        },
      ),
    [actions, attempt],
  );
}
