import { ReactFlowProvider } from "@xyflow/react";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@xyflow/react/dist/style.css";
import "./frost-tokens.css";
import "./styles.css";
import { App } from "./App";
import { countVisit } from "./cloud";

// StrictMode の effect は 2 回走るので、描く前にここで 1 回だけ
countVisit();

createRoot(document.getElementById("root") as HTMLElement).render(
  <StrictMode>
    <ReactFlowProvider>
      <App />
    </ReactFlowProvider>
  </StrictMode>,
);
