import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { PanelButton, useKeyHint } from "../../shell/PanelButton.tsx";

/** One of the things around a page: whether it is there now, and what changes that. */
export interface Around {
  readonly isOn: boolean;
  readonly onToggle: () => void;
}

export interface RoomButtonsProps {
  /** Each null where there is nothing to show or hide. */
  readonly files: Around | null;
  readonly answers: (Around & { readonly open: number }) | null;
  readonly focus: Around | null;
}

/**
 * What gives a page more room or less, at the end of its line: the files beside it, the answers to
 * its decisions with how many are still open, and all that stands around it at once.
 */
export function RoomButtons({ files, answers, focus }: RoomButtonsProps) {
  if (files === null && answers === null && focus === null) return null;
  return (
    <div className="reader-room-buttons">
      {files !== null && (
        <PanelButton
          panel="the files"
          label="Files"
          icon="folder"
          isOpen={files.isOn}
          onToggle={files.onToggle}
        />
      )}
      {answers !== null && (
        <PanelButton
          panel="your answers"
          label={
            <>
              Answers
              {answers.open > 0 && (
                <>
                  {" "}
                  <span className="reader-open">
                    {answers.open}
                    <span className="visually-hidden"> open</span>
                  </span>
                </>
              )}
            </>
          }
          icon="list-checks"
          isOpen={answers.isOn}
          onToggle={answers.onToggle}
        />
      )}
      {focus !== null && <FocusButton {...focus} />}
    </div>
  );
}

function FocusButton({ isOn, onToggle }: Around) {
  const { text, described, spoken } = useKeyHint(
    isOn ? "Bring back what was around the page" : "Focus on the page",
    "page.focus",
  );
  return (
    <>
      <Tooltip text={text} placement="bottom">
        <IconButton
          {...described}
          icon={isOn ? "minimize-2" : "maximize-2"}
          aria-label="Focus on the page"
          aria-pressed={isOn}
          preventFocusOnPress
          onPress={onToggle}
        />
      </Tooltip>
      {spoken}
    </>
  );
}
