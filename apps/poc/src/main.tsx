import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.tsx";
import { linkAppFiles, thisPlatform } from "./install.ts";
import { startPageFaces } from "@bazhen/web-ui/font.ts";
import "@bazhen/web-ui/tokens.generated.css";
import "@bazhen/web-ui/ui.css";
import "./app.css";

linkAppFiles(document, thisPlatform());
startPageFaces();

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
