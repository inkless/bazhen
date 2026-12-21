/**
 * Whether a socket still reaches the daemon. A laptop waking from sleep, or a phone back on its
 * network, can hold a socket that looks open and goes nowhere. Each beat asks for a pong, and any
 * frame answers it. One unanswered beat makes the socket late, two in a row dead. It never
 * measures time since the last frame: a hidden page's timers can fire as rarely as once a minute,
 * which would make a healthy socket look dead.
 */
export class Heartbeat {
  private answered = true;
  private missed = 0;
  private resuming = false;

  /** Something arrived from the daemon. */
  heard(): void {
    this.answered = true;
    this.missed = 0;
  }

  /**
   * The page is shown again. The next beat doesn't count, as a tab back from a freeze can run its
   * timer before the pong already waiting for it.
   */
  resumed(): void {
    this.resuming = true;
  }

  beat(): "on time" | "late" | "dead" {
    if (!this.answered && !this.resuming) this.missed++;
    this.resuming = false;
    this.answered = false;
    if (this.missed >= 2) return "dead";
    return this.missed === 1 ? "late" : "on time";
  }
}
