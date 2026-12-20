// Slice renderer: draws the open menu's items as *pieces of the object* (stone slabs, glass
// segments, leaves…) instead of a ring of circles. A theme opts in with `slices` in theme.json:
//
//   "slices": {
//     "inner": 64, "outer": 128,      ring radii (px)
//     "gap": 4.5,                     the joint between two slices (px, constant along the ring)
//     "corner": 4,                    corner rounding (px)
//     "bevel": 5.5, "height": 9,      edge bevel width and the slab's height (px, for lighting)
//     "border": 7, "field": 2.6,      a sunken field `border` px in from the edge, `field` px deep (0 = none)
//     "lift": 6,                      how far the hovered slice rises (px)
//     "maps": { "albedo": "stone-albedo.webp", "normal": "stone-normal.webp", "rough": "stone-rough.webp" },
//     "mapSpan": 272,                 px the maps cover (centred on the ring)
//     "brightness": 1.4,              albedo gain
//     "light": [-0.55, 0.62, 0.75],   key light direction (x right, y up, z out of the screen)
//     "glow": "accent-color",         the CSS colour the hovered slice's rim burns with
//     "ringSpacing": 9.6              optional: px of ring (at its middle) per item; with more items
//                                     than fit, the whole composition scales up (the theme's CSS
//                                     sizes its art by --nd-ring-scale, set on the center node, and
//                                     sets the same --sibling-spacing so the icons sit on the slices)
//   }
//
// Or with painted art instead of maps (image mode): one slice drawn for a ring of `tileSpan`
// degrees, pointing up, in a square frame `tileFrame` px across centred on the ring's centre
// (art/templates/template-slice.png in nervedeck-themes). Each item's wedge is filled with it,
// warped to fit, so any count and any submenu gap works; `tileHover` (optional) fades in as an
// item lifts:
//
//   "slices": { "inner": 64, "outer": 128, "tile": "slice.webp", "tileHover": "slice-hover.webp",
//               "tileSpan": 45, "tileFrame": 400, "lift": 1, "glow": "accent-color" }
//
// The renderer is one WebGL canvas that moves into whichever node is the center (so it rides the
// menu's own transitions), cut live from that center's children's wedges: any number of items,
// and submenus with their gap for the way back, all fit. The theme supplies data and images only;
// it never runs code. Without WebGL2 nothing is drawn and the center gets no `nd-sliced` class, so
// a theme's CSS can fall back to its own item look.

const MAX = 32;
const VERT = `#version 300 es
in vec2 pos; out vec2 v; void main() { v = pos; gl_Position = vec4(pos, 0, 1); }`;

