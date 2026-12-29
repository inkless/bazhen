import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type PluginOffer, usePluginActions } from "../../subjects/plugins.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import {
  fileNote,
  filesSaid,
  filesToRead,
  leftOut,
  partSaid,
  type ReadFile,
} from "./plugin-words.ts";
import { isPastComparing } from "./line-diff.ts";
import { messageOf } from "./program-words.ts";
import { Changes, Fact, useSeen } from "./ReadText.tsx";
import "./plugins.css";
import "./programs.css";

export interface PluginSheetProps {
  readonly name: string;
  readonly title: string;
  readonly isOpen: boolean;
  readonly onOpenChange: (isOpen: boolean) => void;
}

/** All of a plugin, or what changed in it, to read and then confirm. */
export const PluginSheet = ({ name, title, isOpen, onOpenChange }: PluginSheetProps) => (
  <Sheet side="end" title={title} isOpen={isOpen} onOpenChange={onOpenChange}>
    <Reading name={name} onConfirmed={() => onOpenChange(false)} />
  </Sheet>
);

interface ReadingProps {
  readonly name: string;
  readonly onConfirmed: () => void;
}

/** The sheet's body, drawn afresh at each opening. */
function Reading({ name, onConfirmed }: ReadingProps) {
  const [asked, setAsked] = useState({ nth: 0, changed: false });
  return (
    <Asked
      key={asked.nth}
      name={name}
      changed={asked.changed}
      onAgain={(changed) => setAsked({ nth: asked.nth + 1, changed })}
      onConfirmed={onConfirmed}
    />
  );
}

interface AskedProps extends ReadingProps {
  /** Whether it is read again because what was read first is no longer what the folder holds. */
  readonly changed: boolean;
  /** Reads it again, afresh. */
  readonly onAgain: (changed: boolean) => void;
}

/** The plugin as the daemon offers it now, asked for once: what changes later is confirmed by none. */
function Asked({ name, changed, onAgain, onConfirmed }: AskedProps) {
  const { offer } = usePluginActions();
  const [read, setRead] = useState<PluginOffer | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    let left = false;
    offer(name).then(
      (offered) => {
        if (!left) setRead(offered);
      },
      (error: unknown) => {
        if (!left) setFailed(messageOf(error));
      },
    );
    return () => {
      left = true;
    };
  }, [offer, name]);

  if (failed !== null) return <ErrorState message={failed} onRetry={() => onAgain(changed)} />;
  if (read === null) return <Skeleton label="Reading the folder" />;
  return (
    <Offered
      offer={read}
      changed={changed}
      onChanged={() => onAgain(true)}
      onConfirmed={onConfirmed}
    />
  );
}

interface OfferedProps {
  readonly offer: PluginOffer;
  readonly changed: boolean;
  readonly onChanged: () => void;
  readonly onConfirmed: () => void;
}

const sameList = (one: readonly string[], other: readonly string[]) =>
  one.length === other.length && one.every((each, at) => each === other[at]);

function Offered({ offer, changed, onChanged, onConfirmed }: OfferedProps) {
  const { name, fingerprint, now, confirmed } = offer;
  const { toRead, isNew } = useMemo(() => {
    const differing = filesToRead(now, confirmed);
    const isAsConfirmed =
      confirmed !== null &&
      differing.length === 0 &&
      confirmed.folder === now.folder &&
      confirmed.leadsTo === now.leadsTo &&
      sameList(confirmed.pages, now.pages);
    return {
      toRead: isAsConfirmed ? filesToRead(now, null) : differing,
      isNew: !isAsConfirmed,
    };
  }, [now, confirmed]);
  const top = useRef<HTMLDivElement>(null);
  // The sheet stays where the person had scrolled to, and the end of what is new would be in sight.
  useLayoutEffect(() => {
    if (changed) top.current?.closest(".sheet-body")?.scrollTo({ top: 0 });
  }, [changed]);
  const drawn = useDrawn(toRead.length);
  const isDrawn = drawn === toRead.length;
  return (
    <div ref={top} className="program-sheet" aria-busy={!isDrawn}>
      <AboutPlugin offer={offer} isNew={isNew} />
      <p>{filesSaid(toRead, now, confirmed === null || !isNew)}</p>
      {toRead.slice(0, drawn).map((file) => (
        <FileRead
          key={`${file.kind} ${(file.kind === "removed" ? file.was : file.now).path}`}
          file={file}
        />
      ))}
      {isNew && (
        <Confirming
          // Where the end is, is looked for once.
          key={String(isDrawn)}
          name={name}
          fingerprint={fingerprint}
          isDrawn={isDrawn}
          changed={changed}
          onChanged={onChanged}
          onConfirmed={onConfirmed}
        />
      )}
    </div>
  );
}

/**
 * How many of `count` files are drawn: one more in each frame, as a plugin can hold so much that
 * comparing and drawing it at once would hang a phone. In that frame the browser learns the file's
 * height, which it keeps once plugins.css has it skip the file out of sight.
 */
