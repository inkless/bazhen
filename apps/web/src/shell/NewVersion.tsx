import "./new-version.css";
import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { Popover } from "@bazhen/web-ui/Popover.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { useRef, useState } from "react";
import { type Update, useUpdateActions } from "../subjects/updates.ts";
import { CommandToCopy } from "./CommandToCopy.tsx";
import { dayWord, versionWord } from "./new-version-words.ts";
import { useSizeClass } from "./size.ts";
import { useToast } from "./toasts.tsx";

const COMMAND = "update command";

/** What is new in a version, and how the person gets it on the computer Bazhen runs on. */
function News({ update }: { readonly update: Update }) {
  const { news, command, page } = update;
  return (
    <div className="new-version">
      {news.length > 0 && (
        <ul>
          {/* Two lines may say the same. */}
          {news.map((line, n) => (
            <li key={`${n} ${line}`}>{line}</li>
          ))}
        </ul>
      )}
      <a href={page} target="_blank" rel="noopener noreferrer">
        All changes on GitHub
      </a>
      {command !== null && (
        <div className="new-version-how">
          <p>On Bazhen&apos;s computer, run</p>
          <CommandToCopy command={command} name={COMMAND} place="What's new" />
          <p>
            Then restart Bazhen: <code>bazhen stop</code>, then <code>bazhen start</code>. Agents
            keep running.
          </p>
        </div>
      )}
    </div>
  );
}

/** What's new, which opens under its words, and as a sheet from the bottom of a phone. */
export function WhatsNew({ update }: { readonly update: Update }) {
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const isPhone = useSizeClass() === "compact";
  const shown = {
    title: `Bazhen ${versionWord(update.version)}, ${dayWord(update.date)}`,
    isOpen,
    onOpenChange: setOpen,
    children: <News update={update} />,
  };
  return (
    <>
      <Button ref={button} variant="link" onPress={() => setOpen(true)}>
        What&apos;s new
      </Button>
      {isPhone ? <Sheet side="bottom" {...shown} /> : <Popover under={button} {...shown} />}
    </>
  );
}

/**
 * The quiet line that a newer Bazhen is here: what is new in it, and, where there is one, the command
 * that gets it, which a phone has in What's new alone. Closed, it stays so on every device until there
 * is one newer still.
 */
export function NewVersionLine({ update }: { readonly update: Update }) {
  const { close } = useUpdateActions();
  const { show } = useToast();
  const { version, command } = update;
  const closeIt = () => {
    close(version).catch(() => show("The line wasn't closed. Try again.", { failure: true }));
  };
  return (
    <div className="bz-shell-banner">
      <Icon name="info" size="sm" />
      <span className="bz-shell-banner-said">
        Bazhen {versionWord(version)} is here. <WhatsNew update={update} />
      </span>
      {command !== null && (
        <span className="bz-shell-banner-more">
          <CommandToCopy command={command} name={COMMAND} place="What's new" keepsFocus />
        </span>
      )}
      <IconButton size="sm" icon="x" aria-label="Close" preventFocusOnPress onPress={closeIt} />
    </div>
  );
}
