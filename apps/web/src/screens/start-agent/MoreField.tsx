import type { HarnessId, PermissionMode } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { useId, useState } from "react";
import { harnessName } from "../agent/agent.ts";

/** What each harness may be asked to let its agent do unasked. */
const MODES: Readonly<
  Record<HarnessId, readonly { readonly id: PermissionMode; readonly label: string }[]>
> = {
  "claude-code": [
    { id: "ask", label: "Ask first" },
    { id: "acceptEdits", label: "Accept edits" },
    { id: "plan", label: "Plan only" },
  ],
  codex: [
    { id: "ask", label: "Ask" },
    { id: "auto", label: "Auto" },
    { id: "readOnly", label: "Read-only" },
  ],
};

/** The words for `mode` in `harness`. */
export const modeName = (harness: HarnessId, mode: PermissionMode) =>
  MODES[harness].find(({ id }) => id === mode)?.label;

/** Brings what was just unfolded into view, as it is drawn past the end of a form that is full. */
const showWhole = (element: HTMLElement | null) => element?.scrollIntoView({ block: "nearest" });

interface MoreFieldProps {
  readonly harness: HarnessId;
  /** The mode chosen, or null to name none, which leaves it to how the harness is set up. */
  readonly mode: PermissionMode | null;
  readonly isDisabled: boolean;
  readonly onMode: (mode: PermissionMode | null) => void;
}

/** What few starts need to choose, folded away until asked for. */
export function MoreField({ harness, mode, isDisabled, onMode }: MoreFieldProps) {
  const [isOpen, setIsOpen] = useState(false);
  const id = useId();
  return (
    <div className="start-agent-more">
      {/* Its words say what it does next, so it has no state to read out against them. */}
      <Button size="sm" variant="quiet" onPress={() => setIsOpen((open) => !open)}>
        {isOpen ? "Fewer options" : "More: permissions"}
      </Button>
      {isOpen && (
        <div ref={showWhole} className="start-agent-field">
          <span aria-hidden="true" className="start-agent-label">
            Permissions
          </span>
          <SegmentedControl
            mode="radio"
            label="Permissions"
            describedBy={id}
            items={[{ id: "default" as const, label: "Default" }, ...MODES[harness]].map(
              (item) => ({ ...item, isDisabled }),
            )}
            selected={mode ?? "default"}
            onSelect={(chosen) => onMode(chosen === "default" ? null : chosen)}
          />
          <p id={id} className="start-agent-hint">
            Default follows how {harnessName(harness)} is set up, which may not ask first.
          </p>
        </div>
      )}
    </div>
  );
}