function useDrawn(count: number): number {
  const [drawn, setDrawn] = useState(Math.min(count, 1));
  useEffect(() => {
    if (drawn >= count) return undefined;
    const next = requestAnimationFrame(() => setDrawn(drawn + 1));
    return () => cancelAnimationFrame(next);
  }, [drawn, count]);
  return drawn;
}

interface ConfirmingProps extends Omit<OfferedProps, "offer"> {
  readonly name: string;
  /** Of what is shown, never of what a later look finds. */
  readonly fingerprint: string;
  /** Whether all there is to read is drawn: the end is nowhere before. */
  readonly isDrawn: boolean;
}

/** The end of what is read, and under it Confirm, which waits until that was in sight. */
function Confirming(props: ConfirmingProps) {
  const { name, fingerprint, isDrawn, changed, onChanged, onConfirmed } = props;
  const { confirm } = usePluginActions();
  const [pending, setPending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const foot = useRef<HTMLDivElement>(null);
  const { end, seen } = useSeen(foot);

  const press = () => {
    setPending(true);
    setProblem(null);
    confirm(name, fingerprint)
      .then(onConfirmed, (error: unknown) => {
        if (refusalOf(error).code === "conflict") onChanged();
        else setProblem(messageOf(error));
      })
      .finally(() => setPending(false));
  };

  const said =
    problem ??
    (changed && !seen ? "The plugin changed while you were reading. Read it again." : null);
  return (
    <>
      {isDrawn && <div ref={end} />}
      <div ref={foot} className="program-foot">
        {said === null ? (
          <p>{seen ? "" : "Read to the end to confirm it."}</p>
        ) : (
          <p role="alert" className="settings-problem">
            {said}
          </p>
        )}
        <Button variant="primary" isDisabled={!seen} isPending={pending} onPress={press}>
          Confirm
        </Button>
      </div>
    </>
  );
}

interface AboutProps {
  readonly offer: PluginOffer;
  /** Whether it differs from what is confirmed, and so can be. */
  readonly isNew: boolean;
}

const elsewhere = (leadsTo: string | null) => leadsTo ?? "nowhere else";
const listed = (pages: readonly string[]) => (pages.length === 0 ? "none" : pages.join("\n"));

function AboutPlugin({ offer, isNew }: AboutProps) {
  const { name, now, confirmed, altered, passedOver, passedOverMore } = offer;
  const left = leftOut(passedOver, passedOverMore);
  return (
    <>
      <p>
        {isNew &&
          "Bazhen will run this as you. Agents can edit this folder, so read it before you confirm. "}
        What it runs or reads outside this folder isn&apos;t covered, and can change without Bazhen
        asking you again.
      </p>
      {altered && (
        <p>
          What you confirmed was changed in Bazhen&apos;s database. It no longer runs, and there is
          nothing to compare this with.
        </p>
      )}
      <dl>
        <Fact name="Name" now={name} />
        <Fact name="Folder" now={now.folder} was={confirmed?.folder} />
        {(now.leadsTo ?? confirmed?.leadsTo ?? null) !== null && (
          <Fact
            name="Leads to"
            now={elsewhere(now.leadsTo)}
            was={confirmed === null ? undefined : elsewhere(confirmed.leadsTo)}
          />
        )}
        {now.pages.length + (confirmed?.pages.length ?? 0) > 0 && (
          <Fact
            name="Pages"
            now={listed(now.pages)}
            was={confirmed === null ? undefined : listed(confirmed.pages)}
          />
        )}
      </dl>
      <ul className="plugin-parts">
        {now.parts.map((part) => (
          <li key={part.name}>{partSaid(part)}</li>
        ))}
      </ul>
      {left !== null && <p>{left}</p>}
    </>
  );
}

/**
 * The changed lines, or all of the text as it is now where too much differs to compare them. The old
 * one isn't drawn beside it: 32 such files on both sides are taller than a browser can make a page.
 */
function Compared({ before, after }: { readonly before: string; readonly after: string }) {
  if (!isPastComparing(before, after)) return <Changes before={before} after={after} />;
  return (
    <>
      <p>Too much changed to show it line by line. This is all it holds now:</p>
      <pre className="program-text">{after}</pre>
    </>
  );
}

/** One file under its name, which stands outside the box its text is in. */
const FileRead = memo(function FileRead({ file }: { readonly file: ReadFile }) {
  const { path } = file.kind === "removed" ? file.was : file.now;
  return (
    <section className="plugin-file">
      <h3>
        <span className="plugin-file-name">{path}</span>
        <span className="plugin-file-note">{fileNote(file)}</span>
      </h3>
      {file.kind === "changed" && <Compared before={file.was.text} after={file.now.text} />}
      {(file.kind === "whole" || file.kind === "new") && (
        <pre className="program-text">{file.now.text}</pre>
      )}
    </section>
  );
});
