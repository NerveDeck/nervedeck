import { toast as sonner } from "sonner";

// The config window registers its `notify` here so every toast also lands in the
// notification history. Other windows have no sink and fall back to a plain toast.
let sink = null;
export const setNotifySink = (fn) => { sink = fn; };

const route = (level, fallback) => (message, ...rest) =>
  sink ? sink(level, String(message), ...rest) : fallback(message, ...rest);

export const toast = {
  success: route("success", sonner.success),
  error: route("error", sonner.error),
  info: route("info", sonner.info),
  // A toast with the loader that stays until `dismiss(id)`; not kept in the history.
  loading: (message) => sonner.loading(message),
  dismiss: (id) => sonner.dismiss(id),
};
