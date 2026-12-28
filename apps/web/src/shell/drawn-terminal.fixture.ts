// A terminal as the page draws one, for tests of what gives it focus and keys.

/** Draws the terminal `id` in a pane of `of`'s own, and gives its input. */
export function draw(id: string, of?: { agent: string }) {
  const host = document.createElement("div");
  host.className = "terminal-host";
  host.dataset["terminalId"] = id;
  const input = host.appendChild(document.createElement("textarea"));
  input.className = "xterm-helper-textarea";
  if (of === undefined) document.body.append(host);
  else {
    const room = document.createElement("div");
    room.className = "agent-room";
    room.dataset["agent"] = of.agent;
    const pane = room.appendChild(document.createElement("div"));
    pane.className = "docked-room-main";
    pane.append(host);
    document.body.append(room);
  }
  return input;
}

/** Lets the page's observers hear of what was drawn. */
export const told = () => new Promise<void>((resolve) => void setTimeout(resolve));

export const key = (type: string, code: string, more: KeyboardEventInit = {}) =>
  new KeyboardEvent(type, { code, key: code, bubbles: true, cancelable: true, ...more });

export const point = (pointerType: string) =>
  window.dispatchEvent(new PointerEvent("pointerdown", { pointerType }));

export const isIn = (input: HTMLElement) => document.activeElement === input;
