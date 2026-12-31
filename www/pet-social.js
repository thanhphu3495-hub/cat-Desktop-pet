/* CatSocial: cats in roam mode meeting each other. Plain script: browser and node.
 *
 *   const social = CatSocial.create(env)
 *     env: { pets, modeOf(p), W(), H(), yarnEnabled(), walk(p), trot(p), restore(p), strollAway(p, from) }
 *   social.tryStart(p, tMs)  p is choosing its next roam action: maybe start an interaction with another cat (true if it did)
 *   social.tryNap(p, tMs)    p wants a nap: maybe walk over and lie down beside a cat that is already asleep
 *   social.busy(p)           p is in an interaction: roam leaves it alone
 *   social.step(dt, tMs)     every frame, before the cats update
 *   social.steer(p, cur, goal, dt)  keep a walking target from running through other cats
 *   social.cancel(p)         end p's interaction (a click on the yarn, a mode change)
 *
 * Interactions: greet (meet nose to nose, meow, nuzzle), play-fight (face off and swat in turns), chase (tag, then swap),
 * pounce (stalk, crouch, leap, then a chase), steal (snatch the ball another cat is after), nap together.
 * Every move is a walked or trotted target, never a jump, except the pounce's leap (a deliberate dash).
 */
(function (g) {
  'use strict';
  const hyp = Math.hypot, rnd = (a, b) => a + Math.random() * (b - a);
  const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
  const SOCIAL_CHANCE = 0.3;   // when a roaming cat picks its next action, this often it seeks out another cat
  const NAP_JOIN_CHANCE = 0.7; // a cat about to nap lies down beside a sleeping cat this often
  const HOT = 42;              // px at 100% size: a standing cat's paw spot (the target it walks to) is this far ahead of its body
  const REST_HOT = { x: -29, y: 11 }; // px at 100%: the paw spot relative to the body once the cat has turned to the viewer
  const WEIGHTS = { greet: 3, play: 2, chase: 2, pounce: 2, steal: 2 };

  function create(env) {
    const pets = env.pets, acts = [];
    const body = (p) => (p.frameCat ? { x: p.frameCat.x, y: p.frameCat.y } : { x: 0, y: 0 });
    const hot = (p) => (p.frameCat && p.frameCat.hotspot) || body(p);
    const inAct = (p) => acts.find((a) => a.cats.includes(p));
    const busy = (p) => !!inAct(p);
    const roaming = (p) => env.modeOf(p) === 'roam' && !p.demo && !p.heldYarn && !p.fetch;
    const free = (p) => roaming(p) && !p.roam.napping && !p.roam.chasingYarn && !busy(p);
    const asleep = (p) => env.modeOf(p) === 'sleep' || (roaming(p) && p.roam.napping && !busy(p));
    const inBounds = (x, y) => ({ x: clamp(x, 80, Math.max(80, env.W() - 80)), y: clamp(y, 100, Math.max(100, env.H() - 90)) });
    const dist = (p, q) => { const a = body(p), b = body(q); return hyp(a.x - b.x, a.y - b.y); };

    // ---- walking targets: glide at a pace, wait while the cat lags behind (a far target makes the controller dash)
    function drive(p, x, y, speed) {
      const h = hot(p);
      p.drive = { cur: p.drive ? p.drive.cur : { x: h.x, y: h.y }, goal: { x, y }, speed };
    }
    function stepDrive(p, dt, now, ignore) {
      const d = p.drive;
      if (!d) return;
      if (!p.frameCat || p.frameCat.away <= 40 * p.scale) {
        const dx = d.goal.x - d.cur.x, dy = d.goal.y - d.cur.y, l = hyp(dx, dy), s = d.speed * dt;
        if (l <= s) { d.cur.x = d.goal.x; d.cur.y = d.goal.y; } else { d.cur.x += (dx / l) * s; d.cur.y += (dy / l) * s; }
        steer(p, d.cur, null, dt, ignore);
      }
      p.cat.pointerMove(d.cur.x, d.cur.y, now);
    }
    const arrived = (p) => p.drive && hyp(p.drive.goal.x - p.drive.cur.x, p.drive.goal.y - p.drive.cur.y) < 12 * p.scale && p.frameCat && p.frameCat.away < 36;

    // Keep apart: push a walking target out of other cats' bodies (and a goal off them), a few px per frame.
    function steer(p, cur, goal, dt, ignore) {
      for (const q of pets) {
        if (q === p || !q.frameCat || (ignore && ignore.includes(q))) continue;
        const b = body(q), sep = 48 * (p.scale + q.scale);
        let dx = cur.x - b.x, dy = cur.y - b.y, d = hyp(dx, dy);
        if (d < sep) {
          if (d < 1e-3) { dx = 1; dy = 0; d = 1; }
          const k = Math.min(sep - d, 500 * p.scale * dt) / d;
          cur.x += dx * k; cur.y += dy * k;
        }
        if (!goal) continue;
        let gx = goal.x - b.x, gy = goal.y - b.y, gd = hyp(gx, gy);
        if (gd < sep) {
          if (gd < 1e-3) { gx = 1; gy = 0; gd = 1; }
          goal.x = b.x + (gx / gd) * sep; goal.y = b.y + (gy / gd) * sep;
        }
      }
    }

    // ---- life cycle
    function add(a, now) { a.t0 = now; a.done = []; acts.push(a); return true; }
    function finish(a, now, hold) {
      const i = acts.indexOf(a);
      if (i >= 0) acts.splice(i, 1);
      for (const p of a.cats) {
        p.cat.face(null); p.drive = null; env.restore(p);
        p.roam.goal = null;
        p.roam.nextAt = now + ((hold && hold.get(p)) || rnd(1500, 3000));
        p.socialAt = now + rnd(15000, 25000);
      }
    }
    // Run each [seconds, fn] of a timeline once, measured from a.at.
    function timeline(a, now, events) {
      const s = (now - a.at) / 1000;
      events.forEach(([t, fn], i) => { if (s >= t && !a.done.includes(i)) { a.done.push(i); fn(); } });
    }

    // Meet face to face, side by side across the screen: left cat faces right. gap = px between the two bodies.
    function meet(a, b, gap, speed) {
      const [L, R] = body(a).x <= body(b).x ? [a, b] : [b, a];
      const l = body(L), r = body(R), W = env.W();
      const mx = clamp((l.x + r.x) / 2, 140 + gap / 2, Math.max(140 + gap / 2, W - 140 - gap / 2));
      const m = inBounds(mx, (l.y + r.y) / 2);
      drive(L, m.x - gap / 2 + HOT * L.scale, m.y, speed(L));
      drive(R, m.x + gap / 2 - HOT * R.scale, m.y, speed(R));
      return [L, R];
    }
    function faceOff(a) { a.cats[0].cat.face(body(a.cats[1]).x, body(a.cats[1]).y); a.cats[1].cat.face(body(a.cats[0]).x, body(a.cats[0]).y); }
    const both = (a) => a.cats.every(arrived);

    // ---- the interactions
    const start = {
      greet(p, q, now) {
        const cats = meet(p, q, 31 * (p.scale + q.scale), env.walk);
        return add({ kind: 'greet', cats, phase: 'meet', nuzzle: Math.random() < 0.7 }, now);
      },
      play(p, q, now) {
        const cats = meet(p, q, 40 * (p.scale + q.scale), env.trot);
        return add({ kind: 'play', cats, phase: 'meet', swats: Math.round(rnd(5, 8)), turn: Math.random() < 0.5 ? 0 : 1 }, now);
      },
      chase(p, q, now) { return add(chaseOf(p, q), now); },
      pounce(p, q, now) {
        const s = body(p), t = body(q), d = hyp(s.x - t.x, s.y - t.y) || 1, ux = (s.x - t.x) / d, uy = (s.y - t.y) / d;
        const spot = inBounds(t.x + ux * 300 * p.scale, t.y + uy * 300 * p.scale);
        drive(p, spot.x - ux * HOT * p.scale, spot.y - uy * HOT * p.scale, env.walk(p));
        q.drive = null;
        return add({ kind: 'pounce', cats: [p, q], phase: 'approach' }, now);
      },
      steal(p, owner, now) {
        return add({ kind: 'steal', cats: [p], owner, ball: owner.roam.chase, phase: 'go' }, now);
      },
    };
    function chaseOf(chaser, runner) { return { kind: 'chase', cats: [chaser, runner], chaser, runner, swaps: 0, coolUntil: 0 }; }

    function fleePoint(runner, chaser) {
      const r = body(runner), c = body(chaser), s = runner.scale;
      let pt = null;
      for (let i = 0; i < 4; i++) {
        const ang = Math.atan2(r.y - c.y, r.x - c.x) + rnd(-0.9, 0.9) + (i ? (i % 2 ? 1 : -1) * Math.PI / 2 : 0);
        const len = rnd(280, 480) * s;
        pt = inBounds(r.x + Math.cos(ang) * len, r.y + Math.sin(ang) * len * 0.6);
        if (hyp(pt.x - c.x, pt.y - c.y) > hyp(r.x - c.x, r.y - c.y) + 60 * s) break; // not cornered
      }
      return pt;
    }
    const swat = (p) => p.cat.trigger(Math.random() < 0.15 ? 'pawBoth' : Math.random() < 0.5 ? 'pawLeft' : 'pawRight');

    const stepOf = {
      greet(a, now) {
        if (a.phase === 'meet') {
          if (!both(a) && now - a.t0 < 12000) return;
          a.phase = 'hello'; a.at = now; a.cats.forEach((p) => { p.drive = null; }); faceOff(a);
          return;
        }
        const [L, R] = a.cats;
        timeline(a, now, [
          [0.8, () => L.cat.trigger('meow')],
          [1.6, () => R.cat.trigger('meow')],
          [2.7, () => { if (a.nuzzle) { L.cat.trigger('nuzzle'); R.cat.trigger('nuzzle'); } else R.cat.trigger('groom'); }],
          [a.nuzzle ? 5.2 : 7.2, () => finish(a, now)],
        ]);
      },
      play(a, now) {
        if (a.phase === 'meet') {
          if (!both(a) && now - a.t0 < 12000) return;
          a.phase = 'fight'; a.at = now; a.next = now + 800; a.cats.forEach((p) => { p.drive = null; }); faceOff(a);
          return;
        }
        if (now < a.next) return;
        if (a.swats > 0) {
          swat(a.cats[a.turn]); a.turn ^= 1; a.swats--;
          a.next = now + rnd(450, 750);
          return;
        }
        const groomer = a.cats[Math.random() < 0.5 ? 0 : 1]; // whoever lost pretends nothing happened
        groomer.cat.face(null); groomer.cat.trigger('groom');
        finish(a, now, new Map([[groomer, 4600]]));
      },
      chase(a, now) {
        const { chaser, runner } = a;
        if (!runner.drive || arrived(runner)) { const f = fleePoint(runner, chaser); drive(runner, f.x, f.y, env.trot(runner) * 0.9); }
        if (now < a.coolUntil) { chaser.drive = null; return; } // just tagged: catch its breath before giving chase
        const r = body(runner);
        drive(chaser, r.x, r.y, env.trot(chaser));
        if (now - a.t0 > 15000) return finish(a, now);
        if (dist(chaser, runner) > 55 * (chaser.scale + runner.scale) / 2) return;
        swat(chaser);
        a.swaps++;
        if (a.swaps >= 3) return finish(a, now);
        a.chaser = runner; a.runner = chaser; a.coolUntil = now + 900;
        a.runner.drive = null;
      },
      pounce(a, now) {
        const [p, q] = a.cats;
        if (a.phase === 'approach') {
          if (now - a.t0 > 15000) return finish(a, now);
          if (!arrived(p)) return;
          a.phase = 'stalk'; a.at = now; p.drive = null; p.cat.face(body(q).x, body(q).y);
          return;
        }
        if (a.phase === 'stalk') {
          timeline(a, now, [
            [0.5, () => { p.cat.trigger('stalk'); if (q.state === 'idle' || q.state === 'sit') q.cat.trigger('groom'); }],
            [2.4, () => {
              const t = body(q), s = body(p), d = hyp(s.x - t.x, s.y - t.y) || 1;
              a.land = { x: t.x + (s.x - t.x) / d * 35 * p.scale, y: t.y + (s.y - t.y) / d * 35 * p.scale };
              p.cat.face(null); p.cat.setSmoothness(1); p.cat.cancel();
              p.cat.pointerMove(a.land.x, a.land.y, now); // the leap: one far jump, which the controller covers in a dash
              a.phase = 'leap'; a.at = now;
            }],
          ]);
          return;
        }
        if (a.phase === 'leap') {
          const s = body(p), there = hyp(s.x - a.land.x, s.y - a.land.y) < 70 * p.scale;
          if (!a.landed && (there || now - a.at > 700)) {
            a.landed = now; p.cat.trigger('pawBoth'); q.cat.cancel(); q.cat.face(null);
          }
          if (a.landed && now - a.landed > 600) { // the target bolts, the pouncer gives chase
            env.restore(p);
            const c = chaseOf(p, q); c.t0 = now; c.done = [];
            acts[acts.indexOf(a)] = c;
          }
        }
      },
      steal(a, now) {
        const [p] = a.cats, o = a.owner;
        if (a.phase === 'go') {
          const owned = o.roam.chasingYarn && o.roam.chase === a.ball && roaming(o);
          if (!owned || now - a.t0 > 12000) { // too slow: the owner got there first
            p.cat.trigger('groom');
            return finish(a, now, new Map([[p, 4600]]));
          }
          const c = a.ball.center();
          drive(p, c.x, c.y, env.trot(p) * 1.15);
          if (!(hyp(c.x - p.drive.cur.x, c.y - p.drive.cur.y) < 12 * p.scale && p.frameCat.away < 36)) return;
          p.cat.press(Math.random() < 0.5 ? 'left' : 'right', p.drive.cur.x, p.drive.cur.y, now);
          o.roam.chasingYarn = false; o.roam.goal = null;
          a.cats.push(o); o.drive = null; p.drive = null;
          a.phase = 'complain'; a.at = now;
          return;
        }
        timeline(a, now, [
          [0.5, () => { o.cat.face(body(p).x, body(p).y); }],
          [1.0, () => o.cat.trigger('meow')],
          [2.6, () => finish(a, now)],
        ]);
      },
      nap(a, now) {
        const p = a.cats[0], q = a.partner;
        if (!pets.includes(q) || !asleepOrPartner(q) || now - a.t0 > 15000) return finish(a, now);
        if (!arrived(p)) return;
        const i = acts.indexOf(a);
        if (i >= 0) acts.splice(i, 1);
        p.drive = null; p.cat.face(null);
        p.cat.trigger('lieDown');
        p.roam.napping = true; p.roam.goal = null;
        const theirs = q.roam.napping && env.modeOf(q) === 'roam' ? q.roam.nextAt : now + 20000;
        p.roam.nextAt = Math.max(theirs, now + 15000) + rnd(0, 6000);
        p.socialAt = now + rnd(15000, 25000);
      },
    };
    // the nap partner is in the nap interaction, which makes busy() true for nobody else: check it directly
    const asleepOrPartner = (q) => env.modeOf(q) === 'sleep' || (roaming(q) && q.roam.napping);

    // ---- public
    function tryStart(p, now) {
      if (now < (p.socialAt || 0) || Math.random() > SOCIAL_CHANCE) return false;
      const others = pets.filter((q) => q !== p && free(q));
      const owners = env.yarnEnabled() ? pets.filter((q) => q !== p && roaming(q) && q.roam.chasingYarn && q.roam.chase && !busy(q)) : [];
      const far = others.filter((q) => { const d = dist(p, q); return d > 420 * p.scale && d < 1100 * p.scale; });
      const pool = [];
      if (others.length) pool.push('greet', 'play', 'chase');
      if (far.length) pool.push('pounce');
      if (owners.length) pool.push('steal');
      if (!pool.length) return false;
      let r = Math.random() * pool.reduce((s, k) => s + WEIGHTS[k], 0), kind = pool[0];
      for (const k of pool) { r -= WEIGHTS[k]; if (r <= 0) { kind = k; break; } }
      const list = kind === 'pounce' ? far : kind === 'steal' ? owners : others;
      const q = list[Math.floor(Math.random() * list.length)];
      p.roam.chasingYarn = false; p.roam.goal = null;
      if (kind !== 'steal') { q.roam.goal = null; q.cat.cancel(); }
      p.socialAt = now + rnd(15000, 25000);
      return start[kind](p, q, now);
    }

    function tryNap(p, now) {
      const sleepers = pets.filter((q) => q !== p && asleep(q) && dist(p, q) > 100 * p.scale);
      if (!sleepers.length || Math.random() > NAP_JOIN_CHANCE) return false;
      const q = sleepers.reduce((m, x) => (dist(p, x) < dist(p, m) ? x : m));
      const b = body(q), sgn = body(p).x <= b.x ? 1 : -1; // walk in from p's side, lie down on that side of q
      const spot = inBounds(b.x - sgn * 80 * (p.scale + q.scale) / 2, b.y + 4);
      // Lying down, the cat turns to face the viewer round its paw spot: aim that spot so the body lands beside q.
      drive(p, spot.x + REST_HOT.x * p.scale, spot.y + REST_HOT.y * p.scale, env.walk(p));
      return add({ kind: 'nap', cats: [p], partner: q, ignore: [p, q] }, now);
    }

    function step(dt, now) {
      for (const a of acts.slice()) {
        if (a.cats.some((p) => !pets.includes(p) || !roaming(p))) { finish(a, now); continue; }
        stepOf[a.kind](a, now);
      }
      for (const a of acts) for (const p of a.cats) stepDrive(p, dt, now, a.ignore || a.cats);
      // Two idle cats on top of each other (spawned together, or one stopped where the other stood): one steps aside.
      for (const p of pets) {
        if (!free(p) || p.roam.goal || now < (p.sepAt || 0)) continue;
        p.sepAt = now + 500;
        const q = pets.find((x) => x !== p && x.frameCat && !(x.roam && x.roam.napping) && dist(p, x) < 40 * (p.scale + x.scale));
        if (q) env.strollAway(p, body(q));
      }
    }

    function cancel(p, now) { const a = inAct(p); if (a) finish(a, now); }

    return { tryStart, tryNap, busy, step, steer, cancel, acts };
  }

  const api = { create };
  g.CatSocial = api;
  if (typeof module !== 'undefined') module.exports = api;
})(typeof globalThis !== 'undefined' ? globalThis : window);
