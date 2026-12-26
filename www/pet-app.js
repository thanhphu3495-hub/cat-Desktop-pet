/* Desktop Pet runtime built on top of the cat-cursor procedural 3D-to-2D engine. */
(function () {
  'use strict';

  const TAU = Math.PI * 2;
  const SE = Math.sin(CatRig.ELEVATION);
  const CE = Math.cos(CatRig.ELEVATION);
  const HERO = -Math.PI / 4;
  const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);

  const stage = document.getElementById('pet');
  const toastEl = document.getElementById('hud-toast');
  let W = Math.max(1, window.innerWidth);
  let H = Math.max(1, window.innerHeight);
  let dpr = Math.min(window.devicePixelRatio || 1, 2);

  // Each cat and ball has its own small canvas that only moves over the page, so that a frame
  // repaints a few hundred pixels instead of the whole desktop.
  function createSprite() {
    const cv = document.createElement('canvas');
    // Drawn by the CPU on purpose: these are small pictures made of many tiny paths, which cost more to hand to the GPU
    const c = cv.getContext('2d', { alpha: true, colorSpace: 'srgb', willReadFrequently: true });
    let shown = true;
    let at = '';
    let order = '';
    let painted = null;
    let ratio = 0;
    stage.appendChild(cv);

    // `box` is [x0, y0, x1, y1] in page pixels. With a `key` the canvas is repainted only when the key changes.
    function draw(box, z, paint, key) {
      const x = Math.floor(box[0] * dpr);
      const y = Math.floor(box[1] * dpr);
      const w = Math.ceil((Math.ceil(box[2] * dpr) - x) / 32) * 32;
      const h = Math.ceil((Math.ceil(box[3] * dpr) - y) / 32) * 32;
      if (key == null || key !== painted) {
        painted = key;
        if (ratio !== dpr || cv.width < w || cv.height < h || cv.width > w * 2 || cv.height > h * 2) {
          ratio = dpr;
          cv.width = w;
          cv.height = h;
        }
        c.setTransform(1, 0, 0, 1, 0, 0);
        c.clearRect(0, 0, cv.width, cv.height);
        c.setTransform(dpr, 0, 0, dpr, -x, -y);
        paint(c);
      }
      // One canvas pixel on one screen pixel at any display scale, so nothing gets blurred
      const to = `matrix(${1 / dpr}, 0, 0, ${1 / dpr}, ${x / dpr}, ${y / dpr})`;
      if (to !== at) cv.style.transform = at = to;
      if (String(z) !== order) cv.style.zIndex = order = String(z);
      if (!shown) cv.style.display = '';
      shown = true;
    }

    function hide() {
      if (shown) cv.style.display = 'none';
      shown = false;
    }

    return { draw, hide, remove: () => cv.remove() };
  }

  // Screen bounds in physical desktop coordinates (updated by host for DPI accuracy)
  const screenMap = {
    left: 0,
    top: 0,
    width: W,
    height: H,
  };

  // Work area of every monitor in physical desktop coordinates (empty = host does not report them)
  let screens = [];

  function screenBox(i) {
    const s = screens[i];
    if (!s) return { x: 0, y: 0, w: W, h: H };
    const a = toLocal(s[0], s[1]);
    const b = toLocal(s[0] + s[2], s[1] + s[3]);
    return { x: a.x, y: a.y, w: Math.max(1, b.x - a.x), h: Math.max(1, b.y - a.y) };
  }

  function screenAt(x, y) {
    let best = -1;
    let bestD = Infinity;
    for (let i = 0; i < screens.length; i++) {
      const b = screenBox(i);
      const d = Math.hypot(x - clamp(x, b.x, b.x + b.w), y - clamp(y, b.y, b.y + b.h));
      if (d < bestD) { bestD = d; best = i; }
    }
    return best;
  }

  // How much larger or smaller a cat must be drawn to look the same on this monitor: the page has one zoom for all
  // of them. 1 when the host does not send the display scale.
  function screenFit(i) {
    const s = screens[i];
    return s && s[4] > 0 ? clamp(s[4] / (screenMap.width / W), 0.4, 2.5) : 1;
  }

  const pointer = { x: W * 0.5, y: H * 0.5, seen: false };

  let toastTimer = 0;
  function showToast(text) {
    if (!text) return;
    toastEl.textContent = text;
    toastEl.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toastEl.classList.remove('show'), 1800);
  }

  // ------------------------------------------------------------------ Coordinate Mapping (Physical -> CSS px)
  function toLocal(physX, physY) {
    const sw = Math.max(1, screenMap.width);
    const sh = Math.max(1, screenMap.height);
    const lx = ((physX - screenMap.left) / sw) * W;
    const ly = ((physY - screenMap.top) / sh) * H;
    return { x: clamp(lx, 0, W), y: clamp(ly, 0, H) };
  }

  // ------------------------------------------------------------------ Audio (one context and one set of decoded sounds for all cats)
  const audio = { ctx: null, buf: {} };

  function openAudio() {
    if (audio.ctx) return audio.ctx;
    const A = window.AudioContext || window.webkitAudioContext;
    if (!A) return null;
    audio.ctx = new A();
    for (const n in CatSounds) {
      if (typeof CatSounds[n] === 'string') {
        const s = atob(CatSounds[n]);
        const bytes = new Uint8Array(s.length);
        for (let i = 0; i < s.length; i++) bytes[i] = s.charCodeAt(i);
        audio.ctx.decodeAudioData(bytes.buffer, (decoded) => { audio.buf[n] = decoded; }, () => {});
      }
    }
    return audio.ctx;
  }

  // ------------------------------------------------------------------ One cat with its own settings, brain, yarn ball and voice
  const pets = new Map(); // id -> pet; the main cat is id 1

  function createPet(id) {
    // Runtime configuration synced from host
    const cfg = {
      coat: 'kitsune',
      scale: 1.0,
      sound: true,
      soundVolume: 0.75,
      yarnEnabled: true,
      mode: 'follow', // 'follow' | 'roam' | 'sleep'
      reactClicks: true,
      reactScroll: true,
      reactShake: true,
      clickRipples: false,
      showOutline: true,
      showShadow: true,
      showBones: false,
      visible: true,
      cursorOffset: 22,
    };

    // The size on screen: the chosen scale, adjusted to the monitor the cat is on
    let size = cfg.scale;
    let sizeFit = 1;
    let sizeHome = -1;

    function setSize(fit) {
      sizeFit = fit;
      size = cfg.scale * fit;
      cat.setScale(size);
    }

    function stepSize(dt) {
      if (frameCat) {
        // Well inside the next monitor before it counts, so a cat on the border does not flicker
        const b = screenBox(sizeHome);
        const out = Math.hypot(frameCat.x - clamp(frameCat.x, b.x, b.x + b.w), frameCat.y - clamp(frameCat.y, b.y, b.y + b.h));
        if (!screens[sizeHome] || out > 24) sizeHome = screenAt(frameCat.x, frameCat.y);
      }
      const want = screenFit(sizeHome);
      if (want === sizeFit) return;
      const next = sizeFit + (want - sizeFit) * Math.min(1, dt * 7);
      setSize(Math.abs(next - want) < 0.004 ? want : next);
    }

    let home = -1; // index of the monitor a roaming cat stays on

    const roamBox = () => screenBox(cfg.mode === 'roam' ? home : -1);

    // A ball stays on the monitor it lies on; `at` moves it to the monitor under that point
    let ballHome = -1;
    function fitYarn(reset, at) {
      const from = at || (reset ? pointer : yarn.center());
      if (at || reset || !screens[ballHome]) ballHome = screenAt(from.x, from.y);
      const a = screenBox(ballHome);
      yarn.bounds(a.x, a.w, a.y + 32, a.y + a.h - 48, cfg.scale * screenFit(ballHome), reset);
    }

    // ------------------------------------------------------------------ Cat Controller
    const cat = CatController.create({
      x: pointer.seen ? pointer.x : W * 0.5,
      y: pointer.seen ? pointer.y : H * 0.55,
      scale: size,
      reducedMotion: false,
    });
    cat.setBounds(W, H);

    let state = 'idle';
    let frameCat = null;
    let lastCatPos = null;
    let loadLeft = 0;

    cat.on('state', (e) => {
      state = e.state;
    });

    // ------------------------------------------------------------------ Ball of Yarn (exact 3D floor physics from cat-cursor)
    const yarn = (() => {
      const b = {
        x: 0, z: 0, y: 0,
        vx: 0, vz: 0, vy: 0,
        r: 18,
        tail: [],
        m: [0.8, 0.36, 0.48, -0.6, 0.48, 0.64, 0, -0.8, 0.6],
      };
      const box = { x0: 0, x1: 1, z0: 0, z1: 1 };
      let placed = false;

      const strands = [];
      for (let f = 0; f < 3; f++) {
        for (const side of [1, -1]) {
          for (let k = -2; k <= 2; k++) {
            const axis = (f + 1) % 3;
            const d = k * 0.27;
            const q = Math.sqrt(1 - d * d);
            const line = [];
            for (let i = -9; i <= 9; i++) {
              const a = (i / 9) * 0.86;
              const p = [0, 0, 0];
              p[axis] = d;
              p[f] = side * q * Math.cos(a);
              p[3 - f - axis] = q * Math.sin(a);
              if (Math.abs(p[f]) >= Math.max(Math.abs(p[axis]), Math.abs(p[3 - f - axis])) - 0.03) {
                line.push(p);
              }
            }
            if (line.length > 1) strands.push(line);
          }
        }
      }

      function bounds(left, w, top, bottom, scale, reset) {
        b.r = 16 * scale;
        if (reset) {
          placed = false;
          b.tail = [];
          b.vx = b.vz = b.vy = b.y = 0;
        }
        const m = b.r + 12;
        box.x0 = left + m;
        box.x1 = Math.max(box.x0 + 10, left + w - m - b.r * 0.4);
        box.z0 = (top + m * 1.2) / SE;
        box.z1 = Math.max(box.z0 + 10, (bottom - b.r * 0.8) / SE);
        if (!placed) {
          placed = true;
          b.x = left + w * (0.72 - 0.07 * (id - 1)); // side by side, one ball per cat
          b.z = (top + (bottom - top) * 0.78) / SE;
          b.tail = [];
          for (let i = 0; i < 15; i++) {
            b.tail.push({
              x: b.x + b.r * 0.2 + i * b.r * 0.2,
              z: b.z + b.r * 0.5 + Math.sin(i * 0.62) * b.r * 0.42,
            });
          }
        }
        b.x = clamp(b.x, box.x0, box.x1);
        b.z = clamp(b.z, box.z0, box.z1);
      }

      function toss(x, y) {
        b.x = clamp(x != null ? x : W * 0.5, box.x0, box.x1);
        b.z = clamp((y != null ? y : H * 0.5) / SE, box.z0, box.z1);
        b.y = 65;
        const ang = Math.random() * TAU;
        b.vx = Math.cos(ang) * 420;
        b.vz = Math.sin(ang) * 420;
        b.vy = 260;
        b.tail = [];
        for (let i = 0; i < 15; i++) {
          b.tail.push({
            x: b.x + b.r * 0.2 + i * b.r * 0.2,
            z: b.z + b.r * 0.5 + Math.sin(i * 0.62) * b.r * 0.42,
          });
        }
      }

      function roll(dx, dz) {
        const l = Math.hypot(dx, dz);
        if (l < 1e-4) return;
        const a = l / b.r;
        const ux = dz / l;
        const uz = -dx / l;
        const c = Math.cos(a);
        const s = Math.sin(a);
        const t = 1 - c;
        const R = [
          t * ux * ux + c, -s * uz, t * ux * uz,
          s * uz, c, -s * ux,
          t * ux * uz, s * ux, t * uz * uz + c,
        ];
        const m = b.m;
        const o = [];
        for (let i = 0; i < 3; i++) {
          for (let j = 0; j < 3; j++) {
            o.push(R[i * 3] * m[j] + R[i * 3 + 1] * m[3 + j] + R[i * 3 + 2] * m[6 + j]);
          }
        }
        b.m = o;
      }

      function push(vx, vz, up) {
        b.vx += vx;
        b.vz += vz;
        b.vy = Math.max(b.vy, up || 0);
        const v = Math.hypot(b.vx, b.vz);
        const cap = 1500;
        if (v > cap) {
          b.vx *= cap / v;
          b.vz *= cap / v;
        }
      }

      function carry(x, z, dt) {
        const dx = x - b.x;
        const dz = z - b.z;
        const q = 1 - Math.exp(-dt / 0.06);
        const k = 1 / Math.max(dt, 0.004);
        b.x = x;
        b.z = z;
        b.y = b.vy = 0;
        roll(dx, dz);
        b.vx += (dx * k - b.vx) * q;
        b.vz += (dz * k - b.vz) * q;
      }

      function step(dt, isHeld) {
        const v = isHeld ? 0 : Math.hypot(b.vx, b.vz);
        const home = 1 - Math.exp(-dt / 0.09);
        if (!isHeld) {
          for (const [a, lo, hi] of [['x', box.x0, box.x1], ['z', box.z0, box.z1]]) {
            const o = b[a] < lo ? lo - b[a] : b[a] > hi ? hi - b[a] : 0;
            if (o) {
              b[a] += Math.abs(o) < 0.5 ? o : o * home;
              b['v' + a] = 0;
            }
          }
        }
        if (v > 0) {
          const n = Math.max(0, v * Math.exp(-1.05 * dt) - 46 * dt);
          const k = n / v;
          b.vx *= k;
          b.vz *= k;
          const dx = b.vx * dt;
          const dz = b.vz * dt;
          b.x += dx;
          b.z += dz;
          roll(dx, dz);
          if (b.x < box.x0 && b.vx < 0) { b.x = box.x0; b.vx = Math.abs(b.vx) * 0.72; }
          if (b.x > box.x1 && b.vx > 0) { b.x = box.x1; b.vx = -Math.abs(b.vx) * 0.72; }
          if (b.z < box.z0 && b.vz < 0) { b.z = box.z0; b.vz = Math.abs(b.vz) * 0.72; }
          if (b.z > box.z1 && b.vz > 0) { b.z = box.z1; b.vz = -Math.abs(b.vz) * 0.72; }
        }
        if (b.y > 0 || b.vy > 0) {
          b.vy -= 1500 * dt;
          b.y += b.vy * dt;
          if (b.y <= 0) {
            b.y = 0;
            b.vy = b.vy < -90 ? -b.vy * 0.42 : 0;
          }
        }
        let px = b.x;
        let pz = b.z;
        let gap = b.r * 0.55;
        for (let i = 0; i < b.tail.length; i++) {
          const p = b.tail[i];
          const dx = p.x - px;
          const dz = p.z - pz;
          const l = Math.hypot(dx, dz) || 1;
          if (l > gap) {
            const nx = dx / l;
            const nz = dz / l;
            const kink = Math.min(l - gap, gap) * 0.5 * Math.sin(i * 0.75);
            p.x = px + nx * gap - nz * kink;
            p.z = pz + nz * gap + nx * kink;
          }
          px = p.x;
          pz = p.z;
          gap = b.r * 0.24;
        }
      }

      function path(c, pts) {
        c.beginPath();
        c.moveTo(pts[0].x, pts[0].y);
        for (let i = 1; i < pts.length - 1; i++) {
          c.quadraticCurveTo(pts[i].x, pts[i].y, (pts[i].x + pts[i + 1].x) / 2, (pts[i].y + pts[i + 1].y) / 2);
        }
        const e = pts[pts.length - 1];
        c.lineTo(e.x, e.y);
      }

      // Everything draw() can touch
      function extent() {
        let x0 = b.x - b.r * 1.6;
        let x1 = b.x + b.r * 2.2 + b.y * 0.4;
        let y0 = b.z * SE - (b.y + b.r * 2.2) * CE - 10;
        let y1 = b.z * SE + b.r * 1.5 + b.y * 0.1;
        for (const p of b.tail) {
          x0 = Math.min(x0, p.x);
          x1 = Math.max(x1, p.x);
          y0 = Math.min(y0, p.z * SE);
          y1 = Math.max(y1, p.z * SE);
        }
        return [x0 - 10, y0 - 10, x1 + 10, y1 + 10];
      }

      // Changes whenever the drawing does
      function key() {
        let t = 0;
        for (const p of b.tail) t += p.x * 1.3 + p.z;
        return [b.x, b.y, b.z, b.m[0], b.m[4], t].map((v) => v.toFixed(2)).join() + b.r + cfg.showOutline + cfg.showShadow + dpr;
      }

      const center = () => ({ x: b.x, y: b.z * SE - (b.y + b.r) * CE });

      function shadow(c) {
        if (!cfg.showShadow) return;
        const r = b.r;
        const x = b.x + r * 0.5 + b.y * 0.34;
        const y = b.z * SE + r * 0.1 + b.y * 0.08;
        c.fillStyle = 'rgba(0,0,0,.04)';
        for (let i = 0; i < 6; i++) {
          const q = r * (1.22 - i * 0.12);
          c.beginPath();
          c.ellipse(x, y, q, q * SE, 0, 0, TAU);
          c.fill();
        }
      }

      function draw(c) {
        const r = b.r;
        const o = center();
        c.save();
        c.lineCap = c.lineJoin = 'round';
        shadow(c);
        const pts = [{ x: b.x, y: b.z * SE - 2 }].concat(b.tail.map((p) => ({ x: p.x, y: p.z * SE - 1.5 })));
        if (cfg.showOutline) {
          path(c, pts);
          c.strokeStyle = '#F6F6F3';
          c.lineWidth = r * 0.135 + 5;
          c.stroke();
          c.beginPath();
          c.arc(o.x, o.y, r + 3.4, 0, TAU);
          c.fillStyle = '#F6F6F3';
          c.fill();
        }
        path(c, pts);
        c.strokeStyle = '#E9B53A';
        c.lineWidth = r * 0.135;
        c.stroke();
        c.beginPath();
        c.arc(o.x, o.y, r, 0, TAU);
        c.fillStyle = '#E9B53A';
        c.fill();
        c.clip();
        c.strokeStyle = '#B98717';
        c.lineWidth = Math.max(1.3, r * 0.085);
        c.beginPath();
        const m = b.m;
        for (const line of strands) {
          let on = false;
          for (const p of line) {
            const x = m[0] * p[0] + m[1] * p[1] + m[2] * p[2];
            const y = m[3] * p[0] + m[4] * p[1] + m[5] * p[2];
            const z = m[6] * p[0] + m[7] * p[1] + m[8] * p[2];
            if (z * CE + y * SE < 0) { on = false; continue; }
            const sx = o.x + x * r;
            const sy = o.y + (z * SE - y * CE) * r;
            if (on) c.lineTo(sx, sy); else c.moveTo(sx, sy);
            on = true;
          }
        }
        c.stroke();
        c.restore();
      }

      return { b, box, bounds, toss, push, step, carry, center, draw, extent, key, sprite: createSprite(), holder: null };
    })();

    // ------------------------------------------------------------------ Sound Engine (from cat-cursor CatSounds)
    const sound = (() => {
      const buf = audio.buf;
      const loops = {};
      const last = {};
      let audioCtx = null;
      let out = null;
      let sleepAt = -1e9;
      let fall = null;
      let turn = 0;

      function init() {
        if (!cfg.sound) return;
        if (!audioCtx) {
          audioCtx = openAudio();
          if (!audioCtx) return;
          out = audioCtx.createGain();
          out.gain.value = cfg.soundVolume;
          out.connect(audioCtx.destination);
        }
        if (out) out.gain.value = cfg.soundVolume;
        if (audioCtx.state !== 'running') {
          const p = audioCtx.resume();
          if (p) p.catch(() => {});
        }
      }

      const ready = (n) => cfg.sound && audioCtx && audioCtx.state === 'running' && buf[n];
      const voice = () => (cfg.coat === 'orange' ? 0.88 : cfg.coat === 'white' ? 1.12 : 1.04);

      function node(n, rate, gain) {
        const s = audioCtx.createBufferSource();
        const g = audioCtx.createGain();
        s.buffer = buf[n];
        s.playbackRate.value = rate;
        g.gain.value = gain;
        s.connect(g);
        g.connect(out);
        return { s, g };
      }

      function play(n, o) {
        o = o || {};
        if (!ready(n)) return null;
        const t = audioCtx.currentTime;
        const k = o.group || n;
        if (t - (last[k] == null ? -9 : last[k]) < (o.gap || 0.04)) return null;
        last[k] = t;
        const vary = o.vary == null ? 0.1 : o.vary;
        const v = node(n, (o.rate || 1) * (1 + (Math.random() - 0.5) * vary), o.gain || 1);
        v.s.start();
        return v;
      }

      function loop(n, want, o) {
        o = o || {};
        const L = loops[n];
        if (want && !L) {
          if (!ready(n)) return;
          const v = node(n, o.rate || 1, 0);
          const [a, len] = CatSounds.loops[n];
          const t = audioCtx.currentTime;
          v.s.loop = true;
          v.s.loopStart = a;
          v.s.loopEnd = a + len;
          v.g.gain.setValueAtTime(0.0001, t);
          v.g.gain.linearRampToValueAtTime(o.gain || 1, t + (o.fade || 0.2));
          v.s.start(t, a);
          loops[n] = v;
        } else if (!want && L) {
          const t = audioCtx.currentTime;
          L.g.gain.cancelScheduledValues(t);
          L.g.gain.setTargetAtTime(0, t, (o.out || 0.2) / 3);
          try { L.s.stop(t + (o.out || 0.2) * 2); } catch (_) {}
          delete loops[n];
        }
      }

      function hush() {
        for (const n in loops) loop(n, false, { out: 0.05 });
        if (fall) {
          try { fall.s.stop(); } catch (_) {}
          fall = null;
        }
      }

      function meow(loud) {
        init();
        const n = loud > 0.5
          ? 'meow' + (1 + (turn = (turn + 1 + Math.floor(Math.random() * 2)) % 4))
          : 'mew' + (1 + Math.floor(Math.random() * 2));
        play(n, { rate: voice(), gap: loud > 0.5 ? 0.7 : 0.35, group: 'meow' });
      }

      function paw(side) {
        init();
        play(side === 'both' ? 'pats' : 'pat', { vary: 0.16 });
      }

      function change(s, prev) {
        init();
        if (s === 'stretch') play('rub');
        else if (prev === 'stretch' && s !== 'spinFall') play('drop');
        if (s === 'spinFall') fall = play('fall', { vary: 0 });
        else if (prev === 'spinFall') fall = null;
        if (s === 'sleep') sleepAt = performance.now();
      }

      function frame(s) {
        if (!audioCtx || !cfg.sound) {
          hush();
          return;
        }
        if (out) out.gain.value = cfg.soundVolume;
        loop('purr', s === 'purr360', { rate: voice(), fade: 0.35, out: 0.6 });
        loop('roll', s === 'roll', { fade: 0.08, out: 0.12 });
        loop('sleep', s === 'sleep' && performance.now() - sleepAt < 14000, { rate: voice(), fade: 1.2, out: 1.6 });
      }

      function dispose() {
        hush();
        if (out) out.disconnect();
      }

      return { init, hush, meow, paw, change, frame, dispose };
    })();

    const ripples = [];
    cat.on('hit', ({ side, x, y }) => {
      sound.paw(side);
      if (cfg.clickRipples) {
        ripples.push({ x, y, t: 0, s: side === 'both' ? size * 1.35 : size });
      }
      for (const ball of liveYarns()) hitYarn(ball, side, x, y);
    });

    function hitYarn(ball, side, x, y) {
      if (ball.holder) return;
      const s = size;
      const b = ball.b;
      const yaw = frameCat ? frameCat.pose.root.yaw : HERO;
      const dx = b.x - x;
      const dz = b.z - y / SE;
      const d = Math.hypot(dx, dz);
      if (d > b.r + 34 * s) return;
      const turn = side === 'both' ? 0 : side === 'left' ? -0.22 : 0.22;
      const a = yaw + turn;
      const k = d > 4 ? 0.45 / d : 0;
      let vx = Math.sin(a) + dx * k;
      let vz = Math.cos(a) + dz * k;
      const l = Math.hypot(vx, vz) || 1;
      const power = (780 + 160 * s) * (side === 'both' ? 1.4 : 1);
      b.vx *= 0.2;
      b.vz *= 0.2;
      ball.push((vx / l) * power, (vz / l) * power, 220);
    }

    // While a click is being struck the paw aims at the real cursor, not at the offset resting spot.
    let strikeUntil = 0;
    cat.on('hit', () => { if (strikeUntil) strikeUntil = performance.now() + 200; });

    function stepStrike(nowMs) {
      if (!strikeUntil || nowMs < strikeUntil) return;
      strikeUntil = 0;
      if (!leads() || demo || heldYarn || (leftDrag && leftDrag.active)) return;
      chaseCursor(); // back to its place beside the cursor
    }

    cat.on('meow', (e) => sound.meow(e.loud));
    cat.on('state', (e) => sound.change(e.state, e.prev));

    function bumpYarns(c, dt) {
      const s = c.scale;
      const yaw = c.pose.root.yaw;
      const z = c.y / SE;
      const cx = c.x + Math.sin(yaw) * 6 * s;
      const cz = z + Math.cos(yaw) * 6 * s;
      const vx = lastCatPos ? (c.x - lastCatPos.x) / dt : 0;
      const vz = lastCatPos ? (z - lastCatPos.z) / dt : 0;
      lastCatPos = { x: c.x, z };
      for (const ball of liveYarns()) {
        const b = ball.b;
        if (ball.holder || b.y > b.r * 1.5) continue;
        const dx = b.x - cx;
        const dz = b.z - cz;
        const d = Math.hypot(dx, dz) || 1;
        const gap = 13 * s + b.r;
        if (d >= gap) continue;
        const nx = dx / d;
        const nz = dz / d;
        const inward = (vx - b.vx) * nx + (vz - b.vz) * nz;
        b.x += nx * (gap - d);
        b.z += nz * (gap - d);
        if (inward > 0) {
          ball.push(nx * inward * 1.15, nz * inward * 1.15, inward > 480 ? 95 : 0);
        }
      }
    }

    // ------------------------------------------------------------------ Yarn Grab (Alt + Left Drag) & Demo
    let heldYarn = null; // { ball, t, isDemo, freeCarry }
    let underBall = null; // ball between the paws, drawn beneath the cat
    let demo = null;

    function takeYarn(ball, held) {
      ball.holder = id;
      heldYarn = Object.assign({ ball, t: 0 }, held);
    }

    function releaseYarn() {
      if (!heldYarn) return;
      const held = heldYarn;
      heldYarn = null;
      held.ball.holder = null;
      if (!held.freeCarry) cat.drop();
      for (const pet of pets.values()) if (pet.yarn === held.ball) pet.settleYarn();
    }

    function nearYarn(x, y) {
      const o = yarn.center();
      const b = yarn.b;
      const d = Math.hypot(x - o.x, y - o.y);
      if (Math.hypot(b.vx, b.vz) > 25 && d < b.r + 120) return true;
      return d < b.r + 22 || b.tail.some((p) => Math.hypot(x - p.x, y - p.z * SE) < 14);
    }

    // The user picked a ball up: this cat helps to carry it, whichever cat the ball belongs to
    function grabYarn(ball) {
      sound.init();
      leftDrag = null;
      endYarnDemo();
      const near = reaches(pointer);
      if (near) cat.pointerMove(pointer.x, pointer.y, performance.now());
      const grabbedByCat = near && cat.grab({ height: (ball.b.r * 1.45) / size, dy: ball.b.r * CE });
      takeYarn(ball, { isDemo: false, freeCarry: !grabbedByCat });
    }

    // Right click on a ball: flick it without opening the desktop context menu
    function flickYarn(ball) {
      endYarnDemo();
      const nowMs = performance.now();
      const ang = Math.random() * TAU;
      ball.push(Math.cos(ang) * 520, Math.sin(ang) * 520, 240);
      if (cfg.mode !== 'sleep' && reaches(pointer)) {
        setGoal(null);
        cat.pointerMove(pointer.x, pointer.y, nowMs);
        cat.press('right', pointer.x, pointer.y, nowMs);
      }
    }

    function startYarnDemo() {
      if (!cfg.yarnEnabled) {
        cfg.yarnEnabled = true;
        fitYarn(true);
      }
      if (demo || heldYarn || yarn.holder) return;
      const o = yarn.center();
      const dir = o.x > W * 0.5 ? -1 : 1;
      demo = {
        t: 0,
        wait: 0,
        x: o.x,
        y: o.y,
        dir,
        w: Math.min(340, W * 0.4),
        h: Math.min(130, H * 0.25),
      };
      cat.pointerMove(o.x, o.y, performance.now());
    }

    function endYarnDemo() {
      if (!demo) return;
      demo = null;
      if (heldYarn && heldYarn.isDemo) {
        releaseYarn();
        yarn.b.vx = yarn.b.vz = 0;
      }
    }

    function stepYarnDemo(c, dt) {
      const d = demo;
      const o = yarn.center();
      if (!heldYarn) {
        d.wait += dt;
        d.x = o.x;
        d.y = o.y;
        cat.pointerMove(o.x, o.y, performance.now());
        if (c.away > 42 && d.wait < 2.6) return;
        if (!cat.grab({ height: (yarn.b.r * 1.45) / size, dy: yarn.b.r * CE })) {
          endYarnDemo();
          return;
        }
        takeYarn(yarn, { isDemo: true });
      }
      d.t += dt;
      const u = clamp((d.t - 0.35) / 2.9, 0, 1);
      const a = (u * u * (3 - 2 * u)) * TAU;
      const tx = clamp(d.x + d.dir * d.w * (1 - Math.cos(a)) / 2, 60, W - 60);
      const ty = clamp(d.y - d.h * (1 - Math.cos(a)) / 2 - d.h * 0.35 * Math.sin(a), 80, H - 80);
      cat.pointerMove(tx, ty, performance.now());
      if (d.t > 3.6) endYarnDemo();
    }

    // ------------------------------------------------------------------ Autonomous Free-Roam Brain
    const roam = {
      nextAt: 0,
      goal: null, // { x, y, ball, until }: where the cat is heading, or the ball it is after
      x: 0, y: 0, v: 0, // point the cat follows; it moves at a cat's pace
    };
    const PACE = { stroll: 95, chase: 230, sprint: 420, accel: 260 }; // rig units per second (walk up to 185, run above)

    function setGoal(goal) {
      if (goal && !roam.goal && frameCat) {
        roam.x = frameCat.hotspot.x;
        roam.y = frameCat.hotspot.y;
        roam.v = 0;
      }
      roam.goal = goal;
    }

    // The first cat runs after the cursor by whim: it strolls, trots, runs or makes a short dash, looks around now and
    // then, and never takes the straight line. Rig units and seconds.
    const LEAD = { accel: 1300, brake: 1700, click: 760, grip: 800 };
    const GAITS = [
      // speed range, seconds, how likely when the cursor is near / far
      { v: [110, 160], t: [0.7, 1.6], near: 4, far: 0.2 },
      { v: [210, 300], t: [0.6, 1.5], near: 4, far: 1.8 },
      { v: [380, 520], t: [0.6, 1.4], near: 0.6, far: 4 },
      { v: [640, 820], t: [0.35, 0.7], near: 0, far: 2 },
      { v: [0, 0], t: [0.35, 1.1], near: 0.7, far: 0.6 }, // stops to look
    ];
    const between = (a, b) => a + Math.random() * (b - a);

    function pickGait(g, left, nowMs) {
      const far = clamp((left - 150) / 550, 0, 1);
      const odds = GAITS.map((k) => (k.v[1] === 0 && (g.paused || left < 150) ? 0 : k.near + (k.far - k.near) * far));
      let roll = Math.random() * odds.reduce((a, b) => a + b, 0);
      const k = GAITS[Math.max(0, odds.findIndex((w) => (roll -= w) < 0))];
      g.paused = k.v[1] === 0;
      g.pace = between(...k.v);
      g.until = nowMs + between(...k.t) * 1000;
      g.bendTo = between(-0.75, 0.75);
    }

    function wander(g, d, dt, nowMs) {
      const s = size;
      const left = d / s;
      const called = !!chase.pounce; // clicked: no dawdling
      if (!g.until || nowMs > g.until) pickGait(g, left, nowMs);
      const pace = called ? LEAD.click : g.pace;
      const want = Math.min(pace, Math.sqrt(2 * LEAD.brake * left) + 8) * s;
      roam.v += clamp(want - roam.v, -LEAD.brake * 1.5 * s * dt, LEAD.accel * s * dt);
      g.bend = (g.bend || 0) + ((called ? 0 : g.bendTo) - (g.bend || 0)) * Math.min(1, dt * 3);
      return g.bend * clamp((left - 40) / 260, 0, 1); // the last steps go straight to the spot
    }

    // Move the followed point towards the goal and return the floor distance that is left
    function walk(dt, nowMs) {
      const g = roam.goal;
      const to = g.ball ? g.ball.center() : g;
      const dx = to.x - roam.x;
      const dz = (to.y - roam.y) / SE;
      const d = Math.hypot(dx, dz);
      const s = size;
      let bend = 0;
      if (g.lead) {
        bend = wander(g, d, dt, nowMs);
      } else {
        const accel = PACE.accel * s;
        const hurry = g.ball || g.follow;
        const cruise = (g.follow && d > 500 * s ? PACE.sprint : hurry && d > 90 * s ? PACE.chase : PACE.stroll) * s;
        const want = Math.min(cruise, Math.sqrt(2 * accel * d) + 8 * s);
        roam.v += clamp(want - roam.v, -accel * 2 * dt, accel * dt);
      }
      const k = d > 0 ? Math.min(1, (roam.v * dt) / d) : 1;
      const cos = Math.cos(bend);
      const sin = Math.sin(bend);
      roam.x = clamp(roam.x + (dx * cos - dz * sin) * k, 16, W - 16);
      roam.y = clamp(roam.y + (dx * sin + dz * cos) * SE * k, 24, H - 16);
      cat.pointerMove(roam.x, roam.y, nowMs);
      return d * (1 - k);
    }

    // In a pack only the first cat stays at the cursor. The others keep it company from random spots around it.
    const leads = () => {
      for (const pet of pets.values()) if (pet.cfg.visible && pet.cfg.mode === 'follow') return pet.cfg === cfg;
      return false;
    };
    // The first cat runs after the cursor at its own pace instead of being glued to it
    const NEAR = 70; // rig units: within one pounce of the cursor
    const chase = { startAt: 0, pounce: null, slack: 26, dx: 0, dy: 0 };
    const reaches = (p, units = NEAR) => !!frameCat && floorDist(frameCat.hotspot, p) < units * size;

    // Where the cat wants to stand: another place beside the cursor after every run
    function pickPlace() {
      const side = Math.random() < 0.5 ? -1 : 1;
      chase.dx = cfg.cursorOffset ? side * between(cfg.cursorOffset, cfg.cursorOffset + 22) : side * between(0, 35);
      chase.dy = cfg.cursorOffset ? between(3, 15) : between(0, 10);
      chase.slack = between(45, 130);
    }

    function place() {
      if (chase.pounce) return applyOffset(pointer.x, pointer.y);
      return {
        x: clamp(pointer.x + chase.dx * size, 16, W - 16),
        y: clamp(pointer.y + chase.dy * size, 24, H - 16),
      };
    }

    function chaseCursor() {
      pickPlace();
      const to = place();
      setGoal({ x: to.x, y: to.y, follow: true, lead: true, paused: true });
    }

    function strikeAt(side, p, nowMs) {
      setGoal(null);
      chase.pounce = null;
      strikeUntil = nowMs + 900; // fallback; the 'hit' event shortens it
      cat.press(side, p.x, p.y, nowMs);
    }

    function stepLead(dt, nowMs) {
      const clings = (heldYarn && !heldYarn.freeCarry) || (leftDrag && leftDrag.active);
      if (demo || clings || strikeUntil) {
        setGoal(null);
        return;
      }
      if (chase.pounce) {
        // Clicked while the cat was still on its way: it strikes when it gets there
        if (nowMs > chase.pounce.until) chase.pounce = null;
        else if (reaches(pointer, 45)) {
          strikeAt(chase.pounce.side, pointer, nowMs);
          return;
        }
      }
      const to = place();
      if (roam.goal) {
        roam.goal.x = to.x;
        roam.goal.y = to.y;
        roam.goal.lead = true;
        if (walk(dt, nowMs) < 2) setGoal(null);
        chase.startAt = 0;
      } else if (frameCat && floorDist(frameCat.hotspot, to) > (chase.pounce ? 26 : chase.slack) * size) {
        // It takes a cat a moment to notice
        if (!chase.startAt) chase.startAt = nowMs + between(150, 900);
        if (chase.pounce || nowMs >= chase.startAt) chaseCursor();
      } else {
        chase.startAt = 0;
      }
    }

    const company = { spot: null, moveAt: 0, bored: 0 };

    function pickSpot() {
      const s = size;
      const a = screenBox(screenAt(pointer.x, pointer.y));
      const others = [];
      for (const pet of pets.values()) if (pet.cfg !== cfg && pet.cfg.visible) others.push(pet.place());
      let best = null;
      let bestRoom = -1;
      for (let i = 0; i < 12; i++) {
        const ang = Math.random() * TAU;
        const r = (75 + Math.random() * 165) * s;
        const p = {
          x: clamp(pointer.x + Math.cos(ang) * r, a.x + 40, a.x + a.w - 40),
          y: clamp(pointer.y + Math.sin(ang) * r * SE, a.y + 60, a.y + a.h - 40),
        };
        const room = Math.min(60 * s, floorDist(p, pointer), ...others.map((o) => floorDist(p, o)));
        if (room > bestRoom) { bestRoom = room; best = p; }
      }
      return best;
    }

    function stepCompany(dt, nowMs) {
      if (demo || heldYarn) {
        setGoal(null);
        company.spot = null;
        return;
      }
      const s = size;
      const d = company.spot ? floorDist(company.spot, pointer) : Infinity;
      if (d > 290 * s || d < 45 * s || nowMs > company.bored) {
        // The cursor left or came too close, or the cat fancies another spot: react after a moment
        if (!company.moveAt) company.moveAt = nowMs + 120 + Math.random() * 700;
        if (nowMs >= company.moveAt) {
          company.moveAt = 0;
          company.spot = pickSpot();
          company.bored = nowMs + 7000 + Math.random() * 14000;
          setGoal({ x: company.spot.x, y: company.spot.y, follow: true });
        }
      } else {
        company.moveAt = 0;
      }
      if (roam.goal && walk(dt, nowMs) < 2) setGoal(null);
    }

    const inside = (a, p) => p.x >= a.x && p.x <= a.x + a.w && p.y >= a.y && p.y <= a.y + a.h;

    function stepRoam(dt, nowMs) {
      if (demo || heldYarn) {
        setGoal(null);
        return;
      }
      if (home < 0 && screens.length) {
        // Settle on the monitor the user is working on and stay there
        home = screenAt(pointer.x, pointer.y);
      }
      const area = roamBox();
      const g = roam.goal;
      if (g) {
        const lost = g.ball && (g.ball.holder || !liveYarns().includes(g.ball) || !inside(area, g.ball.center()));
        if (lost || nowMs > g.until) {
          setGoal(null);
          roam.nextAt = nowMs + 600 + Math.random() * 1200;
          return;
        }
        const left = walk(dt, nowMs);
        if (g.ball && left < g.ball.b.r + 8 * size) {
          const o = g.ball.center();
          cat.press(Math.random() < 0.5 ? 'left' : 'right', o.x, o.y, nowMs);
          setGoal(null);
          roam.nextAt = nowMs + 1400 + Math.random() * 1800;
        } else if (!g.ball && left < 2) {
          setGoal(null);
          roam.nextAt = nowMs + 1200 + Math.random() * 3000;
        }
        return;
      }
      if (nowMs < roam.nextAt) return;

      const roll = Math.random();
      const balls = liveYarns().filter((y) => !y.holder && inside(area, y.center()));
      if (balls.length && roll < 0.32) {
        // Chase and swat a ball of yarn, its own or another cat's
        setGoal({ ball: balls[Math.floor(Math.random() * balls.length)], until: nowMs + 14000 });
      } else if (roll < 0.44) {
        // Rest / nap for a bit
        cat.trigger('lieDown');
        roam.nextAt = nowMs + 5500 + Math.random() * 6500;
      } else if (roll < 0.52 && screenAt(pointer.x, pointer.y) === home) {
        // Visit near the user's real cursor
        setGoal({
          x: clamp(pointer.x + (Math.random() - 0.5) * 140, area.x + 80, area.x + area.w - 80),
          y: clamp(pointer.y + (Math.random() - 0.5) * 100, area.y + 100, area.y + area.h - 90),
          until: nowMs + 25000,
        });
      } else if (roll >= 0.52 && roll < 0.58) {
        // Stretch or purr happily
        cat.trigger(Math.random() < 0.5 ? 'stretch' : 'purr360');
        roam.nextAt = nowMs + 2600 + Math.random() * 1800;
      } else {
        // Stroll to a spot nearby
        const from = frameCat ? frameCat.hotspot : pointer;
        const ang = Math.random() * TAU;
        const len = (140 + Math.random() * 340) * size;
        setGoal({
          x: clamp(from.x + Math.cos(ang) * len, area.x + Math.min(140, area.w * 0.12), area.x + area.w - Math.min(140, area.w * 0.12)),
          y: clamp(from.y + Math.sin(ang) * len * SE, area.y + Math.min(130, area.h * 0.14), area.y + area.h - Math.min(100, area.h * 0.12)),
          until: nowMs + 25000,
        });
      }
    }

    function applyOffset(lx, ly) {
      if (!cfg.cursorOffset || heldYarn) return { x: lx, y: ly };
      // Keep the cat slightly beside the cursor tip so it never blocks text editing
      const ox = lx + cfg.cursorOffset * size;
      const oy = ly + cfg.cursorOffset * 0.55 * size;
      return {
        x: clamp(ox, 16, W - 16),
        y: clamp(oy, 24, H - 16),
      };
    }

    // ------------------------------------------------------------------ Rendering
    function drawRipple(r, z) {
      const u = r.t / 0.48;
      const e = 1 - Math.pow(1 - u, 3);
      const q = r.s * (8 + 30 * e);
      r.sprite = r.sprite || createSprite();
      r.sprite.draw([r.x - q - 4, r.y - q - 4, r.x + q + 4, r.y + q + 4], z, (ctx) => {
        ctx.beginPath();
        ctx.ellipse(r.x, r.y, q, q * SE, 0, 0, TAU);
        ctx.fillStyle = `rgba(0,0,0,${0.06 * (1 - u)})`;
        ctx.fill();
        ctx.lineWidth = 2.2 * (1 - u) + 0.5;
        ctx.strokeStyle = `rgba(246,246,243,${0.85 * (1 - u)})`;
        ctx.stroke();
      });
    }

    let lastSentYarn = { x: -9999, y: -9999, r: -1 };
    function syncYarnHitbox(force) {
      if (!window.petAPI || !window.petAPI.updateYarnHitbox) return;
      if (!cfg.visible || !cfg.yarnEnabled) {
        if (force || lastSentYarn.r !== 0) {
          lastSentYarn = { x: 0, y: 0, r: 0 };
          window.petAPI.updateYarnHitbox(0, 0, 0, id);
        }
        return;
      }
      const o = yarn.center();
      const r = Math.round(yarn.b.r + 12);
      const ox = Math.round(o.x);
      const oy = Math.round(o.y);
      if (force || Math.abs(ox - lastSentYarn.x) >= 2 || Math.abs(oy - lastSentYarn.y) >= 2 || Math.abs(r - lastSentYarn.r) >= 2) {
        lastSentYarn = { x: ox, y: oy, r };
        window.petAPI.updateYarnHitbox(ox, oy, r, id);
      }
    }

    function update(dt) {
      lastDt = dt;
      if (!cfg.visible) {
        sound.frame('');
        return;
      }

      const nowMs = performance.now();
      if (loadLeft > 0) {
        loadLeft = Math.max(0, loadLeft - dt);
        if (!loadLeft) cat.setLoading(false);
      }

      if (cfg.mode === 'roam') {
        stepRoam(dt, nowMs);
      } else if (cfg.mode === 'follow') {
        if (leads()) stepLead(dt, nowMs);
        else stepCompany(dt, nowMs);
      }
      stepStrike(nowMs);
      stepSize(dt);

      const c = (frameCat = cat.update(dt, nowMs));
      sound.frame(state);

      if (demo) stepYarnDemo(c, dt);

      if (heldYarn) {
        const ball = heldYarn.ball;
        const b = ball.b;
        heldYarn.t += dt;
        if (heldYarn.freeCarry) {
          const k = 1 - Math.exp(-dt / 0.025);
          ball.carry(b.x + (pointer.x - b.x) * k, b.z + ((pointer.y + b.r * CE) / SE - b.z) * k, dt);
        } else {
          const g = c.grip ? c.grip.g : 0;
          const hx = c.hotspot.x;
          const hy = c.hotspot.y + b.r * CE;
          const k = Math.max(1 - Math.exp(-dt / 0.035), Math.min(1, heldYarn.t / 0.3));
          const yaw = c.pose.root.yaw;
          const gx = c.grip ? c.grip.x + Math.sin(yaw) * b.r * 0.85 : 0;
          const gy = c.grip ? c.grip.y + Math.cos(yaw) * b.r * 0.85 * SE : 0;
          const tx = hx + (gx - hx) * g;
          const ty = hy + (gy - hy) * g;
          ball.carry(b.x + (tx - b.x) * k, b.z + (ty / SE - b.z) * k, dt);
        }
        lastCatPos = null;
      } else {
        bumpYarns(c, dt);
      }

      if (heldYarn && c.grip) underBall = heldYarn.ball;
      else if (underBall && !c.grip) {
        const b = underBall.b;
        if (Math.hypot(b.x - c.x, b.z - c.y / SE) >= 30 * c.scale + b.r) underBall = null;
      }

      for (let i = ripples.length; i--;) {
        ripples[i].t += dt;
        if (ripples[i].t >= 0.48) dropRipple(i);
      }
    }

    function dropRipple(i) {
      const [r] = ripples.splice(i, 1);
      if (r.sprite) r.sprite.remove();
    }

    // Runs after every cat has pushed the balls
    function updateYarn(dt) {
      if (cfg.visible && cfg.yarnEnabled) yarn.step(dt, !!yarn.holder);
      syncYarnHitbox(false);
    }

    const sprite = createSprite();
    let paintedAt = -1e9;
    let paintNo = 0;
    let quick = false; // running: a stroll needs fewer poses to look smooth
    let restRate = 0; // above 0 while the cat rests

    function drawCat(z) {
      const c = frameCat;
      const s = c.scale;
      // Room for every pose, tail, outline and effect of the engine
      // The picture moves at full rate, but the pose is redrawn less often, and a resting cat does not follow the
      // rate of the one that runs
      const nowMs = performance.now();
      const fps = strikeUntil || heldYarn ? quality.run : restRate || (quick ? quality.pose : quality.step);
      if (nowMs - paintedAt > 1000 / fps - 7) {
        paintedAt = nowMs;
        paintNo++;
        work.poses++;
      }
      const box = [c.x - 100 * s, c.y - 138 * s, c.x + 106 * s, c.y + 46 * s];
      sprite.draw(box, z, (ctx) => CatRig.draw(ctx, c.pose, {
        x: c.x,
        y: c.y,
        scale: s,
        outline: cfg.showOutline,
        shadow: cfg.showShadow,
        debug: cfg.showBones,
        view: [0, 0, W, H],
        coat: cfg.coat,
        detail: quality.detail,
      }), paintNo);
    }

    // Frames per second this cat needs right now: breathing looks the same at a lower rate
    let lastAt = null;
    let lastDt = 0;
    function rate() {
      if (!cfg.visible) return 0;
      const b = yarn.b;
      const rolling = cfg.yarnEnabled && (yarn.holder || b.y > 0 || Math.hypot(b.vx, b.vz) > 1);
      const step = frameCat && lastAt ? Math.hypot(frameCat.x - lastAt.x, frameCat.y - lastAt.y) : 0;
      const pace = step / Math.max(lastDt, 0.001) / size;
      lastAt = frameCat && { x: frameCat.x, y: frameCat.y };
      const still = pace <= 5 && !roam.goal && (state === 'sleep' || state === 'idle');
      quick = pace > 160;
      const calm = state === 'sleep' ? quality.sleep : quality.rest;
      restRate = still && !heldYarn && !demo && !strikeUntil ? calm : 0;
      if (rolling || heldYarn || demo || strikeUntil || ripples.length || quick) return quality.run;
      return still ? calm : quality.walk;
    }

    const live = () => cfg.visible && cfg.yarnEnabled;
    const under = () => (cfg.visible && frameCat ? underBall : null);
    const floorY = () => (cfg.visible && frameCat ? frameCat.y : null);
    const drawRipples = (z) => { if (cfg.visible) ripples.forEach((r) => drawRipple(r, z)); };
    function hideSprites() {
      if (!cfg.visible) sprite.hide();
      if (!live()) yarn.sprite.hide();
    }
    const settleYarn = () => fitYarn(false, yarn.center());

    function resize() {
      cat.setBounds(W, H);
      fitYarn(false);
      lastCatPos = null;
    }

    // ------------------------------------------------------------------ Host Bridge (Fast String + JSON)
    function applyConfig(next, silent) {
      if (!next) return;
      if (next.coat && CatRig.COATS[next.coat]) {
        cfg.coat = next.coat;
      }
      if (typeof next.scale === 'number' && next.scale > 0.2) {
        cfg.scale = next.scale;
        setSize(sizeFit);
        fitYarn(false);
      }
      if (typeof next.sound === 'boolean') {
        cfg.sound = next.sound;
        if (cfg.sound) sound.init(); else sound.hush();
      }
      if (typeof next.soundVolume === 'number') {
        cfg.soundVolume = clamp(next.soundVolume, 0, 1);
      }
      if (typeof next.yarnEnabled === 'boolean') {
        const was = cfg.yarnEnabled;
        cfg.yarnEnabled = next.yarnEnabled;
        if (!was && cfg.yarnEnabled) fitYarn(true);
        if (!cfg.yarnEnabled) {
          endYarnDemo();
          dropYarn(yarn);
        }
      }
      if (typeof next.mode === 'string' && ['follow', 'roam', 'sleep'].includes(next.mode)) {
        const prevMode = cfg.mode;
        cfg.mode = next.mode;
        if (cfg.mode !== prevMode) {
          home = -1;
          setGoal(null);
          company.spot = null;
        }
        if (leftDrag) { if (leftDrag.active) cat.drop(); leftDrag = null; }
        if (cfg.mode === 'sleep') {
          endYarnDemo();
          cat.trigger('lieDown');
        } else if (cfg.mode === 'roam') {
          roam.nextAt = performance.now() + 200;
        } else if (prevMode === 'sleep' && leads()) {
          chaseCursor();
        }
      }
      if (typeof next.reactClicks === 'boolean') cfg.reactClicks = next.reactClicks;
      if (typeof next.reactScroll === 'boolean') cfg.reactScroll = next.reactScroll;
      if (typeof next.reactShake === 'boolean') cfg.reactShake = next.reactShake;
      if (typeof next.clickRipples === 'boolean') cfg.clickRipples = next.clickRipples;
      if (typeof next.showOutline === 'boolean') cfg.showOutline = next.showOutline;
      if (typeof next.showShadow === 'boolean') cfg.showShadow = next.showShadow;
      if (typeof next.showBones === 'boolean') cfg.showBones = next.showBones;
      if (typeof next.visible === 'boolean') {
        cfg.visible = next.visible;
        if (!cfg.visible) {
          if (leftDrag) { if (leftDrag.active) cat.drop(); leftDrag = null; }
          releaseYarn();
          dropYarn(yarn);
          while (ripples.length) dropRipple(0);
        }
      }
      if (typeof next.cursorOffset === 'number') cfg.cursorOffset = clamp(next.cursorOffset, 0, 80);

      if (!silent && next.toast) showToast(next.toast);
    }

    function handleAction(action, payload) {
      sound.init();
      const nowMs = performance.now();
      switch (action) {
        case 'meow':
          cat.meow(payload && payload.loud != null ? payload.loud : 1);
          break;
        case 'purr':
          cat.trigger('purr360');
          break;
        case 'spinFall':
          cat.trigger('spinFall');
          break;
        case 'stretch':
          cat.trigger('stretch');
          break;
        case 'roll':
          cat.trigger('roll');
          break;
        case 'sleep':
          cat.trigger('lieDown');
          break;
        case 'pawBoth':
          cat.trigger('pawBoth');
          break;
        case 'loading':
          loadLeft = loadLeft > 0 ? 0 : 5;
          cat.setLoading(loadLeft > 0);
          showToast(loadLeft > 0 ? 'Đang loading...' : 'Hết loading!');
          break;
        case 'tossYarn':
          cfg.yarnEnabled = true;
          dropYarn(yarn);
          fitYarn(false, pointer);
          yarn.toss(pointer.x, pointer.y);
          showToast('Ném cuộn len mới!');
          break;
        case 'demoYarn':
          startYarnDemo();
          showToast('Bé mèo đang ôm cuộn len!');
          break;
        case 'toast':
          showToast(payload && payload.text);
          break;
      }
    }

    const hand = { x: 0, y: 0, t: 0, v: 0 }; // the real cursor and its smoothed speed, in rig units per second
    let leftDrag = null; // { x0, y0, active } — web-style long stretch & paws-on-drag when dragging files/windows!

    function onFastMessage(str) {
      const type = str.charAt(0);
      const parts = str.slice(2).split(',');
      const nowMs = performance.now();

      if (type === 'm') {
        const p = pointer;
        if (!cfg.visible) return;
        const gap = Math.max(nowMs - hand.t, 8) / 1000;
        const speed = floorDist(p, hand) / gap / size;
        hand.v += (speed - hand.v) * Math.min(1, gap / 0.08);
        hand.x = p.x;
        hand.y = p.y;
        hand.t = nowMs;
        const tooFast = hand.v > LEAD.grip;

        if (heldYarn && !heldYarn.isDemo) {
          if (heldYarn.freeCarry) return;
          if (tooFast) {
            // The cat cannot hold on: the ball stays with the cursor
            heldYarn.freeCarry = true;
            cat.drop();
          } else {
            cat.pointerMove(p.x, p.y, nowMs);
          }
          return;
        }
        if (leads() && !demo) {
          if (cfg.reactShake) {
            if (reaches(p, 4 * NEAR)) cat.feel(p.x, p.y, nowMs);
            else cat.unfeel();
          }
          if (leftDrag && cfg.reactClicks) {
            const far = Math.hypot(p.x - leftDrag.x0, p.y - leftDrag.y0) > 10;
            if (!leftDrag.active && far && !tooFast && reaches(p)) {
              leftDrag.active = true;
              cat.grab({ height: 18, dy: 0 });
            } else if (leftDrag.active && tooFast) {
              leftDrag.active = false; // lost its grip, runs after the cursor again
              cat.drop();
            }
            if (leftDrag.active) cat.pointerMove(p.x, p.y, nowMs);
          }
        }
        return;
      }

      if (type === 'd') {
        const btn = +parts[0];
        const p = pointer;
        if (!cfg.visible) return;
        sound.init();
        if (!cfg.reactClicks || cfg.mode === 'sleep') return;
        if (leads()) {
          if (btn === 0) {
            leftDrag = { x0: p.x, y0: p.y, active: false };
          }
          const side = btn === 1 ? 'right' : btn === 2 ? 'both' : 'left';
          if (reaches(p)) strikeAt(side, p, nowMs);
          else chase.pounce = { side, until: nowMs + 2500 };
        }
        return;
      }

      if (type === 'u') {
        const btn = +parts[0];
        if (btn === 0) {
          if (leftDrag) {
            if (leftDrag.active) cat.drop();
            leftDrag = null;
          }
          if (heldYarn && !heldYarn.isDemo) {
            const b = heldYarn.ball.b;
            releaseYarn();
            const v = Math.hypot(b.vx, b.vz);
            const k = v < 60 ? 0 : Math.min(1, 1100 / v);
            b.vx *= k;
            b.vz *= k;
          }
        }
        return;
      }

      if (type === 'w') {
        if (!cfg.visible || !cfg.reactScroll || cfg.mode === 'sleep') return;
        cat.scroll(+parts[0], +parts[1], nowMs);
        return;
      }

      if (type === 'v') {
        if (!cfg.visible) return;
        sound.init();
        cat.meow(+parts[0]);
        return;
      }
    }

    // The monitor layout changed: pick a home monitor again
    function relayout() {
      home = -1;
      ballHome = -1;
      sizeHome = -1;
      setGoal(null);
      fitYarn(false);
    }

    function dispose() {
      releaseYarn();
      dropYarn(yarn);
      while (ripples.length) dropRipple(0);
      sprite.remove();
      yarn.sprite.remove();
      sound.dispose();
    }

    fitYarn(true);
    sound.init();
    return {
      cfg, cat, yarn, stateName: () => state, update, updateYarn, rate, drawCat, drawRipples, hideSprites, live, under, floorY, nearYarn, grabYarn, flickYarn, releaseYarn, settleYarn,
      catX: () => frameCat.x,
      // Where the cat is, or where it is heading
      place: () => company.spot || (frameCat ? frameCat.hotspot : pointer),
      minds: () => cfg.visible && (cfg.mode === 'follow' || !!heldYarn),
      holds: (ball) => !!heldYarn && heldYarn.ball === ball,
      resize, relayout, syncYarnHitbox, applyConfig, handleAction, onFastMessage, dispose,
    };
  }

  // ------------------------------------------------------------------ Pack: every cat shares this page, canvas and host bridge
  const floorDist = (a, b) => Math.hypot(a.x - b.x, (a.y - b.y) / SE);

  const liveYarns = () => [...pets.values()].filter((p) => p.live()).map((p) => p.yarn);

  function dropYarn(ball) {
    for (const pet of pets.values()) if (pet.holds(ball)) pet.releaseYarn();
  }

  // Every cat and ball shares one floor: whatever stands lower on the screen is in front
  function drawAll() {
    const items = [];
    const under = new Map();
    for (const pet of pets.values()) {
      pet.hideSprites();
      pet.drawRipples(0);
      const y = pet.floorY();
      if (y == null) continue;
      items.push({ y, draw: pet.drawCat });
      if (pet.under()) under.set(pet.under(), y - 0.01);
    }
    for (const ball of liveYarns()) {
      const y = under.has(ball) ? under.get(ball) : ball.b.z * SE;
      items.push({ y, draw: (z) => ball.sprite.draw(ball.extent(), z, ball.draw, ball.key()) });
    }
    items.sort((a, b) => a.y - b.y);
    items.forEach((it, i) => it.draw(i + 1));
  }

  // Frames per second while running, walking, resting and asleep; how often the pose is redrawn in a run and in a stroll; and how
  // coarse the drawing is. One choice for the whole page.
  const QUALITY = {
    saver: { run: 30, walk: 30, rest: 10, sleep: 5, pose: 15, step: 15, detail: 2.1 },
    balanced: { run: 60, walk: 40, rest: 15, sleep: 8, pose: 30, step: 20, detail: 1.7 },
    smooth: { run: 60, walk: 60, rest: 20, sleep: 10, pose: 60, step: 30, detail: 1.35 },
  };
  let quality = QUALITY.balanced;

  function petFor(id) {
    if (!pets.has(id)) pets.set(id, createPet(id));
    return pets.get(id);
  }

  // ------------------------------------------------------------------ Frame loop, no faster than the cats need
  let prevTs = 0;
  let turn = 0; // only the latest queued frame runs
  let timer = 0;
  let wakeUntil = 0;

  function queue(delay) {
    const mine = ++turn;
    const run = () => requestAnimationFrame((ts) => { if (mine === turn) tick(ts); });
    clearTimeout(timer);
    if (delay > 0) timer = setTimeout(run, delay);
    else run();
  }

  // Something happened: run at full rate for a moment
  function wake() {
    const now = performance.now();
    if (now >= wakeUntil) queue(0);
    wakeUntil = now + 400;
  }

  // For the host's CPU report: what the page did since the last call
  const work = { frames: 0, poses: 0, ms: 0, at: performance.now() };
  window.__petWork = () => {
    const now = performance.now();
    const s = Math.max(0.001, (now - work.at) / 1000);
    const name = Object.keys(QUALITY).find((k) => QUALITY[k] === quality);
    const list = [...pets.values()].map((p) => `${p.cfg.mode}/${p.stateName()}x${p.cfg.scale}`).join(' ');
    const text = `${name}, ${Math.round(work.frames / s)} fps, ${Math.round(work.poses / s)} poses/s, ${(work.ms / s / 10).toFixed(1)}% script, ${list}`;
    Object.assign(work, { frames: 0, poses: 0, ms: 0, at: now });
    return text;
  };

  function tick(ts) {
    const began = performance.now();
    work.frames++;
    const gap = ts - (prevTs || ts - 16);
    const dt = Math.min(gap / 1000, 0.1);
    prevTs = ts;
    for (const pet of pets.values()) pet.update(dt);
    for (const pet of pets.values()) pet.updateYarn(dt);
    drawAll();
    work.ms += performance.now() - began;
    let rate = 0;
    for (const pet of pets.values()) rate = Math.max(rate, pet.rate());
    if (performance.now() < wakeUntil) rate = Math.max(rate, quality.walk);
    // Sleep through most of the gap: on a fast display every requested frame costs, even an empty one
    if (rate) queue(1000 / rate - 6); // hidden cats: nothing runs until the next wake()
  }

  window.addEventListener('resize', () => {
    W = Math.max(1, window.innerWidth);
    H = Math.max(1, window.innerHeight);
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    for (const pet of pets.values()) pet.resize();
    wake();
  });

  // `id` is optional: hosts that run a single cat never send it
  function applyConfig(next, silent, id) {
    if (next && QUALITY[next.quality]) quality = QUALITY[next.quality];
    petFor(id || 1).applyConfig(next, silent);
    wake();
  }

  // `ids` is optional: without it the action goes to every cat
  function handleAction(action, payload, ids) {
    for (const [id, pet] of [...pets]) {
      if (ids && !ids.includes(id)) continue;
      if (action === 'remove') {
        pet.dispose();
        pets.delete(id);
      } else {
        pet.handleAction(action, payload);
      }
    }
    wake();
  }

  function yarnAt(p, near) {
    let best = null;
    let bestD = Infinity;
    for (const pet of pets.values()) {
      if (!pet.live() || (near && !pet.nearYarn(p.x, p.y))) continue;
      const o = pet.yarn.center();
      const d = Math.hypot(p.x - o.x, p.y - o.y);
      if (d < bestD) { bestD = d; best = pet.yarn; }
    }
    return best;
  }

  // The cat that plays when the user touches a ball: one that follows the cursor if there is any, else the closest
  function playmate(p) {
    let best = null;
    let bestD = Infinity;
    for (const pet of pets.values()) {
      if (!pet.cfg.visible) continue;
      const y = pet.floorY();
      const x = y == null ? 0 : pet.catX();
      const d = Math.hypot(p.x - x, p.y - (y || 0)) + (pet.cfg.mode === 'follow' ? 0 : pet.cfg.mode === 'roam' ? 1e5 : 2e5);
      if (d < bestD) { bestD = d; best = pet; }
    }
    return best;
  }

  // Fast string protocol from C# for high-frequency mouse/wheel events:
  // "m:<physX>,<physY>"
  // "d:<btn>,<physX>,<physY>,<alt>"  (btn: 0=left,1=right,2=middle)
  // "u:<btn>,<physX>,<physY>"
  // "w:<dx>,<dy>"
  // "v:<loud>"  (volume key)
  // "b:<left>,<top>,<width>,<height>" (physical monitor bounds)
  // "s:<x>,<y>,<w>,<h>;..." (physical work area of each monitor)
  function onFastMessage(str) {
    const type = str.charAt(0);
    const parts = str.slice(2).split(',');

    if (type === 's') {
      screens = str.slice(2).split(';').map((r) => r.split(',').map(Number)).filter((r) => r.length >= 4 && r[2] > 0 && r[3] > 0);
      for (const pet of pets.values()) pet.relayout();
      wake();
      return;
    }

    if (type === 'b') {
      screenMap.left = +parts[0];
      screenMap.top = +parts[1];
      screenMap.width = Math.max(1, +parts[2]);
      screenMap.height = Math.max(1, +parts[3]);
      for (const pet of pets.values()) pet.syncYarnHitbox(true);
      wake();
      return;
    }

    // The mouse alone matters only to cats that follow it
    if (type !== 'm' || [...pets.values()].some((pet) => pet.minds())) wake();

    if (type === 'm' || type === 'd') {
      const p = type === 'm' ? toLocal(+parts[0], +parts[1]) : toLocal(+parts[1], +parts[2]);
      pointer.x = p.x;
      pointer.y = p.y;
      pointer.seen = true;
      if (type === 'd') {
        // 1 = Alt held, 2 = the host swallowed a click on a ball. One cat reacts, the others keep out of it.
        const btn = +parts[0];
        const flag = +parts[3] || 0;
        const ball = flag === 2 ? yarnAt(p) : flag === 1 && btn === 0 ? yarnAt(p, true) : null;
        const pet = ball && playmate(p);
        if (pet) {
          dropYarn(ball);
          if (btn === 0) pet.grabYarn(ball); else pet.flickYarn(ball);
        }
        if (ball || flag === 2) return;
      }
    }

    for (const pet of pets.values()) pet.onFastMessage(str);
  }

  // Listen to Electron preload bridge OR WebView2 host messages
  if (window.petAPI) {
    window.petAPI.onFastMessage(onFastMessage);
    window.petAPI.onConfig((data) => applyConfig(data && data.config, !!(data && data.silent), data && data.cat));
    window.petAPI.onAction((data) => handleAction(data && data.action, data && data.payload, data && data.cats));
  } else if (window.chrome && window.chrome.webview) {
    window.chrome.webview.addEventListener('message', (e) => {
      const data = e.data;
      if (typeof data === 'string') {
        onFastMessage(data);
        return;
      }
      if (data && typeof data === 'object') {
        if (data.type === 'config') applyConfig(data.config, !!data.silent);
        else if (data.type === 'action') handleAction(data.action, data.payload);
      }
    });
  }

  // Expose debug API
  const main = petFor(1);
  window.DesktopPet = { cfg: main.cfg, cat: main.cat, yarn: main.yarn, pets, applyConfig, handleAction, onFastMessage };

  // Boot
  queue(0);

  if (window.petAPI) {
    window.petAPI.sendReady();
  } else if (window.chrome && window.chrome.webview) {
    window.chrome.webview.postMessage({ type: 'ready' });
  }
})();
