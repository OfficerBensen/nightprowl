import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { DesktopWindow } from "./components/DesktopWindow";
import "./App.css";
// Applies the saved theme before the first render.
import "./lib/appearance";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");

// A popped-out RDP or VNC desktop (see open_desktop_window) loads the app with ?desktop=&connection=.
const params = new URLSearchParams(window.location.search);
const desktop = params.get("desktop");
const connection = params.get("connection");

createRoot(root).render(
  desktop && connection ? (
    // Not in StrictMode: its doubled effects would close the session this window takes over.
    <DesktopWindow sessionId={desktop} connectionId={connection} />
  ) : (
    <StrictMode>
      <App />
    </StrictMode>
  ),
);
