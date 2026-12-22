import { useState } from "react";
import { SHELLS_SHOWN, useShells } from "../../subjects/shells.ts";
import { GoTo, type GoToProps } from "./GoTo.tsx";
import type { GoToAgent, GoToShell } from "./sources.ts";

const NO_AGENTS: readonly GoToAgent[] = [];
const NO_SHELLS: readonly GoToShell[] = [];

export type LiveGoToProps = Omit<GoToProps, "agents" | "shells">;

/**
 * Go to over the daemon's views. It reads nothing until first opened, and holds what it read from
 * then on, so only the first opening waits and a closing one keeps its rows.
 */
export function LiveGoTo(props: LiveGoToProps) {
  const [opened, setOpened] = useState(props.isOpen);
  if (props.isOpen && !opened) setOpened(true);
  return opened ? <Read {...props} /> : null;
}

function Read(props: LiveGoToProps) {
  const shells = useShells(SHELLS_SHOWN);
  const held = shells.status === "loading" ? undefined : shells.data;
  return <GoTo {...props} agents={NO_AGENTS} shells={held?.shells ?? NO_SHELLS} />;
}
