#!/usr/bin/env node
/**
 * Headless protocol test for the persistent-plugin contract.
 *
 * Acts as a MOCK BACKEND (mirroring app/src-tauri/src/ws_server.rs): binds a
 * loopback ws server, launches the real example-persistent-js plugin with
 * --plugin-id/--port/--token, then exercises register → sync → invoke and
 * asserts the plugin's ack/state/error/fan-out replies match the new protocol.
 *
 * Run: node scripts/test-persistent-protocol.js
 * Exit code 0 = all assertions passed.
 */
const net = require('net');
const crypto = require('crypto');
const { spawn } = require('child_process');
const path = require('path');

const TOKEN = 'test-token';
const PLUGIN_ID = 'example-persistent-js';
const PLUGIN = path.join(__dirname, '..', 'plugins', 'example-persistent-js', 'plugin.js');

// ── Minimal server-side RFC6455 framing ──────────────────────────────────────
function frameText(text) {
  const payload = Buffer.from(text, 'utf8');
  const n = payload.length;
  let header;
  if (n < 126) { header = Buffer.from([0x81, n]); }
  else if (n < 65536) { header = Buffer.alloc(4); header[0] = 0x81; header[1] = 126; header.writeUInt16BE(n, 2); }
  else { header = Buffer.alloc(10); header[0] = 0x81; header[1] = 127; header.writeBigUInt64BE(BigInt(n), 2); }
  return Buffer.concat([header, payload]); // server frames are NOT masked
}

function parseFrames(bufRef) {
  const texts = [];
  let buf = bufRef.buf;
  while (buf.length >= 2) {
    const opcode = buf[0] & 0x0f;
    const b1 = buf[1];
    const masked = (b1 & 0x80) !== 0;
    let len = b1 & 0x7f;
    let off = 2;
    if (len === 126) { if (buf.length < 4) break; len = buf.readUInt16BE(2); off = 4; }
    else if (len === 127) { if (buf.length < 10) break; len = Number(buf.readBigUInt64BE(2)); off = 10; }
    let maskKey = null;
    if (masked) { if (buf.length < off + 4) break; maskKey = buf.slice(off, off + 4); off += 4; }
    if (buf.length < off + len) break;
    let payload = buf.slice(off, off + len);
    if (masked) { const u = Buffer.alloc(len); for (let i = 0; i < len; i++) u[i] = payload[i] ^ maskKey[i % 4]; payload = u; }
    buf = buf.slice(off + len);
    if (opcode === 0x1) texts.push(payload.toString('utf8'));
  }
  bufRef.buf = buf;
  return texts;
}

// ── Test driver ──────────────────────────────────────────────────────────────
const received = [];
let child = null;
const results = [];
function check(name, cond) { results.push({ name, ok: !!cond }); console.log(`${cond ? 'PASS' : 'FAIL'}  ${name}`); }

function waitFor(pred, ms, label) {
  return new Promise((resolve, reject) => {
    const t0 = Date.now();
    const iv = setInterval(() => {
      const hit = received.find(pred);
      if (hit) { clearInterval(iv); resolve(hit); }
      else if (Date.now() - t0 > ms) { clearInterval(iv); reject(new Error(`timeout waiting for ${label}`)); }
    }, 20);
  });
}