const FRAG = `#version 300 es
precision highp float;
in vec2 v; out vec4 o;
uniform sampler2D albedo, normalMap, roughMap, tile, tileHover;
uniform int tileMode;
uniform float tileHalf, tileFrame;
uniform float starts[${MAX}], spans[${MAX}], lift[${MAX}], appear[${MAX}];
uniform int count;
uniform float rIn, rOut, gap, corner, bevel, height, border, fieldDepth, liftPx, halfSize, mapSpan, gain, ringScale;
uniform float liftMax; // the highest lift this frame: 0 skips the glow search
uniform vec3 light, glow;

const float TAU = 6.28318530718;

float angleOf(vec2 p) { return mod(atan(p.x, p.y) + TAU, TAU); }          // 0 = up, clockwise

// The slice index under p (by angle), or -1 in the gap of an open parent wedge.
int sliceAt(vec2 p) {
  float a = angleOf(p);
  for (int i = 0; i < ${MAX}; i++) {
    if (i >= count) break;
    if (mod(a - starts[i] + TAU, TAU) <= spans[i]) return i;
  }
  return -1;
}

// Signed distance (px, + inside) to slice i, with rounded corners. Slices grow in when they
// appear: their radii scale from the ring's middle.
float sliceDist(vec2 p, int i) {
  float g = appear[i];
  float mid = 0.5 * (rIn + rOut);
  float r = mid + (length(p) - mid) / max(mix(0.55, 1.0, g), 0.001);
  float hw = spans[i] * 0.5;
  float da = mod(angleOf(p) - (starts[i] + hw) + TAU * 1.5, TAU) - TAU * 0.5;
  float side = (hw - abs(da)) * r - gap * 0.5;
  float dr = min(r - rIn, rOut - r);
  if (side > corner && dr > corner) return min(side, dr);
  return corner - length(max(vec2(corner - side, corner - dr), 0.0));
}

float heightAt(vec2 p, int i) {
  float d = sliceDist(p, i);
  if (d <= 0.0) return 0.0;
  float h = smoothstep(0.0, bevel, d);
  float f = fieldDepth > 0.0 ? smoothstep(border, border + 2.2, d) : 0.0;
  return height * h - fieldDepth * f + liftPx * lift[i];
}

// Image mode: the painted slice, warped from its own wedge into slice i's. Returns premultiplied RGBA.
vec4 tileAt(vec2 p, int i, float hoverMix) {
  float g = appear[i];
  float mid = 0.5 * (rIn + rOut);
  float r = mid + (length(p) - mid) / max(mix(0.55, 1.0, g), 0.001);
  float hw = spans[i] * 0.5;
  float da = mod(angleOf(p) - (starts[i] + hw) + TAU * 1.5, TAU) - TAU * 0.5;
  if (abs(da) > hw) return vec4(0.0);
  float ca = da / hw * tileHalf;
  vec2 q = vec2(r * sin(ca), r * cos(ca));
  vec2 uv = q / tileFrame + 0.5;
  uv.y = 1.0 - uv.y;
  vec4 a = texture(tile, uv);
  vec4 b = texture(tileHover, uv);
  return mix(a, b, hoverMix) * g;
}

void mainTile(vec2 p) {
  int i = sliceAt(p);
  vec4 c = i >= 0 ? tileAt(p, i, lift[i]) : vec4(0.0);
  // Shadow and the hovered slice's glow, in the joints and round the ring.
  vec2 away = -normalize(light.xy) * 1.6;
  float sh = 0.0;
  vec3 halo = vec3(0.0);
  for (int k = 1; k <= 6; k++) {
    vec2 q = p - away * float(k);
    int j = sliceAt(q);
    if (j >= 0) sh += tileAt(q, j, 0.0).a * (0.12 + 0.08 * lift[j]);
    // The glow only exists round a lifted slice; with none, skip its 24 lookups per pixel.
    if (liftMax <= 0.01) continue;
    for (int s = 0; s < 4; s++) {
      vec2 dq = vec2(cos(float(s) * 1.5708), sin(float(s) * 1.5708)) * float(k) * 1.5;
      int h = sliceAt(p + dq);
      if (h >= 0 && lift[h] > 0.01) halo += glow * tileAt(p + dq, h, 1.0).a * lift[h] * 0.045;
    }
  }
  float under = clamp(sh, 0.0, 0.8) * (1.0 - c.a);
  vec3 col = c.rgb * (1.0 + 0.22 * (i >= 0 ? lift[i] : 0.0));
  vec3 glowCol = halo * (1.0 - c.a);
  float a = clamp(c.a + under + length(glowCol), 0.0, 1.0);
  o = vec4(col + glowCol, a);
}

void main() {
  // Everything is drawn in the theme's own units; a ring grown for many items scales them all.
  vec2 p = v * halfSize / ringScale;
  if (tileMode == 1) { mainTile(p); return; }
  vec2 uv = p / mapSpan + 0.5;
  uv.y = 1.0 - uv.y;
  int i = sliceAt(p);
  float d = i >= 0 ? sliceDist(p, i) : -1.0;

  if (d <= 0.0) {
    // A joint or the open gap: the slabs' soft shadow, cast away from the light.
    vec2 away = -normalize(light.xy) * 1.6;
    float sh = 0.0;
    for (int k = 1; k <= 6; k++) {
      vec2 q = p - away * float(k);
      int j = sliceAt(q);
      if (j >= 0 && sliceDist(q, j) > 0.0) sh += (0.13 + 0.08 * lift[j]) * appear[j];
    }
    float r = length(p);
    o = vec4(0.0, 0.0, 0.0, clamp(sh, 0.0, 0.8) * step(rIn - 12.0, r) * step(r, rOut + 12.0));
    return;
  }

  float e = 0.75;
  float hx = heightAt(p + vec2(e, 0.0), i) - heightAt(p - vec2(e, 0.0), i);
  float hy = heightAt(p + vec2(0.0, e), i) - heightAt(p - vec2(0.0, e), i);
  vec3 tn = texture(normalMap, uv).xyz * 2.0 - 1.0;
  vec3 n = normalize(vec3(-hx / (2.0 * e), -hy / (2.0 * e), 1.0) + vec3(tn.x, -tn.y, 0.0) * 0.9);

  vec3 base = texture(albedo, uv).rgb * gain + 0.01;
  float ro = texture(roughMap, uv).r;
  float field = fieldDepth > 0.0 ? smoothstep(border, border + 2.2, d) : 0.0;
  float edge = 1.0 - smoothstep(0.0, bevel, d);
  base *= mix(1.0, 0.72, field);
  base = mix(base, base * 1.5 + 0.03, edge * 0.45);

  vec3 L = normalize(light);
  vec3 L2 = normalize(vec3(-light.x, -light.y, light.z * 0.8));
  float diff = max(dot(n, L), 0.0);
  float rim = max(dot(n, L2), 0.0);
  float spec = pow(max(dot(n, normalize(L + vec3(0.0, 0.0, 1.0))), 0.0), mix(60.0, 8.0, ro)) * (1.0 - ro) * 0.6;
  float ao = mix(0.55, 1.0, smoothstep(0.0, 3.0, d)) * mix(0.82, 1.0, 1.0 - field * (1.0 - smoothstep(border, border + 6.0, d)));
  vec3 col = base * (0.28 + 1.25 * diff * vec3(1.0, 0.92, 0.82) + 0.35 * rim * vec3(0.6, 0.75, 1.0)) * ao + spec * vec3(1.0, 0.95, 0.88);

  float h = lift[i];
  col *= 1.0 + 0.32 * h;
  col += glow * h * (0.9 * (1.0 - smoothstep(0.0, 3.0, d)) + 0.18 * field);
  float a = smoothstep(0.0, 1.0, d) * appear[i];
  o = vec4(col * a, a);
}`;

