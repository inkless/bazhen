import type { HarnessId, PermissionMode } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { SegmentedControl } from "@bazhen/web-ui/SegmentedControl.tsx";
import { useId, useState } from "react";
import {
  type Conversation,
  type LastConversation,
  useLastConversation,
} from "../../subjects/conversations.ts";
import { since } from "../fleet/line.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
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

const titleOf = ({ title }: Conversation) => title ?? "untitled";

/** What a new agent may go on from in the folder, or why it can't. */
function wordsOf(cwd: string, continued: Conversation | null, found: LastConversation): string {
  if (continued !== null) {
    return `Goes on from a copy of: ${titleOf(continued)}. The original stays as it is.`;
  }
  if (cwd === "") return "Give a directory to go on from a conversation in it.";
  if (found.status === "reading") return "Looking for past conversations…";
  if (found.status === "failed") {
    return `Couldn't read the past conversations: ${failureOf(found.error)}`;
  }
  if (found.last === null) return "This directory has no past conversation to go on from.";
  const passed = since(found.last.updatedAt, found.readAt);
  const when = passed === "now" ? "just now" : `${passed} ago`;
  return `The last one: ${titleOf(found.last)}, ${when}.`;
}

interface ConversationFieldProps {
  readonly harness: HarnessId;
  /** The folder the agent will start in; empty until it is known. */
  readonly cwd: string;
  /** The conversation to go on from, or null to start afresh. */
  readonly continued: Conversation | null;
  readonly isDisabled: boolean;
  readonly onContinue: (conversation: Conversation | null) => void;
}

/** Whether to go on from the folder's last conversation, which is asked for as this is drawn. */
function ConversationField(props: ConversationFieldProps) {
  const { harness, cwd, continued, isDisabled, onContinue } = props;
  const found = useLastConversation(harness, cwd);
  const last = continued ?? (found.status === "ready" ? found.last : null);
  return (
    <div className="start-agent-field">
      <span aria-hidden="true" className="start-agent-label">
        Conversation
      </span>
      <SegmentedControl
        mode="radio"
        label="Conversation"
        items={[
          { id: "fresh", label: "Start fresh", isDisabled },
          { id: "last", label: "Continue the last one", isDisabled: isDisabled || last === null },
        ]}
        selected={continued === null ? "fresh" : "last"}
        onSelect={(chosen) => onContinue(chosen === "last" ? last : null)}
      />
      <p role="status" className="start-agent-hint start-agent-found">
        {wordsOf(cwd, continued, found)}
      </p>
    </div>
  );
}

interface MoreFieldProps extends ConversationFieldProps {
  /** The mode chosen, or null to name none, which leaves it to how the harness is set up. */
  readonly mode: PermissionMode | null;
  readonly onMode: (mode: PermissionMode | null) => void;
}

/** What few starts need to choose, folded away until asked for. */
export function MoreField({ mode, onMode, ...conversation }: MoreFieldProps) {
  const { harness, isDisabled } = conversation;
  const [isOpen, setIsOpen] = useState(false);
  const id = useId();
  return (
    <div className="start-agent-more">
      {/* Its words say what it does next, so it has no state to read out against them. */}
      <Button
        size="sm"
        variant="quiet"
        {...(isOpen
          ? { "aria-label": "Fewer options: hide permissions and past conversation" }
          : {})}
        onPress={() => setIsOpen((open) => !open)}
      >
        {isOpen ? "Fewer options" : "More: permissions, past conversation"}
      </Button>
      {isOpen && (
        <div ref={showWhole} className="start-agent-options">
          <div className="start-agent-field">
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
          <ConversationField {...conversation} />
        </div>
      )}
    </div>
  );
}
