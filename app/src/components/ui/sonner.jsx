"use client";
import { useEffect, useState } from "react";
import {
  CircleCheck,
  Info,
  OctagonX,
  TriangleAlert,
} from "lucide-react"
import { KnobLoader } from "@/components/KnobLoader";
import { Toaster as Sonner } from "sonner"

const Toaster = ({
  ...props
}) => {
  // Follows the window's appearance: `data-theme` on <html> when pinned, else the system.
  const [theme, setTheme] = useState("system");

  useEffect(() => {
    const root = document.documentElement;
    const sync = () => setTheme(root.dataset.theme || "system");
    sync();
    const obs = new MutationObserver(sync);
    obs.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => obs.disconnect();
  }, []);

  return (
    <Sonner
      theme={theme}
      className="toaster group"
      icons={{
        success: <CircleCheck className="h-4 w-4 stroke-[2px]" />,
        info: <Info className="h-4 w-4 stroke-[2px]" />,
        warning: <TriangleAlert className="h-4 w-4 stroke-[2px]" />,
        error: <OctagonX className="h-4 w-4 stroke-[2px]" />,
        loading: <KnobLoader size={16} />,
      }}
      toastOptions={{
        classNames: {
          toast:
            "group toast group-[.toaster]:rounded-2xl group-[.toaster]:bg-popover group-[.toaster]:text-foreground group-[.toaster]:border-border group-[.toaster]:shadow-lift",
          description: "group-[.toast]:text-muted-foreground",
          actionButton: "!rounded-lg !bg-[var(--primary-fill)] !px-3 !font-semibold !text-[var(--on-fill)]",
          cancelButton: "group-[.toast]:bg-muted group-[.toast]:text-muted-foreground",
        },
      }}
      {...props} />
  );
}

export { Toaster }
