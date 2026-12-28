// Loaded into the app where no Playwright is: it says what became of each download, and ends the app
// once its input is closed.
import { app } from "electron";

app.on("session-created", (made) => {
  made.on("will-download", (event) => {
    // Once the app's own listener was asked, which comes after this one.
    setImmediate(() => console.log(event.defaultPrevented ? "refused" : "saved"));
  });
});
process.stdin.on("end", () => app.exit(0)).resume();
