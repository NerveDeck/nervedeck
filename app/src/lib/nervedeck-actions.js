// The actions NerveDeck has without any plugin. They are listed once, for the engine and both windows:
// crates/nervedeck-core/src/actions.json (actions.rs beside it says what is in it).

import LIST from "../../../crates/nervedeck-core/src/actions.json";
import { forPlatform, supportsPlatform } from "@/lib/platform.js";

export const NERVEDECK_ACTIONS_PLUGIN = {
  pluginId: "nervedeck-actions",
  pluginName: "NerveDeck Actions",
  pluginIcon: "rocket",
  setupRequired: false,
  setupInputs: [],
};

function inputHere(raw) {
  const input = forPlatform(raw);
  return input.options ? { ...input, options: input.options.filter((o) => supportsPlatform(o.platforms)) } : input;
}

export const NERVEDECK_ACTIONS_LIST = LIST.map((action) => ({ ...action, inputs: (action.inputs ?? []).map(inputHere) }));
