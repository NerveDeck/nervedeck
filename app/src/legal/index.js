// Bundled so the first run works offline. Edit the Markdown files here.
import terms from "./terms.md?raw";
import privacy from "./privacy.md?raw";
// shortcut: this notices file is hand-written and short; regenerate it from cargo about / npm licenses at release.
import notices from "../../../THIRD_PARTY_NOTICES.md?raw";

export const LEGAL = { terms, privacy, notices };
export const SOURCE = "https://github.com/NerveDeck/nervedeck";
export const ISSUES = "https://github.com/NerveDeck/nervedeck/issues";
