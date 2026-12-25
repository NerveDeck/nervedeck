#!/usr/bin/env node
// A device plugin without a device, for scripts/e2e. It is a menu (a device on demand) or a Stream Deck,
// as its manifest says. It writes down everything it hears and does (E2E/<device>.jsonl), and the menu
// does what the first word of E2E/mode says when it is summoned:
//
//   choose <n>   opens, presses key n, closes          stay     opens and waits
//   late         opens, but only after 1.2 s           crash    exits
//   hang         never answers                         ignore   opens, then ignores the dismiss
//   hold <n>     opens; the shortcut's release presses key n and closes
const fs = require("fs"), path = require("path");
const E2E = process.env.E2E;
const manifest = JSON.parse(fs.readFileSync(path.join(__dirname, "manifest.json"), "utf8"));
const menu = !!manifest.Devices.OnDemand;
const device = menu ? "radial" : "deck";
const layout = menu ? "radial" : manifest.Devices.Layouts[0].id;
const grid = menu ? { cols: 8, rows: 1 } : { cols: 3, rows: 2 };

const arg = (name) => process.argv[process.argv.indexOf(name) + 1];
const note = (what, data) => fs.appendFileSync(`${E2E}/${device}.jsonl`, `${JSON.stringify({ at: Date.now(), pid: process.pid, what, ...data })}\n`);
const mode = () => fs.readFileSync(`${E2E}/mode`, "utf8").trim().split(" ");
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const socket = new WebSocket(`ws://127.0.0.1:${arg("-port")}`);
const waiting = new Map();
let calls = 0;
function call(event, payload) {
  const id = String(++calls);
  socket.send(JSON.stringify({ event, context: arg("-pluginUUID"), id, payload }));
  return new Promise((done) => waiting.set(id, done));
}
async function command(cmd, params) {
  const { ok, value, error } = await call("deviceCommand", { device_id: device, cmd, params });
  note(cmd, { params, ok, error, view: value?.view ?? value });
  return ok;
}
async function press(column) {
  for (const event of ["keyDown", "keyUp"]) await command("deck_view_intent", { event, payload: { region: "keys", coordinates: { column, row: 0 } } });
}

async function summoned({ session }) {
  const [what, key] = mode();
  if (what === "crash") process.exit(1);
  if (what === "hang") return;
  if (what === "late") await sleep(1200);
  if (!(await command("deck_view_open", { ...grid, session, pointer: [0.25, 0.5] }))) return;
  if (what !== "choose") return;
  await press(Number(key));
  await command("deck_view_close", { session });
}

socket.onopen = async () => {
  socket.send(JSON.stringify({ event: arg("-registerEvent"), uuid: arg("-pluginUUID") }));
  const { ok, error } = await call("deviceAttach", { device_id: device, layout, label: manifest.Name });
  note("attach", { ok, error, extensions: JSON.parse(arg("-info")).nervedeck?.extensions });
  if (menu) return;
  await command("deck_view_open", grid);
  await press(0);
};
socket.onclose = () => process.exit(0);
socket.onmessage = (message) => {
  const frame = JSON.parse(message.data);
  if (frame.event === "deviceResult") { waiting.get(frame.id)?.(frame); waiting.delete(frame.id); return; }
  if (frame.event !== "deviceEvent") return;
  const { event, payload, assets = [] } = frame.payload ?? frame;
  note(event, { payload, assets: assets.map((a) => a.id) });
  if (event === "summon") summoned(payload);
  if (event === "trigger-up" && mode()[0] === "hold") press(Number(mode()[1])).then(() => command("deck_view_close", { session: payload.session }));
  if (event === "dismiss" && mode()[0] !== "ignore") command("deck_view_close", { session: payload.session });
};
