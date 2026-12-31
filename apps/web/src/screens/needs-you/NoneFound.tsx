import type { NoneFound as Found } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { useState } from "react";
import { useLookAgain } from "../../subjects/launchers.ts";
import { failureOf } from "../../subjects/refusal.ts";

const STILL_NONE =
  "Still none found. Does claude, codex or opencode start in a new terminal there?";

/** Each maker's own page on installing its program. */
const MAKERS = {
  claude: { name: "Claude Code", page: "https://code.claude.com/docs/en/setup" },
  codex: { name: "Codex", page: "https://developers.openai.com/codex/cli" },
  opencode: { name: "opencode", page: "https://opencode.ai/docs/" },
};

function Maker({ of }: { of: keyof typeof MAKERS }) {
  const { name, page } = MAKERS[of];
  return (
    <a href={page} target="_blank" rel="noopener noreferrer">
      {name}
    </a>
  );
}

const Makers = () => (
  <>
    <Maker of="claude" />, <Maker of="codex" /> or <Maker of="opencode" />
  </>
);

/** `why` as a sentence of its own: the daemon's words begin small and end without a stop. */
const sentence = (why: string) =>
  `${why.charAt(0).toUpperCase()}${why.slice(1)}${why.endsWith(".") ? "" : "."}`;

/**
 * Said where Bazhen finds no agent program: where to get one, and a button that has it look again.
 * `untilReadAgain` reads anew what was found, once Bazhen has looked.
 */
export function NoneFound({
  found: { unanswered },
  untilReadAgain,
}: {
  found: Found;
  untilReadAgain: () => Promise<void>;
}) {
  const lookAgain = useLookAgain();
  const [isLooking, setIsLooking] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const look = async () => {
    setIsLooking(true);
    setSaid(null);
    const outcome = await lookAgain().then(
      () => STILL_NONE,
      (error: unknown) => sentence(failureOf(error)),
    );
    await untilReadAgain();
    setSaid(outcome);
    setIsLooking(false);
  };
  return (
    <div className="welcome-none">
      <p className="welcome-note">
        {unanswered === undefined ? (
          <>
            Bazhen finds no agent program on the computer it runs on. Install <Makers /> there, then
            look again.
          </>
        ) : (
          <>
            Bazhen finds no agent program, but there may be one: your login shell,{" "}
            {unanswered.shell}, didn&apos;t say where to look ({unanswered.why}). Look again, or
            install <Makers />.
          </>
        )}
      </p>
      <Button size="sm" icon="search" isPending={isLooking} onPress={() => void look()}>
        {isLooking ? "Looking…" : "Look again"}
      </Button>
      <div role="status">{said !== null && <p className="welcome-note">{said}</p>}</div>
    </div>
  );
}
