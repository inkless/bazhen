import type { ReactNode } from "react";
import { useDocs } from "../../subjects/docs.ts";
import { usePresets } from "../../subjects/presets.ts";
import { fromHome, useHomeFolder } from "../../subjects/projects.ts";

/** The page `page` of Bazhen's docs, as the Bazhen that runs has it. */
export function DocsLink({
  page,
  children,
}: {
  readonly page: string;
  readonly children: ReactNode;
}) {
  return (
    <a
      className="starts-docs"
      href={`${useDocs()}/${page}`}
      target="_blank"
      rel="noopener noreferrer"
    >
      {children}
    </a>
  );
}

/** Where the person's file `name` is or would be, from the config folder once that is known. */
export function FilePath({ name }: { readonly name: string }) {
  const { read } = usePresets(false);
  const home = useHomeFolder();
  const folder = read.status === "ready" ? `${fromHome(read.folder, home)}/` : "";
  return <code>{`${folder}${name}`}</code>;
}

interface OwnFile {
  /** Whether the person has it; undefined until that is known. */
  readonly isThere: boolean | undefined;
  /** Why it can't be used, where it can't. */
  readonly problem: string | undefined;
}

/** What is known of the person's file `name`. */
export function useOwnFile(name: string): OwnFile {
  const { read } = usePresets(false);
  if (read.status !== "ready") return { isThere: undefined, problem: undefined };
  const problem = read.problems.find(({ file }) => file === name)?.problem;
  return { isThere: problem !== undefined || read.files.includes(name), problem };
}

interface WhichFileProps {
  readonly name: string;
  /** Whether the person has that file, where the daemon says so elsewhere than in its list. */
  readonly isOwn?: boolean;
  /** What is said of it past where it is. */
  readonly children?: ReactNode;
}

/** Whose the text below is, and the file that changes it; without that until it is known. */
export function WhichFile({ name, isOwn = false, children }: WhichFileProps) {
  const { isThere, problem } = useOwnFile(name);
  const isTheirs = isOwn || isThere;
  if (isTheirs === undefined) {
    return children === undefined ? null : <p className="starts-file">{children}</p>;
  }
  return (
    <p className="starts-file">
      {isTheirs ? (
        <>
          Your file: <FilePath name={name} />.
        </>
      ) : (
        <>
          This text is Bazhen&apos;s. A file of yours, <FilePath name={name} />, takes its place.
        </>
      )}
      {problem !== undefined && ` Bazhen can't use it: ${problem}.`}
      {children !== undefined && <> {children}</>}
    </p>
  );
}
