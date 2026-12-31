"use strict";
const assert = require("node:assert/strict");
const { Converter, drift } = require("../web/dsp.js");

function tone(input, hz, count, offset = 0) {
  const x = new Float32Array(count * 2);
  for (let i = 0; i < count; i++)
    x[2 * i] = 0.7 * Math.sin(((offset + i) * 2 * Math.PI * hz) / input);
  return x;
}
function check(input, output, hz, stop = false) {
  const c = new Converter(input, output);
  let n = 0,
    total = 0,
    power = 0,
    error = 0,
    max = 0;
  const times = [];
  for (let block = 0; block < 100; block++) {
    const size = input / 100 + (block % 2 === 0 ? -17 : 17);
    const x = tone(input, hz, size, n);
    n += size;
    const start = performance.now();
    const { l, r } = c.convert(x, 0);
    times.push(performance.now() - start);
    for (let j = 0; j < l.length; j++, total++) {
      const want = 0.7 * Math.sin((total * 2 * Math.PI * hz) / output);
      if (total < 256) continue;
      assert.equal(r[j], 0);
      if (input === output) assert.equal(l[j], Math.fround(want));
      const delta = stop ? l[j] : l[j] - want;
      error += delta ** 2;
      max = Math.max(max, Math.abs(delta));
      power += want ** 2;
    }
  }
  assert(Math.abs(total - (output * (n - c.half)) / input) < 1.001);
  const db = 10 * Math.log10(error / power);
  times.sort((a, b) => a - b);
  console.log(
    input,
    "→",
    output,
    hz,
    "Hz",
    stop ? "alias" : "relative error",
    db.toFixed(2),
    "dB, peak",
    max.toExponential(2),
    "median",
    times[49].toFixed(3),
    "ms",
  );
  assert(db < (stop ? -75 : -68));
}
for (const hz of [997, 10000, 18000]) {
  check(48000, 48000, hz);
  check(44100, 48000, hz);
  check(96000, 48000, hz);
  check(48000, 44100, hz);
}
check(96000, 48000, 30000, true);
check(192000, 48000, 33000, true);

for (const ppm of [-250, 250]) {
  const s = { converter: new Converter(48000, 48000), rate: 48000, mean: 0 };
  let next = 0.019,
    old = 0.02,
    resets = 0,
    low = 1,
    high = 0;
  for (let i = 0; i < 60000; i++) {
    const now = i * 0.01 * (1 + ppm * 1e-6) + 0.0015 * Math.sin(i * 0.71);
    const ahead = next - now;
    if (old < now + 0.002 || old > now + 0.046) {
      old = now + 0.02;
      resets++;
    }
    old += 0.01;
    low = Math.min(low, ahead);
    high = Math.max(high, ahead);
    next += 0.01 / (1 + drift(s, ahead, 0.01, 0.02));
  }
  console.log(
    "600 s simulated",
    ppm,
    "ppm, playback lead",
    (low * 1000).toFixed(2),
    (high * 1000).toFixed(2),
    "ms, uncorrected threshold crossings",
    resets,
  );
  assert(low > 0.011 && high < 0.027 && resets > 0);
}
