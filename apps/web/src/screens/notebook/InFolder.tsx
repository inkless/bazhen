import type { SizeClass } from "../../shell/Shell.tsx";
import { fileName } from "../page-name.ts";
import { OneFolder, type Stood, useStanding, WholeTree } from "./Beside.tsx";
import "./beside.css";

export type InFolderProps = Stood & {
  /** The window's: a compact one has no room for a tree. */
  size: SizeClass;
  now: number;
};

/**
 * The files of one folder over a page of it, as `Beside` has them, with no way up out of it: where a
 * page is open beside something else, which going elsewhere in the notebook would take away.
 */
export function InFolder({ size, now, stands, stand }: InFolderProps) {
  const { top, place } = stands;
  if (size === "compact") return <OnPhone top={top} place={place} now={now} />;
  return (
    <>
      <Own top={top} />
      <div className="beside-files">
        <WholeTree key={top} stands={stands} onOpenChange={(open) => stand({ ...stands, open })} />
      </div>
    </>
  );
}

/** The folder's name, in the place of the path up. */
const Own = ({ top }: { top: string }) => (
  <div className="beside-head">
    <p className="beside-own">{fileName(top)}</p>
  </div>
);

/** One folder at a time, at the page's own each time it is drawn. */
function OnPhone({ top, place, now }: { top: string; place: string; now: number }) {
  const { stands, stand } = useStanding({ own: top, place, isRead: true });
  if (stands === null) return null;
  const { into } = stands;
  return (
    <>
      {/* Further in, the way back says it. */}
      {into === top && <Own top={top} />}
      <div className="beside-files">
        <OneFolder
          key={into}
          top={top}
          into={into}
          place={place}
          onInto={(next) => stand({ ...stands, into: next })}
          now={now}
        />
      </div>
    </>
  );
}
