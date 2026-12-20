/// Turns an error from the host or the browser into a sentence a user can read. The raw text is
/// written to the app log (the console goes there through logBridge), so we can still see what
/// happened; the user never sees file paths, Rust/JS error kinds, HTTP internals or stack traces.
import { strings } from "@/lib/i18n";

/// The raw text of anything thrown or rejected.
export function rawError(err) {
  if (err == null) return "";
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message || String(err);
  if (typeof err.message === "string") return err.message;
  try { return JSON.stringify(err); } catch { return String(err); }
}

/// True for a dialog the user closed themselves: say nothing.
export function isCancelled(err) {
  const s = rawError(err).trim().toLowerCase();
  return s === "cancelled" || s === "canceled" || s === "aborted";
}

const logged = new Set();

const RULES = [
  [/error sending request|dns error|failed to lookup|network ?error|failed to fetch|connection (refused|reset)|tcp connect|unreachable|no route to host|load failed$/i, "network"],
  [/timed? ?out|deadline/i, "timeout"],
  [/\b(40[13])\b|unauthori[sz]ed|forbidden/i, "denied"],
  [/\b404\b|not found on the server/i, "missing_online"],
  [/\b5\d\d\b|server error|service unavailable|bad gateway/i, "server"],
  [/permission denied|access is denied|os error 5\b|os error 13\b|eacces|eperm/i, "permission"],
  [/no such file|cannot find the (file|path)|os error 2\b|os error 3\b|enoent/i, "file_missing"],
  [/no space left|disk full|os error 28\b|os error 112\b/i, "disk_full"],
  [/expected (value|`|,|:)|at line \d+ column \d+|missing field|unknown field|invalid type|unexpected (token|end|character)|json|eof while parsing|invalid (zip|archive)|zip archive|not a valid|invalid manifest|malformed/i, "bad_file"],
  [/already exists|already installed/i, "exists"],
];

// Text that is clearly for us: Rust paths, error kinds, stack lines, code-ish noise, long dumps.
const TECHNICAL = /::|\bos error\b|\berrno\b|panicked|\bat \S+:\d+|\bError\b:|\bErr\(|\bSome\(|\bNone\b|\{|\}|\[|\]|0x[0-9a-f]+|\\|\/[a-z0-9_.-]+\/|[A-Z]:\\|\.rs\b|\.js\b|\.tsx?\b|undefined|null\b|TypeError|ReferenceError|SyntaxError|serde|tauri|invoke|ipc/;

/// A readable sentence for `err`. Host messages that already read as plain language are kept;
/// anything technical becomes a known cause or the generic line. The raw text goes to the log,
/// tagged with `context` when given.
export function userError(err, context) {
  const raw = rawError(err).trim();
  const e = strings.errors;
  if (!raw) return e.generic;
  // Once per text: views call this while rendering too.
  if (!logged.has(raw)) {
    if (logged.size > 200) logged.clear();
    logged.add(raw);
    console.warn(context ? `[${context}] ${raw}` : raw);
  }
  for (const [re, key] of RULES) if (re.test(raw)) return e[key];
  if (raw.length > 160 || TECHNICAL.test(raw)) return e.generic;
  // Plain host sentences ("Plugin not found", "That name is taken") pass through, tidied.
  const s = raw.charAt(0).toUpperCase() + raw.slice(1);
  return /[.!?]$/.test(s) ? s : `${s}.`;
}

/// `template` with `{err}` filled by `userError(err)` (and `{name}` etc. from `vars`).
export function withError(template, err, vars = {}, context) {
  let out = template.replace("{err}", userError(err, context)).replace("{error}", userError(err, context));
  for (const [k, v] of Object.entries(vars)) out = out.replaceAll(`{${k}}`, String(v));
  return out;
}
