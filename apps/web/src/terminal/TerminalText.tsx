import { Button } from "@bazhen/web-ui/Button.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { use, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { BufferText } from "./buffer-text.ts";
import { AFTER_LIFT_MS } from "./hold-to-paste.ts";
import { CopyContext } from "./streams.ts";
import { takenWords } from "./words.ts";

interface TerminalTextProps {
  readonly taken: BufferText;
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** A terminal's text as the page's own, to select with a phone's handles or copy whole. */
export const TerminalText = ({ taken, isOpen, onOpenChange }: TerminalTextProps) => (
  <Sheet side="bottom" title="Terminal text" isOpen={isOpen} onOpenChange={onOpenChange}>
    <Taken {...taken} />
  </Sheet>
);

/** The sheet's body, drawn afresh at each opening. */
function Taken(taken: BufferText) {
  const { text, pressed } = taken;
  const copy = use(CopyContext);
  const shown = useRef<HTMLPreElement>(null);
  const selection = useRef<Selected | null>(null);
  const [selected, setSelected] = useState("");
  /** The last text a press was to copy, and whether it was. */
  const [tried, setTried] = useState<{ text: string; isCopied: boolean } | null>(null);

  // The body alone: `scrollIntoView` would also scroll the sheet, which slides by scrolling.
  useLayoutEffect(() => {
    const body = shown.current?.parentElement;
    if (!body) return;
    body.scrollTop = body.scrollHeight;
    const written = shown.current?.firstChild;
    if (pressed === undefined || !written) return;
    const word = document.createRange();
    word.setStart(written, pressed.start);
    word.setEnd(written, pressed.end);
    // In the middle, clear of the sheet's foot. As a keyboard goes the sheet grows at its end, which
    // leaves the line where it is.
    const [line, seen] = [placeOf(word), body.getBoundingClientRect()];
    if (line.height > 0)
      body.scrollTop += line.top + line.height / 2 - (seen.top + seen.height / 2);
    // For the phone's own handles and Copy.
    if (!word.collapsed) select(word);
  }, [pressed]);
  useEffect(() => {
    if (shown.current === null) return undefined;
    const now = keepSelected(shown.current, setSelected);
    selection.current = now;
    return () => now.detach();
  }, []);

  const words = takenWords(taken);
  const canCopy = copy !== null && text !== "";
  // What was copied is no longer what the button copies once something else is selected.
  const copied = tried?.text === (selected || text) ? tried.isCopied : null;
  return (
    <>
      <pre ref={shown} className="terminal-text">
        {text}
      </pre>
      {(canCopy || words !== null) && (
        <div className="terminal-text-foot">
          {copied === false ? (
            <p role="alert">It wasn't copied. Select the text and copy it from there.</p>
          ) : (
            words !== null && <p>{words}</p>
          )}
          {canCopy && (
            <Button
              variant="primary"
              icon={copied === true ? "check" : "copy"}
              preventFocusOnPress
              // The tap itself may clear the selection, before the press or after it.
              onPressStart={() => selection.current?.hold(true)}
              onPressEnd={() => selection.current?.hold(false)}
              onPress={() => {
                const wanted = selected || text;
                // First, as Safari allows a copy only while it handles the tap.
                copy(wanted).then(
                  () => setTried({ text: wanted, isCopied: true }),
                  () => setTried({ text: wanted, isCopied: false }),
                );
              }}
            >
              {copied === true ? "Copied" : selected === "" ? "Copy all" : "Copy selected"}
            </Button>
          )}
          <LiveStatus text={copied === true ? "Copied" : ""} />
        </div>
      )}
    </>
  );
}

/** Where `word` is drawn. No character has no place in Chromium: a blank line's end has its own. */
function placeOf(word: Range): DOMRect {
  const drawn = word.cloneRange();
  if (word.collapsed && word.endOffset < (word.endContainer.nodeValue ?? "").length) {
    drawn.setEnd(word.endContainer, word.endOffset + 1);
  }
  return drawn.getBoundingClientRect();
}

const select = ({ startContainer, startOffset, endContainer, endOffset }: Range) =>
  getSelection()?.setBaseAndExtent(startContainer, startOffset, endContainer, endOffset);

interface Selected {
  /** Keeps the selection through a press, from when it starts until just after it ends. */
  hold(isPressed: boolean): void;
  detach(): void;
}

/**
 * Tells `changed` of what is selected in `text`, and selects it again where the person didn't clear
 * it: as a press that is held clears it, and as its dialog is focused. Half a second after React
 * Aria focuses a dialog it takes the focus away and gives it back, for VoiceOver, and Safari drops
 * the selection with it.
 */
function keepSelected(text: HTMLElement, changed: (selected: string) => void): Selected {
  let last: Range | null = null;
  /** What was selected as focus went nowhere, until it comes back. */
  let dropped: Range | null = null;
  let heldUntil = 0;
  const read = () => {
    const now = selectedIn(text);
    if (now === null && last !== null && performance.now() < heldUntil) {
      select(last);
      return;
    }
    last = now;
    changed(now?.toString() ?? "");
  };
  const left = ({ relatedTarget }: FocusEvent) => {
    // The browser says that the selection changed only after this.
    dropped = relatedTarget === null ? last : null;
  };
  const focused = () => {
    if (dropped !== null && getSelection()?.isCollapsed !== false) select(dropped);
    dropped = null;
  };
  const listening = new AbortController();
  const { signal } = listening;
  const dialog = text.closest<HTMLElement>("[role=dialog]");
  document.addEventListener("selectionchange", read, { signal });
  dialog?.addEventListener("focusout", left, { signal });
  dialog?.addEventListener("focusin", focused, { signal });
  // The word that was pressed is selected by now.
  read();
  return {
    hold(isPressed) {
      heldUntil = isPressed ? Number.POSITIVE_INFINITY : performance.now() + AFTER_LIFT_MS;
    },
    detach: () => listening.abort(),
  };
}

/** The part of the selection in `text`, or null where none of it is. */
function selectedIn(text: HTMLElement): Range | null {
  const selection = getSelection();
  const range = selection?.rangeCount ? selection.getRangeAt(0).cloneRange() : null;
  if (range === null || !range.intersectsNode(text)) return null;
  // A handle can be dragged past the text, to the words under it.
  if (!text.contains(range.startContainer)) range.setStart(text, 0);
  if (!text.contains(range.endContainer)) range.setEnd(text, text.childNodes.length);
  return range.toString() === "" ? null : range;
}
