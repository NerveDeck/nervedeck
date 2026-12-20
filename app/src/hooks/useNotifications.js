import { useState, useEffect, useCallback } from "react";
import { toast } from "sonner";
import { api } from "@/lib/tauri";

const MAX_NOTIFICATIONS = 200;

let _notifCounter = 0;
function nextId() { return `notif-${Date.now()}-${_notifCounter++}`; }

export function useNotifications() {
  const [notifications, setNotifications] = useState([]);

  // Load persisted notifications on mount.
  useEffect(() => {
    api.loadNotifications()
      .then((text) => {
        try {
          setNotifications(JSON.parse(text) ?? []);
        } catch (error) {
          console.error("Failed to parse notifications:", error);
        }
      })
      .catch((error) => {
        console.error("Failed to load notifications:", error);
      });
  }, []);

  // `toastOptions`: passed to the toast (e.g. an action button); the history keeps the text.
  const notify = useCallback((level, message, toastOptions) => {
    const entry = {
      id: nextId(),
      level,   // "info" | "success" | "error"
      message,
      timestamp: new Date().toISOString(),
    };

    setNotifications(prev => {
      const next = [entry, ...prev].slice(0, MAX_NOTIFICATIONS);
      api.saveNotifications(JSON.stringify(next)).catch((error) => {
        console.error("Failed to save notifications:", error);
      });
      return next;
    });

    if (level === "error")   toast.error(message, toastOptions);
    else if (level === "success") toast.success(message, toastOptions);
    else toast.info(message, toastOptions);
  }, []);

  const clearAll = useCallback(() => {
    setNotifications([]);
    api.saveNotifications("[]").catch((error) => {
      console.error("Failed to clear notifications:", error);
    });
  }, []);

  return { notifications, notify, clearAll };
}