const ease = (t) => 1 - Math.pow(1 - Math.min(Math.max(t, 0), 1), 3);

const reducedMotion = typeof window !== "undefined" ? window.matchMedia?.("(prefers-reduced-motion: reduce)") : null;
let probe = null; // one 2D context that normalises CSS colours

function cssColor(el, name) {
  const v = getComputedStyle(el).getPropertyValue(`--${name}`).trim();
  probe ??= document.createElement("canvas").getContext("2d");
  probe.fillStyle = "#000000"; // what an unparsable colour reads as (a fresh context's default)
  probe.fillStyle = v || "#ffffff";
  const hex = probe.fillStyle; // normalised to #rrggbb or rgba()
  const m = hex.startsWith("#")
    ? [1, 3, 5].map((k) => parseInt(hex.slice(k, k + 2), 16))
    : (hex.match(/[\d.]+/g) ?? ["255", "255", "255"]).slice(0, 3).map(Number);
  return m.map((c) => c / 255);
}

export class SliceRenderer {
  /** `spec`: theme.json's `slices`; `baseUrl`: the theme's folder (maps are relative to it). */
  constructor(spec, baseUrl) {
    this.spec = spec;
    this.canvas = document.createElement("canvas");
    this.canvas.className = "nd-slices";
    this.canvas.setAttribute("aria-hidden", "true");
    this.gl = this.canvas.getContext("webgl2", { premultipliedAlpha: true, antialias: false, alpha: true });
    this.ok = !!this.gl && this.init(baseUrl);
    this.center = null;
    this.slices = [];
    this.raf = 0;
    // Per-frame uniforms, allocated once.
    this.arrays = { starts: new Float32Array(MAX), spans: new Float32Array(MAX), lift: new Float32Array(MAX), appear: new Float32Array(MAX) };
  }

