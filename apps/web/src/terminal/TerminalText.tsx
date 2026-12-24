import { Button } from "@bazhen/web-ui/Button.tsx";
import { LiveStatus } from "@bazhen/web-ui/LiveStatus.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { use, useLayoutEffect, useRef, useState } from "react";
import type { BufferText } from "./buffer-text.ts";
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
  const { text } = taken;
  const copy = use(CopyContext);
  const shown = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState<"yes" | "refused" | null>(null);

  // The body alone: `scrollIntoView` would also scroll the sheet, which slides by scrolling.
  useLayoutEffect(() => {
    const body = shown.current?.parentElement;
    if (body) body.scrollTop = body.scrollHeight;
  }, []);

  const words = takenWords(taken);
  const canCopy = copy !== null && text !== "";
  return (
    <>
      <pre ref={shown} className="terminal-text">
        {text}
      </pre>
      {(canCopy || words !== null) && (
        <div className="terminal-text-foot">
          {copied === "refused" ? (
            <p role="alert">It wasn't copied. Select the text and copy it from there.</p>
          ) : (
            words !== null && <p>{words}</p>
          )}
          {canCopy && (
            <Button
              variant="primary"
              icon={copied === "yes" ? "check" : "copy"}
              onPress={() => {
                // First, as Safari allows a copy only while it handles the tap.
                copy(text).then(
                  () => setCopied("yes"),
                  () => setCopied("refused"),
                );
              }}
            >
              {copied === "yes" ? "Copied" : "Copy all"}
            </Button>
          )}
          <LiveStatus text={copied === "yes" ? "Copied" : ""} />
        </div>
      )}
    </>
  );
}