const server = net.createServer((sock) => {
  const bufRef = { buf: Buffer.alloc(0) };
  let upgraded = false;
  sock.on('data', (chunk) => {
    bufRef.buf = Buffer.concat([bufRef.buf, chunk]);
    if (!upgraded) {
      const end = bufRef.buf.indexOf('\r\n\r\n');
      if (end === -1) return;
      const req = bufRef.buf.slice(0, end).toString();
      const key = /Sec-WebSocket-Key: (.+)/i.exec(req)[1].trim();
      const accept = crypto.createHash('sha1')
        .update(key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
      sock.write(
        'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n' +
        `Connection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
      upgraded = true;
      bufRef.buf = bufRef.buf.slice(end + 4);
    }
    for (const text of parseFrames(bufRef)) {
      try { received.push(JSON.parse(text)); } catch (_) {}
    }
  });
  sock.send = (obj) => sock.write(frameText(JSON.stringify(obj)));
  runScript(sock).catch(e => { console.error('driver error:', e); finish(1); });
});

async function runScript(sock) {
  // 1. Expect register.
  const reg = await waitFor(m => m.type === 'register', 3000, 'register');
  check('register carries plugin id', reg.plugin === PLUGIN_ID);
  check('register carries token', reg.token === TOKEN);

  // 2. Send sync with two mute instances + one toggle + one monitor instance.
  sock.send({ type: 'sync', plugin: PLUGIN_ID, instances: [
    { instance_id: 'mute-A', action_id: 'demo-mute-js', inputs: {} },
    { instance_id: 'mute-B', action_id: 'demo-mute-js', inputs: {} },
    { instance_id: 'tog-1',  action_id: 'demo-toggle-js', inputs: {} },
    { instance_id: 'mon-1',  action_id: 'demo-monitor-js', inputs: {} },
  ]});
  // Plugin should report initial state for each instance.
  await waitFor(m => m.type === 'state' && m.instance_id === 'mute-A' && m.state === 'unmuted', 2000, 'mute-A initial');
  check('sync → initial state per instance (mute-A unmuted)', true);
  await waitFor(m => m.type === 'state' && m.instance_id === 'tog-1' && m.state === 'off', 2000, 'tog-1 initial');
  check('sync → initial state per instance (tog-1 off)', true);

  // 3. Invoke the toggle → expect immediate ack + a state flip to "on".
  const before = received.length;
  sock.send({ type: 'invoke', request_id: 'r1', plugin: PLUGIN_ID, instance_id: 'tog-1', action_id: 'demo-toggle-js', inputs: {}, trigger: 'press' });
  const ack = await waitFor(m => m.type === 'ack' && m.request_id === 'r1', 2000, 'ack r1');
  check('invoke → immediate ack (request_id echoed)', ack.request_id === 'r1');
  await waitFor(m => m.type === 'state' && m.instance_id === 'tog-1' && m.state === 'on', 2000, 'tog-1 on');
  check('toggle press → plugin reports "on"', true);

  // 4. Invoke mute-A → expect fan-out by action_id (no instance_id).
  sock.send({ type: 'invoke', request_id: 'r2', plugin: PLUGIN_ID, instance_id: 'mute-A', action_id: 'demo-mute-js', inputs: {}, trigger: 'press' });
  await waitFor(m => m.type === 'ack' && m.request_id === 'r2', 2000, 'ack r2');
  const fan = await waitFor(m => m.type === 'state' && m.action_id === 'demo-mute-js' && m.state === 'muted', 2000, 'mute fan-out');
  check('mute press → fan-out state keyed by action_id', fan.action_id === 'demo-mute-js' && !fan.instance_id);

  // 5. Error demo → expect ack + an error for the instance.
  sock.send({ type: 'invoke', request_id: 'r3', plugin: PLUGIN_ID, instance_id: 'tog-1', action_id: 'demo-error-js', inputs: {}, trigger: 'press' });
  await waitFor(m => m.type === 'ack' && m.request_id === 'r3', 2000, 'ack r3');
  const err = await waitFor(m => m.type === 'error' && m.instance_id === 'tog-1', 2000, 'error');
  check('error demo → error message for instance', typeof err.message === 'string' && err.message.length > 0);

  // 6. Hold → hold_start reports "held", hold_end reports "released".
  sock.send({ type: 'invoke', request_id: 'r4', plugin: PLUGIN_ID, instance_id: 'tog-1', action_id: 'demo-hold-js', inputs: {}, trigger: 'hold_start' });
  await waitFor(m => m.type === 'state' && m.instance_id === 'tog-1' && m.state === 'held', 2000, 'held');
  check('hold_start → "held"', true);
  sock.send({ type: 'invoke', request_id: 'r5', plugin: PLUGIN_ID, instance_id: 'tog-1', action_id: 'demo-hold-js', inputs: {}, trigger: 'hold_end' });
  await waitFor(m => m.type === 'state' && m.instance_id === 'tog-1' && m.state === 'released', 2000, 'released');
  check('hold_end → "released"', true);

  // 7. Runtime VISUAL push — invoke the system-monitor button. The handler
  //    pushes a visuals-only state frame (label + style, NO `state`) for this
  //    instance: ctx.setVisual({ label, style }). Assert it arrives with the
  //    visual fields and no `state` (leaves state/error untouched).
  sock.send({ type: 'invoke', request_id: 'r6', plugin: PLUGIN_ID, instance_id: 'mon-1', action_id: 'demo-monitor-js', inputs: {}, trigger: 'press' });
  await waitFor(m => m.type === 'ack' && m.request_id === 'r6', 2000, 'ack r6');
  const vis = await waitFor(
    m => m.type === 'state' && m.instance_id === 'mon-1' && typeof m.label === 'string' && m.label.startsWith('CPU'),
    2000, 'monitor visual push');
  check('monitor press → visual push carries a live label', typeof vis.label === 'string' && vis.label.startsWith('CPU'));
  check('monitor visual push carries a style patch', vis.style && typeof vis.style.fill === 'string');
  check('monitor visual push is visuals-only (no state)', vis.state === undefined);

  // 8. Fan-out VISUAL push — the plugin's onReady timer calls
  //    runtime.notifyVisual('demo-monitor-js', {...}) every 3s. Assert a
  //    fan-out visual frame (action_id, no instance_id, has label) arrives.
  const fanVis = await waitFor(
    m => m.type === 'state' && m.action_id === 'demo-monitor-js' && !m.instance_id && typeof m.label === 'string',
    5000, 'monitor fan-out visual');
  check('onReady timer → fan-out visual keyed by action_id', fanVis.action_id === 'demo-monitor-js' && !fanVis.instance_id && !!fanVis.label);

  // 9. QUERY round-trip — config-time data request (no instance, no state). Ask
  //    the standalone `get-groups` query and expect a query_result echoing the
  //    request_id with an options array.
  sock.send({ type: 'query', request_id: 'q1', plugin: PLUGIN_ID, query_id: 'get-groups', inputs: {} });
  const q1 = await waitFor(m => m.type === 'query_result' && m.request_id === 'q1', 2000, 'query_result q1');
  check('query get-groups → query_result echoes request_id', q1.request_id === 'q1');
  check('query get-groups → returns option array', Array.isArray(q1.result) && q1.result.length === 2);
  check('query result options are {value,label}', !!q1.result[0] && q1.result[0].value === 'fruit' && q1.result[0].label === 'Fruit');
  check('query result carries no error', q1.error == null);

  // 10. DEPENDENT query — pass the chosen group as an argument and expect the
  //     items for that group (proves args flow through inputs).
  sock.send({ type: 'query', request_id: 'q2', plugin: PLUGIN_ID, query_id: 'get-items', inputs: { group: 'veg' } });
  const q2 = await waitFor(m => m.type === 'query_result' && m.request_id === 'q2', 2000, 'query_result q2');
  check('dependent query get-items(veg) → correct items', Array.isArray(q2.result)
    && q2.result.some(o => o.value === 'carrot') && !q2.result.some(o => o.value === 'apple'));

  // 11. UNKNOWN query → query_result with an error, no crash.
  sock.send({ type: 'query', request_id: 'q3', plugin: PLUGIN_ID, query_id: 'no-such-query', inputs: {} });
  const q3 = await waitFor(m => m.type === 'query_result' && m.request_id === 'q3', 2000, 'query_result q3');
  check('unknown query → query_result carries an error', typeof q3.error === 'string' && q3.error.length > 0);

  finish(results.every(r => r.ok) ? 0 : 1);
}

function finish(code) {
  try { if (child) child.kill(); } catch (_) {}
  try { server.close(); } catch (_) {}
  const passed = results.filter(r => r.ok).length;
  console.log(`\n${passed}/${results.length} checks passed`);
  process.exit(code);
}

server.listen(0, '127.0.0.1', () => {
  const port = server.address().port;
  console.log(`mock backend on 127.0.0.1:${port}, launching plugin…`);
  child = spawn('node', [PLUGIN, '--plugin-id', PLUGIN_ID, '--port', String(port), '--token', TOKEN],
    { stdio: ['ignore', 'inherit', 'inherit'] });
  child.on('exit', (c) => console.log(`plugin exited (${c})`));
});

setTimeout(() => { console.error('overall timeout'); finish(1); }, 15000);
