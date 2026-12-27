import { Button } from "@bazhen/web-ui/Button.tsx";
import type { LinkShown } from "./links.ts";
import { linkWords } from "./words.ts";

export interface LinkNoticeProps {
  readonly link: LinkShown;
  readonly onOpen: () => void;
}

/**
 * Where a link in a terminal leads, over the end of its screen that the link isn't at: while the
 * mouse is on it, or after a tap, with the button that opens it.
 */
export const LinkNotice = ({ link, onOpen }: LinkNoticeProps) => {
  const isAsked = link.by === "button";
  return (
    <div className="terminal-words terminal-link" data-low={link.isLow || undefined}>
      <p role={isAsked ? "status" : undefined}>{linkWords(link)}</p>
      {isAsked && (
        // A press leaves the terminal its focus, and the keyboard as it was.
        <Button size="sm" preventFocusOnPress onPress={onOpen}>
          Open
        </Button>
      )}
    </div>
  );
};
