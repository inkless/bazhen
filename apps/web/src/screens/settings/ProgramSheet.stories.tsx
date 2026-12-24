import { ShownOnce, type StoryMeta, Overlaid } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import type { ProgramOffer } from "../../subjects/programs.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ProgramSheet } from "./ProgramSheet.tsx";
import { listText, programOffer, programText } from "../../subjects/programs.fixture.ts";

export default {
  title: "Program sheet",
  component: ProgramSheet,
  overlay: true,
} satisfies StoryMeta;

/** Open as the story draws, over a daemon that offers `offer`. */
function Open({ offer, mayAct = true }: { offer: ProgramOffer; mayAct?: boolean }) {
  const [isOpen, setOpen] = useState(true);
  return (
    <FakeApp answer={() => offer}>
      <ShownOnce selector=".program-sheet">
        <Overlaid>
          <ProgramSheet name={offer.name} mayAct={mayAct} isOpen={isOpen} onOpenChange={setOpen} />
        </Overlaid>
      </ShownOnce>
    </FakeApp>
  );
}

const SHORT = '#!/bin/sh\nexec notify-send --app-name=Bazhen "$BAZHEN_TITLE" "$BAZHEN_BODY"\n';

const LONG = `#!/usr/bin/env python3
"""Finds the machine an agent should run on."""
import json
import os
import sys

HOSTS = ["oak", "elm", "ash"]


def load(host):
    path = os.path.expanduser(f"~/.cache/hosts/{host}.json")
    with open(path, encoding="utf-8") as file:
        return json.load(file)["load"]


def main():
    wanted = json.load(sys.stdin)
    free = sorted(HOSTS, key=load)
    if wanted.get("gpu"):
        free = [host for host in free if host != "ash"]
    if not free:
        print("no machine is free", file=sys.stderr)
        return 1
    print(json.dumps({"host": free[0], "why": f"it is the least loaded of {len(free)} machines"}))
    return 0


sys.exit(main())
`;

const FINDER = { ...programText(LONG), file: "~/bin/find-machine" };

/** A new program that fits: its end is in sight at once, so it can be confirmed. */
export const New = () => <Open offer={programOffer({ now: programText(SHORT) })} />;

/** In a browser that isn't paired, which may read it but not confirm it. */
export const Unpaired = () => (
  <Open offer={programOffer({ now: programText(SHORT) })} mayAct={false} />
);

/** A long one: Confirm waits in the foot until the end was in sight. */
export const Long = () => <Open offer={programOffer({ name: "find-machine", now: FINDER })} />;

/** The changes since it was confirmed come first, and what its limit was. */
export const Changed = () => (
  <Open
    offer={programOffer({
      name: "find-machine",
      now: {
        ...FINDER,
        text: LONG.replace('"ash"]', '"ash", "fir"]').replace("return 1", "return 2"),
        timeLimitSeconds: 30,
      },
      confirmed: FINDER,
    })}
  />
);

/** Confirmed as it is: only to read. */
export const Confirmed = () => (
  <Open offer={programOffer({ now: programText(SHORT), confirmed: programText(SHORT) })} />
);

/** What was confirmed was altered since, so there is nothing to compare with. */
export const Altered = () => <Open offer={programOffer({ altered: true })} />;

const HALF_HOUR = listText(
  '[permissions]\nask = ["me for 30m", "no"]\n',
  "You are asked. After 30 minutes the answer is no.",
);

/** The list of who is asked: what it means comes first, then the file. */
export const List = () => <Open offer={programOffer({ name: "answers.toml", now: HALF_HOUR })} />;

/** The list changed: what it means now, and what was confirmed. */
export const ListChanged = () => (
  <Open
    offer={programOffer({
      name: "answers.toml",
      now: listText('[permissions]\nask = ["me"]\n', "You are asked until you answer."),
      confirmed: HALF_HOUR,
    })}
  />
);

/** Two right-to-left letters, which a browser would reorder what stands between. */
const [ALEF, BET] = ["\u05d0", "\u05d1"];
const mixed = (from: string, to: string) =>
  `#!/opt/${ALEF}/1/2/${BET}\ncp "${ALEF}/${from}/${to}/${BET}" 34\n`;

const RIGHT_TO_LEFT = programOffer({
  now: { ...programText(mixed("12", "56")), file: `~/${ALEF}  /1/2/${BET}` },
});

/** Drawn letter by letter as the file holds it, wherever it holds right-to-left letters. */
export const RightToLeft = () => <Open offer={RIGHT_TO_LEFT} />;

/** The same in the changes, line by line. */
export const RightToLeftChanged = () => (
  <Open
    offer={{ ...RIGHT_TO_LEFT, confirmed: { ...RIGHT_TO_LEFT.now, text: mixed("56", "12") } }}
  />
);
