import React from "react";
import { createRoot } from "react-dom/client";
import { ConfigApp } from "./ConfigApp";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import { Toaster } from "@/components/ui/sonner";
import { applyTheme } from "@/lib/theme";
import { installDesktopGuards } from "@/lib/desktopGuards";
import { installLogBridge } from "@/lib/logBridge";
import "@fontsource-variable/nunito";
import "../styles.css";

document.documentElement.classList.add("config-window");
document.body.classList.add("config-window-body");
installLogBridge("config");
applyTheme();
installDesktopGuards();

createRoot(document.getElementById("root")).render(
  <ErrorBoundary>
    <ConfigApp />
    <Toaster />
  </ErrorBoundary>
);
