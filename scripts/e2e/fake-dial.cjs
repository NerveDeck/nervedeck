#!/usr/bin/env node
// A plugin with one dial, for scripts/e2e: it keeps a level from 0 to 100, five per notch, a press puts it
// back to 50. What it hears is in E2E/dial.jsonl.
const fs = require("fs");
const arg = (name) => process.argv[process.argv.indexOf(name) + 1];
const note = (what, data) => fs.appendFileSync(`${process.env.E2E}/dial.jsonl`, `${JSON.stringify({ what, ...data })}\n`);
let level = 50;

const socket = new WebSocket(`ws://127.0.0.1:${arg("-port")}`);
socket.onopen = () => socket.send(JSON.stringify({ event: arg("-registerEvent"), uuid: arg("-pluginUUID") }));
socket.onclose = () => process.exit(0);
socket.onmessage = (message) => {
  const { event, context, payload } = JSON.parse(message.data);
  if (event === "dialRotate") level = Math.min(100, Math.max(0, level + payload.ticks * 5));
  else if (event === "dialDown") level = 50;
  else if (event !== "willAppear" && event !== "dialUp") return;
  note(event, { level, ticks: payload.ticks, ...(event === "willAppear" ? { context, settings: payload.settings } : {}) });
  socket.send(JSON.stringify({ event: "setFeedback", context, payload: { indicator: level, value: `${level}%` } }));
};
