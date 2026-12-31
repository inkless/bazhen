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
import { failureOf } from "../../subjects/refusal.ts";
import { EffortField, type EffortFieldProps } from "./EffortField.tsx";
import { showWhole } from "./fields.tsx";
import { ModelField, type ModelFieldProps } from "./ModelField.tsx";
import { harnessName } from "../agent/agent.ts";

/** What each harness may be asked to let its agent do unasked. */
const MODES: Readonly<
  Record<HarnessId, readonly { readonly id: PermissionMode; readonly label: string }[]>
> = {
  "claude-code": [
    { id: "ask", label: "Ask first" },
    { id: "acceptEdits", label: "Accept edits" },
    { id: "auto", label: "Auto" },
    { id: "plan", label: "Plan only" },
  ],
  codex: [
    { id: "ask", label: "Ask" },
    { id: "auto", label: "Auto" },
    { id: "readOnly", label: "Read-only" },
  ],
  opencode: [
    { id: "ask", label: "Ask first" },
    { id: "acceptEdits", label: "Accept edits" },
    { id: "plan", label: "Plan only" },
  ],
};

/** What Default lets an agent of `harness` do, and what the other choices leave open. */
const defaultWords = (harness: HarnessId): string =>
  harness === "opencode"
    ? "Default is your own opencode settings, which may allow more than Claude Code's Auto does. With any other choice, what you always allowed in opencode still runs unasked."
    : `Default follows how ${harnessName(harness)} is set up, which may not ask first.`;

/** Whether Bazhen can start an agent of `harness` on a past conversation. */
const canContinue = (harness: HarnessId) => harness !== "opencode";

/** The words for `mode` in `harness`. */
export const modeName = (harness: HarnessId, mode: PermissionMode) =>
  MODES[harness].find(({ id }) => id === mode)?.label;

/** The most characters of a title shown: about two lines with the words around it, on a phone. */
const TITLE_MAX = 80;

function titleOf({ title }: Conversation): string {
  if (title === null) return "untitled";
  const characters = Array.from(title);
  if (characters.length <= TITLE_MAX) return title;
  return `${characters
    .slice(0, TITLE_MAX - 1)
    .join("")
    .trimEnd()}…`;
}

/** What a new agent may go on from in the folder, or why it can't. */
function wordsOf({ cwd, continued }: ConversationFieldProps, found: LastConversation): string {
  if (continued !== null) {
    return `Goes on from a copy of: ${titleOf(continued)}`;
  }
  if (cwd === "") return "Give a directory to go on from a conversation in it.";
  if (found.status === "reading") return "Looking for past conversations…";
  if (found.status === "failed") {
    return `Couldn't read the past conversations: ${failureOf(found.error)}`;
  }
  if (found.last === null && found.hasHeld) {
    return "An agent is on each of this directory's past conversations.";
  }
  if (found.last === null) return "Nothing to continue in this directory yet.";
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
  const id = useId();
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
        describedBy={id}
        items={[
          { id: "fresh", label: "Start fresh", isDisabled },
          { id: "last", label: "Continue the last one", isDisabled: isDisabled || last === null },
        ]}
        selected={continued === null ? "fresh" : "last"}
        onSelect={(chosen) => onContinue(chosen === "last" ? last : null)}
      />
      <p id={id} role="status" className="start-agent-hint start-agent-found">
        {wordsOf(props, found)}
      </p>
    </div>
  );
}

interface MoreFieldProps
  extends
    Omit<ConversationFieldProps, "harness">,
    Omit<ModelFieldProps, "isContinued" | "hasEffort">,
    Pick<EffortFieldProps, "offered" | "effort" | "onEffort"> {
  /** How many conversations picked had gone when a start named them: each has the last read again. */
  readonly gone: number;
  /** The mode chosen, or null to name none, which leaves it to how the harness is set up. */
  readonly mode: PermissionMode | null;
  readonly onMode: (mode: PermissionMode | null) => void;
}

/** What few starts need to choose, folded away until asked for. */
export function MoreField({
  mode,
  onMode,
  startWith,
  models,
  model,
  onModel,
  offered,
  effort,
  onEffort,
  gone,
  ...conversation
}: MoreFieldProps) {
  const { harness, launcher } = startWith;
  const { isDisabled } = conversation;
  const isContinued = conversation.continued !== null;
  const [isOpen, setIsOpen] = useState(false);
  const id = useId();
  const continues = canContinue(harness);
  // opencode takes an effort only with some models, and a launcher's say none: neither is promised.
  const start = launcher === null && harness !== "opencode" ? "model, effort" : "model";
  return (
    <div className="start-agent-more">
      {/* Its words say what it does next, so it has no state to read out against them. */}
      <Button
        size="sm"
        variant="quiet"
        {...(isOpen
          ? {
              "aria-label": continues
                ? `Fewer options: hide ${start}, permissions and past conversation`
                : `Fewer options: hide ${start} and permissions`,
            }
          : {})}
        onPress={() => setIsOpen((open) => !open)}
      >
        {isOpen
          ? "Fewer options"
          : continues
            ? `More: ${start}, permissions, past conversation`
            : `More: ${start}, permissions`}
      </Button>
      {isOpen && (
        <div ref={showWhole} className="start-agent-options">
          <ModelField
            startWith={startWith}
            models={models}
            model={model}
            isContinued={isContinued}
            hasEffort={offered !== null && offered.efforts.length > 0}
            isDisabled={isDisabled}
            onModel={onModel}
          />
          <EffortField
            startWith={startWith}
            model={model?.id ?? null}
            offered={offered}
            effort={effort}
            isContinued={isContinued}
            isDisabled={isDisabled}
            onEffort={onEffort}
          />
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
              {defaultWords(harness)}
            </p>
          </div>
          {continues && <ConversationField key={gone} harness={harness} {...conversation} />}
        </div>
      )}
    </div>
  );
}
