import { Button } from "@bazhen/web-ui/Button.tsx";
import type { Ref } from "react";
import type { ShellNoticeWords } from "./notice.ts";
import "./shell-notice.css";

export type ShellNoticeProps = {
  words: ShellNoticeWords;
  /** What the person can do about it, the likeliest first. */
  acts: readonly { label: string; onPress: () => void }[];
  /** An action is on its way, so another can't be sent. */
  pending: boolean;
  ref?: Ref<HTMLDivElement>;
};

/**
 * The strip over a shell's terminal. It isn't a live region: a countdown in its text would be read
 * at every second, so who draws it says its title in one.
 */
export const ShellNotice = ({
  words: { tone, title, text, command },
  acts,
  pending,
  ref,
}: ShellNoticeProps) => (
  <div ref={ref} className="shell-notice" data-tone={tone}>
    <p>
      {title !== "" && <strong>{`${title} `}</strong>}
      {text}
      {command !== undefined && <code>{command}</code>}
    </p>
    {acts.length > 0 && (
      <div className="shell-notice-offers">
        {acts.map(({ label, onPress }, i) => (
          <Button
            key={label}
            size="sm"
            variant={i === 0 ? "primary" : "secondary"}
            isDisabled={pending}
            onPress={onPress}
          >
            {label}
          </Button>
        ))}
      </div>
    )}
  </div>
);
