import { Lightbox, LightboxStage } from "@bazhen/web-ui/Lightbox.tsx";
import { closeOver } from "../../shell/router.tsx";
import {
  type FolderFile,
  type NotebookFile,
  type Read,
  useFolderFile,
  useNotebookFile,
} from "../../subjects/task-files.ts";
import { fileName } from "../page-name.ts";
import { Drawn, UNSHOWN, useOpened } from "./Picture.tsx";
import type { InPage, Opened } from "./pictures.ts";

type PictureOverProps = {
  /** Its path in the notebook. */
  path: string;
  /** What the page it is over has read of it, if it shows it too. */
  known: InPage | undefined;
};

/**
 * The picture at `path` over the page that links to it, which stays as it is under it. It is one dialog
 * from its reading on, as another in its place wouldn't know what to give focus back to.
 */
export const PictureOver = ({ path, known }: PictureOverProps) => (
  <Lightbox name={fileName(path)} onClose={closeOver}>
    {known?.is === "shown" ? (
      <Shown name={fileName(path)} opened={known} type={known.blob.type} />
    ) : (
      <ReadFirst path={path} />
    )}
  </Lightbox>
);

type ShownProps = { name: string; opened: Opened; type: string };

const Shown = ({ name, opened, type }: ShownProps) => {
  const { naturalWidth: width, naturalHeight: height } = opened.image;
  return (
    <LightboxStage size={{ width, height }}>
      <Drawn opened={opened} type={type} name={name} />
    </LightboxStage>
  );
};

/** Words in the picture's place. */
const Said = ({ children }: { children: string }) => (
  <LightboxStage size={null}>
    <p role="status">{children}</p>
  </LightboxStage>
);

const READING = "Reading the picture…";

/** The file of a folder that a read of the notebook found. */
const foundIn = (read: Read<NotebookFile>): FolderFile | undefined => {
  const { address, folder } = ("data" in read && read.data) || {};
  return folder?.files.find((one) => one.address === address);
};

function ReadFirst({ path }: { path: string }) {
  const read = useNotebookFile(path);
  const file = foundIn(read);
  if (file !== undefined) return <OfFile name={fileName(path)} file={file} />;
  if (read.status === "reading") return <Said>{READING}</Said>;
  const why = read.status === "failed" ? read.message : "it isn't among the files listed";
  return <Said>{`Couldn't read the picture: ${why}`}</Said>;
}

function OfFile({ name, file }: { name: string; file: FolderFile }) {
  const read = useFolderFile(file, false);
  const content = "data" in read ? read.data : undefined;
  if (content?.is === "picture") return <OfBlob name={name} blob={content.blob} />;
  if (content?.is === "too-large") {
    return <Said>It is too large to show here: 10 MB is the most.</Said>;
  }
  if (content !== undefined) return <Said>It isn't a picture that can be shown.</Said>;
  if (read.status === "reading") return <Said>{READING}</Said>;
  return <Said>Couldn't read the picture.</Said>;
}

function OfBlob({ name, blob }: { name: string; blob: Blob }) {
  const seen = useOpened(blob);
  if (seen === null) return <Said>{READING}</Said>;
  if (typeof seen === "string") return <Said>{UNSHOWN[seen]}</Said>;
  return <Shown name={name} opened={seen} type={blob.type} />;
}