  init(baseUrl) {
    const gl = this.gl;
    const prog = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]]) {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
        console.warn("slices: shader", gl.getShaderInfoLog(s));
        return false;
      }
      gl.attachShader(prog, s);
    }
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return false;
    gl.useProgram(prog);
    this.prog = prog;
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, "pos");
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    // Uniform locations, looked up once (draw() sets eight of them every frame).
    const locations = new Map();
    this.u = (name) => {
      if (!locations.has(name)) locations.set(name, gl.getUniformLocation(prog, name));
      return locations.get(name);
    };
    // Maps start as one neutral texel and fill in once their images arrive.
    const maps = this.spec.maps ?? {};
    const tileMode = !!this.spec.tile;
    const files = [maps.albedo, maps.normal, maps.rough, this.spec.tile, this.spec.tileHover ?? this.spec.tile];
    ["albedo", "normalMap", "roughMap", "tile", "tileHover"].forEach((name, k) => {
      const t = gl.createTexture();
      gl.activeTexture(gl.TEXTURE0 + k);
      gl.bindTexture(gl.TEXTURE_2D, t);
      const neutral = [[128, 128, 128, 255], [128, 128, 255, 255], [180, 180, 180, 255], [0, 0, 0, 0], [0, 0, 0, 0]][k];
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(neutral));
      gl.uniform1i(this.u(name), k);
      const file = files[k];
      if (!file) return;
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.src = `${baseUrl}/${file}`;
      img.decode().then(() => {
        gl.activeTexture(gl.TEXTURE0 + k);
        gl.bindTexture(gl.TEXTURE_2D, t);
        // Painted tiles carry alpha: upload them premultiplied, as the canvas composites.
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, k >= 3);
        gl.texImage2D(gl.TEXTURE_2D, 0, k === 0 ? gl.SRGB8_ALPHA8 : gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
        this.draw();
      }).catch((e) => console.warn("slices: map", file, e));
    });
    const s = this.spec;
    gl.uniform1f(this.u("rIn"), s.inner ?? 64);
    gl.uniform1f(this.u("rOut"), s.outer ?? 128);
    gl.uniform1f(this.u("gap"), s.gap ?? 4);
    gl.uniform1f(this.u("corner"), s.corner ?? 4);
    gl.uniform1f(this.u("bevel"), s.bevel ?? 5);
    gl.uniform1f(this.u("height"), s.height ?? 9);
    gl.uniform1f(this.u("border"), s.border ?? 7);
    gl.uniform1f(this.u("fieldDepth"), s.field ?? 0);
    gl.uniform1f(this.u("liftPx"), s.lift ?? 6);
    gl.uniform1f(this.u("mapSpan"), s.mapSpan ?? 2 * (s.outer ?? 128) + 16);
    gl.uniform1f(this.u("gain"), s.brightness ?? 1);
    gl.uniform3fv(this.u("light"), s.light ?? [-0.55, 0.62, 0.75]);
    gl.uniform1i(this.u("tileMode"), tileMode ? 1 : 0);
    gl.uniform1f(this.u("tileHalf"), ((s.tileSpan ?? 45) / 2) * Math.PI / 180);
    gl.uniform1f(this.u("tileFrame"), s.tileFrame ?? 400);
    return true;
  }

  /** Move into `centerItem`'s node and cut its children; slices grow in, one after the other. */
  attach(centerItem) {
    if (!this.ok) return;
    const children = (centerItem.children ?? []).filter((c) => c.renderData?.wedge);
    const div = centerItem.renderData.nodeDiv;
    this.center?.renderData?.nodeDiv?.classList.remove("nd-sliced");
    this.center = centerItem;
    if (!children.length || centerItem.dial) {
      this.canvas.remove();
      return;
    }
    div.classList.add("nd-sliced");
    const first = children[0].renderData.nodeDiv;
    if (first.parentNode === div) div.insertBefore(this.canvas, first);
    else div.appendChild(this.canvas);
    // Many items: grow the ring (and with it the theme's art) so each keeps its share of arc.
    const mid = ((this.spec.inner ?? 64) + (this.spec.outer ?? 128)) / 2;
    const k = this.spec.ringSpacing ? Math.max(1, (this.spec.ringSpacing * children.length) / mid) : 1;
    div.style.setProperty("--nd-ring-scale", String(k));
    this.scale = k;
    const size = 2 * ((this.spec.outer ?? 128) + 14) * k;
    Object.assign(this.canvas.style, {
      position: "absolute", left: `${-size / 2}px`, top: `${-size / 2}px`, width: `${size}px`, height: `${size}px`, pointerEvents: "none",
    });
    this.size = size;
    const now = performance.now();
    this.slices = children.map((c, i) => ({
      item: c,
      start: c.renderData.wedge.start,
      span: c.renderData.wedge.end - c.renderData.wedge.start,
      lift: 0, liftTo: 0,
      born: now + i * 28,
    }));
    this.glow = cssColor(div, this.spec.glow ?? "accent-color");
    this.resize();
    this.animate();
  }

  hover(item) {
    for (const s of this.slices) s.liftTo = s.item === item ? 1 : 0;
    this.animate();
  }

  press(item) {
    for (const s of this.slices) if (s.item === item) s.lift = 0.2;
    this.animate();
  }

  resize() {
    // Draw at device pixels, through any CSS zoom on the way (the editor magnifies its canvas).
    const rect = this.canvas.getBoundingClientRect();
    const scale = (rect.width && this.size ? rect.width / this.size : 1) * (window.devicePixelRatio || 1);
    const px = Math.round(this.size * scale);
    if (this.canvas.width !== px) this.canvas.width = this.canvas.height = px;
  }

  animate() {
    if (this.raf || !this.ok) return;
    const step = () => {
      this.raf = 0;
      const busy = this.draw();
      if (busy) this.raf = requestAnimationFrame(step);
    };
    this.raf = requestAnimationFrame(step);
  }

  /** Draw once; true while something is still moving. */
  draw() {
    if (!this.ok || !this.slices.length || !this.canvas.isConnected) return false;
    const gl = this.gl;
    const now = performance.now();
    const reduced = !!reducedMotion?.matches;
    let busy = false;
    const n = Math.min(this.slices.length, MAX);
    const { starts, spans, lift, appear } = this.arrays;
    let liftMax = 0;
    for (let i = 0; i < n; i++) {
      const s = this.slices[i];
      s.lift += (s.liftTo - s.lift) * (reduced ? 1 : 0.28);
      if (Math.abs(s.liftTo - s.lift) > 0.002) busy = true;
      else s.lift = s.liftTo;
      const t = reduced ? 1 : ease((now - s.born) / 320);
      if (t < 1) busy = true;
      const rad = Math.PI / 180;
      starts[i] = (((s.start % 360) + 360) % 360) * rad;
      spans[i] = s.span * rad;
      lift[i] = s.lift;
      appear[i] = t;
      liftMax = Math.max(liftMax, s.lift);
    }
    gl.useProgram(this.prog);
    gl.uniform1fv(this.u("starts"), starts);
    gl.uniform1fv(this.u("spans"), spans);
    gl.uniform1fv(this.u("lift"), lift);
    gl.uniform1fv(this.u("appear"), appear);
    gl.uniform1i(this.u("count"), n);
    gl.uniform1f(this.u("liftMax"), liftMax);
    gl.uniform1f(this.u("halfSize"), this.size / 2);
    gl.uniform1f(this.u("ringScale"), this.scale ?? 1);
    gl.uniform3fv(this.u("glow"), this.glow ?? [1, 0.55, 0.15]);
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    return busy;
  }

  /** The menu closed: take the canvas out, keep the context and textures for the next open. */
  detach() {
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.center?.renderData?.nodeDiv?.classList.remove("nd-sliced");
    this.center = null;
    this.slices = [];
    this.canvas.remove();
  }

  destroy() {
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.canvas.remove();
    this.gl?.getExtension("WEBGL_lose_context")?.loseContext();
    this.ok = false;
  }
}
