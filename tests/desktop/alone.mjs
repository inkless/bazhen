// Loaded into the app where no Playwright is: it says what became of each download, hides the window
// for each line it is given, and ends the app once its input is closed.
import { createInterface } from "node:readline";
import { BaseWindow, app } from "electron";

app.on("session-created", (made) => {
  made.on("will-download", (event) => {
    // Once the app's own listener was asked, which comes after this one.
    setImmediate(() => console.log(event.defaultPrevented ? "refused" : "saved"));
  });
});
createInterface({ input: process.stdin })
  .on("line", () => BaseWindow.getAllWindows()[0]?.hide())
  .on("close", () => app.exit(0));
