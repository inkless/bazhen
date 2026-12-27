import type { Ref } from "react";
import { PanelButton } from "../../../shell/PanelButton.tsx";
import type { ChangesState } from "../../../subjects/changes.ts";

/** What Changes is called, with how many files changed once that has been read and is any. */
export function changesLabel(data: ChangesState["data"]): string {
  const count = data?.repositories.reduce((sum, { files }) => sum + files.length, 0) ?? 0;
  return count === 0 ? "Changes" : `Changes ${count}`;
}

export type ChangesButtonProps = Pick<ChangesState, "data"> & {
  isShown: boolean;
  onToggle: () => void;
  ref?: Ref<HTMLButtonElement>;
};

/** Shows and hides what an agent changed, from its line. */
export const ChangesButton = ({ data, isShown, onToggle, ref }: ChangesButtonProps) => (
  <PanelButton
    panel="Changes"
    icon="file-diff"
    label={changesLabel(data)}
    action="changes.toggle"
    isOpen={isShown}
    onToggle={onToggle}
    ref={ref}
  />
);
