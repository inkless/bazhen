import { Button } from "@bazhen/web-ui/Button.tsx";
import type { DesktopComputer, DesktopComputers } from "../../host/desktop-bridge.ts";
import { useEffect, useRef, useState } from "react";
import type { AppComputers } from "../../host/app-computers.ts";
import { useAppComputers, useHost } from "../../host/hooks.ts";
import { AddComputer, EditComputer } from "./ComputerDialogs.tsx";
import { OrderList, type OrderedRow } from "./OrderList.tsx";
import "./other-computers.css";
import "./programs.css";

/** The computers the desktop app shows, on the page of the one it runs on, which alone has this. */
export function OtherComputers() {
  const { computers } = useHost();
  const shown = useAppComputers();
  if (computers === "older") {
    return (
      <section className="programs" aria-labelledby={HEADING}>
        <h2 id={HEADING}>Computers</h2>
        <p>
          This app is older than Bazhen here. Update it, then open it again, to add and manage
          computers.
        </p>
      </section>
    );
  }
  if (shown === null || shown.now === null) return null;
  return <Computers app={shown.app} now={shown.now} asked={shown.asked} />;
}

const HEADING = "other-computers-heading";
/** What the row of this computer goes by, which no other computer's id is. */
const HOME = "home";

/** The window that is open, or was last; `opening` tells one opening from the next. */
interface Opened {
  readonly computer: DesktopComputer | null;
  readonly isOpen: boolean;
  readonly opening: number;
}

interface ComputersProps {
  readonly app: AppComputers;
  readonly now: DesktopComputers;
  readonly asked: ReturnType<AppComputers["asked"]>;
}

function Computers({ app, now, asked }: ComputersProps) {
  const { home, others } = now;
  const heading = useRef<HTMLHeadingElement>(null);
  const [wantsOrder, setWantsOrder] = useState(false);
  const [opened, setOpened] = useState<Opened>({ computer: null, isOpen: false, opening: 0 });
  const [removed, setRemoved] = useState(0);
  // A removed computer's Edit, which would take focus back from its window, goes with it.
  useEffect(() => {
    if (removed > 0) heading.current?.focus();
  }, [removed]);
  /** Opens the window of `computer`, or for a new one, unless one is open with what is typed in it. */
  const open = (computer: DesktopComputer | null) =>
    setOpened((last) =>
      last.isOpen ? last : { computer, isOpen: true, opening: last.opening + 1 },
    );
  const close = () => setOpened((last) => ({ ...last, isOpen: false }));
  const { computer, isOpen, opening } = opened;
  // It may be removed in the app's strip meanwhile.
  if (isOpen && computer !== null && others.every(({ id }) => id !== computer.id)) close();
  /** The last ask of the person's in the app that was seen to here. */
  const [seen, setSeen] = useState<ComputersProps["asked"]>(null);
  if (asked !== null && asked !== seen) {
    setSeen(asked);
    // A newer app may ask for more than this page knows.
    if (asked.what === "add") open(null);
    const wanted = asked.what === "edit" && others.find(({ id }) => id === asked.id);
    if (wanted) open(wanted);
  }
  useEffect(() => {
    if (asked === null) return;
    app.take();
    // The person may have been anywhere, and is to see the list once the window closes.
    heading.current?.scrollIntoView();
  }, [app, asked]);
  const canOrder = others.length > 1;
  const isReordering = wantsOrder && canOrder;
  const rows: readonly OrderedRow[] = [
    {
      id: HOME,
      name: home.name,
      says: (
        <span className="project-order-folder">
          {home.isNamed
            ? "This computer, by the name in its config.toml"
            : "This computer, by its host name. Its config.toml can give it another."}
        </span>
      ),
    },
    ...others.map((one) => ({
      id: one.id,
      name: one.name,
      says: (
        <span className="project-order-folder" title={`ssh ${one.destination}`}>
          {one.isAway && <span className="other-computers-away">Can&apos;t be reached now</span>}
          <span className="project-order-path">ssh {one.destination}</span>
        </span>
      ),
      onEdit: () => open(one),
    })),
  ];
  const dialog = { app, isOpen, onClose: close };
  return (
    <section className="programs" aria-labelledby={HEADING}>
      <div className="project-order-head">
        <h2 ref={heading} id={HEADING} tabIndex={-1}>
          Computers
        </h2>
        <span className="project-order-ways">
          {/* One button, so focus stays on it as it turns into the other. */}
          {canOrder && (
            <Button
              variant={isReordering ? "secondary" : "quiet"}
              onPress={() => setWantsOrder(!isReordering)}
            >
              {isReordering ? "Done" : "Reorder"}
            </Button>
          )}
          {!isReordering && <Button onPress={() => open(null)}>Add a computer</Button>}
        </span>
      </div>
      <p>
        Open the Bazhen of your other computers in this app, over your own <code>ssh</code>, and
        switch between them in a strip at the left.
      </p>
      {others.length > 0 && (
        <OrderList
          rows={rows}
          fixed={1}
          isReordering={isReordering}
          onMove={(id, to) => void app.move(id, to - 1)}
        />
      )}
      {computer === null ? (
        <AddComputer key={opening} {...dialog} />
      ) : (
        <EditComputer
          key={opening}
          {...dialog}
          computer={computer}
          onRemoved={() => {
            close();
            setRemoved((count) => count + 1);
          }}
        />
      )}
    </section>
  );
}
