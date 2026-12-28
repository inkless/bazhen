// Another program on the same desktop, with a window of its own. It takes the keyboard for each line
// it is given, and ends once its input is closed.
import { createInterface } from "node:readline";
import { BaseWindow, app } from "electron";

// Not awaited: Electron is ready only once this file has run to its end.
app.whenReady().then(() => {
  const window = new BaseWindow({ title: "Another program", width: 300, height: 200 });
  createInterface({ input: process.stdin })
    .on("line", () => window.focus())
    .on("close", () => app.exit(0));
  console.log("ready");
});
