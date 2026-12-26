import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { ImageNotice } from "./ImageNotice.tsx";
import type { PastedImage } from "./image-paste.ts";
import "./terminal.css";

export default { title: "Image notice", component: ImageNotice } satisfies StoryMeta;

/** The notice in an empty terminal's well. */
const Shown = ({ image, theme = "dark" }: { image: PastedImage; theme?: TuiTheme }) => (
  <div className="terminal" data-terminal={theme} style={{ height: "8rem" }}>
    <div className="terminal-well">
      <ImageNotice image={image} />
    </div>
  </div>
);

export const Uploading = () => <Shown image="uploading" />;

export const UploadingLight = () => <Shown image="uploading" theme="light" />;

export const TooLarge = () => <Shown image={{ why: "too large" }} />;

export const NotAPicture = () => <Shown image={{ why: "not a picture" }} />;

export const CannotType = () => <Shown image={{ why: "can't type" }} />;

export const Failed = () => (
  <Shown image={{ why: "failed", message: "couldn't reach the daemon" }} />
);
