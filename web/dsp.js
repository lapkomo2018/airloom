"use strict";

class Converter {
  constructor(input, output) {
    this.ratio = input / output;
    this.half = Math.ceil(48 * Math.max(1, this.ratio));
    this.phases = 256;
    this.taps = 2 * this.half;
    this.table = null;
    this.history = new Float32Array(this.taps * 2);
    this.pos = 0;
    if (input !== output) this.build();
  }
  build() {
    const width = this.taps,
      half = this.half,
      n = this.phases;
    const cutoff = this.ratio === 1 ? 1 : 0.925 / Math.max(1, this.ratio);
    const table = (this.table = new Float64Array((n + 1) * width));
    for (let p = 0; p <= n; p++) {
      let sum = 0;
      for (let j = 0; j < width; j++) {
        const x = j - half + 1 - p / n,
          a = Math.PI * x,
          w = a / half;
        const window = 0.42 + 0.5 * Math.cos(w) + 0.08 * Math.cos(2 * w);
        const c = (x === 0 ? cutoff : Math.sin(a * cutoff) / a) * window;
        table[p * width + j] = c;
        sum += c;
      }
      for (let j = 0; j < width; j++) table[p * width + j] /= sum;
    }
  }
  clear() {
    this.history.fill(0);
    this.pos = 0;
  }
  convert(data, correction) {
    const width = this.taps,
      half = this.half,
      size = data.length / 2;
    const frames = new Float32Array(this.history.length + data.length);
    frames.set(this.history);
    frames.set(data, this.history.length);
    this.history.set(frames.subarray(data.length));
    const step = this.ratio * (1 + correction);
    let pos = this.pos + width;
    const end = width + size - half;
    const count = Math.max(0, Math.ceil((end - pos) / step - 1e-9));
    const l = new Float32Array(count),
      r = new Float32Array(count);
    let peak = 0;
    if (step === 1 && Number.isInteger(pos)) {
      for (let i = 0; i < count; i++, pos++) {
        l[i] = frames[2 * pos];
        r[i] = frames[2 * pos + 1];
        peak = Math.max(peak, Math.abs(l[i]), Math.abs(r[i]));
      }
    } else {
      if (!this.table) this.build();
      const t = this.table;
      for (let i = 0; i < count; i++, pos += step) {
        const mid = Math.floor(pos),
          phase = (pos - mid) * this.phases;
        const row = Math.floor(phase),
          f = phase - row,
          base = row * width;
        let k = 2 * (mid - half + 1),
          a = 0,
          b = 0;
        for (let j = base; j < base + width; j++) {
          const c = t[j] + f * (t[j + width] - t[j]);
          a += c * frames[k++];
          b += c * frames[k++];
        }
        l[i] = a;
        r[i] = b;
        peak = Math.max(peak, Math.abs(a), Math.abs(b));
      }
    }
    this.pos = pos - width - size;
    return { l, r, peak };
  }
}
function drift(s, ahead, duration, target) {
  const error = ahead - target + s.converter.half / s.rate;
  s.mean += (error - s.mean) * Math.min(1, duration / 0.8);
  const excess = Math.max(0, Math.abs(s.mean) - 0.0022);
  return Math.sign(s.mean) * Math.min(0.0009, excess * 0.19);
}

if (typeof module !== "undefined") module.exports = { Converter, drift };
