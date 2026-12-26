import { Button } from "@bazhen/web-ui/Button.tsx";
import type { Uncopied } from "./clipboard-write.ts";
import { uncopiedWords } from "./words.ts";

export interface UncopiedNoticeProps {
  readonly uncopied: Uncopied;
  readonly onCopy: () => void;
  /** Puts focus in the terminal. */
  readonly toTerminal: () => void;
}

/** What a program copied that didn't reach the clipboard, over the top of its terminal's screen: a prompt is at the foot. */
export const UncopiedNotice = ({ uncopied, onCopy, toTerminal }: UncopiedNoticeProps) => (
  <div className="terminal-words terminal-uncopied">
    <p role="status">{uncopiedWords(uncopied)}</p>
    {uncopied !== "too long" && uncopied.canCopy && (
      <Button
        size="sm"
        icon="copy"
        // The terminal keeps its focus. A key's press had it here, on a button about to go.
        preventFocusOnPress
        onPress={({ pointerType }) => {
          onCopy();
          if (pointerType === "keyboard" || pointerType === "virtual") toTerminal();
        }}
      >
        Copy
      </Button>
    )}
  </div>
);
