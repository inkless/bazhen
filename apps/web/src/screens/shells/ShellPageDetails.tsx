import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { PageMessage } from "../../shell/PageMessage.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import { type ShellRow, useShell, useShellActions } from "../../subjects/shells.ts";
import { useClock } from "../live.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { useShellAttempts, useShellClose } from "./close.ts";
import { useLeaveClosed } from "./leave.ts";
import { ShellDetails, type ShellDetailsProps } from "./ShellDetails.tsx";

const TICK_MS = 30_000;

type Props = {
  id: string;
  /** Pins the clock how long it has been open is counted to. */
  now?: number;
};

/** The Details of the shell `id` names, live: each shell's are its own, a name half typed too. */
export const ShellPageDetails = (props: Props) => <OneShell key={props.id} {...props} />;

/** The row as Details reads it. */
const detailsOf = (row: ShellRow): ShellDetailsProps["shell"] => ({
  ...row,
  program: row.foreground?.command ?? null,
  agent:
    row.linkedAgentId === null
      ? null
      : { id: row.linkedAgentId, label: row.linkedAgentLabel ?? "The agent it was opened beside" },
});

function OneShell({ id, now }: Props) {
  const live = useShell(id);
  const clock = useClock(TICK_MS, now);
  const actions = useShellActions();
  const attempt = useShellAttempts();
  const close = useShellClose(attempt);
  useLeaveClosed(id, live.status === "loading" ? undefined : live.data);
  if (live.status === "loading") return <Skeleton label="Loading the shell's details" />;
  // The page beside this says why there is no shell.
  if (!live.data) return <PageMessage title="No details to show." />;
  const row = live.data;
  return (
    <ShellDetails
      shell={detailsOf(row)}
      now={clock}
      onRename={(name) =>
        attempt(
          "Rename",
          row.label,
          () => actions.rename(row, actions.newKey(), name),
          (error) =>
            refusalOf(error).code === "invalid_request" ? { answer: failureOf(error) } : undefined,
        )
      }
      onClose={(confirmed) => close(row, confirmed)}
    />
  );
}
