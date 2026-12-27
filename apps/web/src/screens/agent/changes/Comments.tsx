import { Button } from "@bazhen/web-ui/Button.tsx";
import { TextArea } from "@bazhen/web-ui/TextArea.tsx";
import { type KeyboardEvent, useEffectEvent, useLayoutEffect, useRef } from "react";
import { AgentLabel } from "../../../subjects/agent-name.tsx";
import type { Comment, CommentDraft, Quoted } from "../../../subjects/comments.ts";
import { linesWord } from "./diff-lines.ts";
import { commentsWord, sentWords } from "./send-words.tsx";
import type { Sending } from "./sending.ts";

type Lines = Pick<Quoted, "first" | "last">;

/** How many of the lines a comment was on it shows once they are gone. */
const SHOWN = 3;

/** What a comment's lines said, where they don't show, and that they are gone if that is known. */
function Gone({ at: { quote }, isRead }: { at: Quoted; isRead: boolean }) {
  const more = quote.length - SHOWN;
  return (
    <div className="changes-gone">
      {isRead && <span>These lines have changed</span>}
      <pre>{quote.slice(0, SHOWN).join("\n")}</pre>
      {more > 0 && <span>{more === 1 ? "and 1 more line" : `and ${more} more lines`}</span>}
    </div>
  );
}

/** Whether focus is on nothing a person chose: on the page, or on the panel as it opened. */
const isFocusFree = ({ activeElement }: Document) =>
  activeElement === null || activeElement === document.body || activeElement.matches(".changes");

/**
 * Where a comment is written. It takes focus each time it is `asked` for, once, and where nothing
 * else has it, as when the panel is opened again or the field is scrolled back to.
 */
export function CommentField({
  draft: { at, text, editing },
  now,
  isRead,
  asked,
  takesFocus,
  onWrite,
  onAdd,
  onCancel,
}: {
  draft: CommentDraft;
  /** The lines as they are numbered now, or null where they aren't among its file's. */
  now: Lines | null;
  /** Whether its file's lines are there to look among. */
  isRead: boolean;
  /** How many times it was asked for. */
  asked: number;
  /** Whether that time is still to give it focus. */
  takesFocus: (asked: number) => boolean;
  onWrite: (text: string) => void;
  onAdd: () => void;
  onCancel: () => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  /** Whether the Enter that is down was pressed here, and not on the line this opened from. */
  const isOwnEnter = useRef(false);
  const show = useEffectEvent((time: number) => {
    isOwnEnter.current = false;
    if (takesFocus(time) || isFocusFree(document)) field.current?.focus({ preventScroll: true });
  });
  // Before the browser is given back its turn: iOS opens the keyboard only within the press.
  useLayoutEffect(() => show(asked), [asked]);
  const press = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      // Words are lost by the button that says so, never by a key pressed out of habit.
      if (text.trim() === "") onCancel();
      else onAdd();
    } else if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      if (text.trim() !== "") onAdd();
    } else if (event.key === "Enter") {
      if (!event.repeat) isOwnEnter.current = true;
      else if (!isOwnEnter.current) event.preventDefault();
    }
  };
  return (
    <div className="changes-field">
      {now === null && <Gone at={at} isRead={isRead} />}
      <TextArea
        ref={field}
        label={`Comment on ${linesWord(now ?? at)}`}
        value={text}
        onChange={onWrite}
        onKeyDown={press}
        rows={2}
      />
      <div className="changes-field-foot">
        <Button size="sm" variant="quiet" onPress={onCancel}>
          Cancel
        </Button>
        <Button size="sm" isDisabled={text.trim() === ""} onPress={onAdd}>
          {editing === null ? "Add comment" : "Save comment"}
        </Button>
      </div>
    </div>
  );
}

/** A comment that waits to be sent. */
export function CommentNote({
  comment: { at, text },
  now,
  isRead,
  onEdit,
  onRemove,
}: {
  comment: Comment;
  /** The lines as they are numbered now, or null where they aren't among its file's. */
  now: Lines | null;
  /** Whether its file's lines are there to look among. */
  isRead: boolean;
  onEdit: () => void;
  onRemove: () => void;
}) {
  const what = `the comment on ${linesWord(now ?? at)}`;
  return (
    <div className="changes-note">
      {now === null && <Gone at={at} isRead={isRead} />}
      <div className="changes-note-said">
        <span className="changes-note-text">{text}</span>
        <Button size="sm" variant="quiet" aria-label={`Edit ${what}`} onPress={onEdit}>
          Edit
        </Button>
        <Button size="sm" variant="quiet" aria-label={`Remove ${what}`} onPress={onRemove}>
          Remove
        </Button>
      </div>
    </div>
  );
}

/** Under the changes: how many comments wait, Send, and what came of the last send. */
export function CommentsBar({
  count,
  isKept,
  sending: { label, send, isOff, why, onSend },
}: {
  count: number;
  /** Whether this device stores them. */
  isKept: boolean;
  sending: Sending;
}) {
  const isSending = send?.status === "sending";
  return (
    <div className="changes-bar">
      <div className="changes-bar-said" role="status">
        {count > 0 && <span className="changes-count">{commentsWord(count)}</span>}
        {count === 0 && send?.status === "sent" && (
          <span className="changes-bar-why">{sentWords(send)}</span>
        )}
        {count > 0 && why !== null && <span className="changes-bar-why">{why}</span>}
        {!isKept && (
          <span className="changes-bar-why">
            This browser couldn't save your comments. They are lost when you close or reload this
            page.
          </span>
        )}
      </div>
      {count > 0 && (
        <Button variant="primary" isDisabled={isOff} isPending={isSending} onPress={onSend}>
          Send to <AgentLabel label={label} />
        </Button>
      )}
    </div>
  );
}
