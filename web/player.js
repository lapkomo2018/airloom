"use strict";

const $ = (id) => document.getElementById(id);
let connection = null,
  target = 0.02;
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const strands = Array.from({ length: 18 }, (_, i) => {
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("fill", "none");
  path.setAttribute("stroke", i % 5 === 0 ? "#cdfa75" : "#a49bff");
  path.setAttribute("stroke-width", "1.35");
  $("wave").append(path);
  return path;
});
function draw(peak = 0) {
  const energy = still ? 0 : Math.min(1, Math.sqrt(peak));
  const time = energy ? performance.now() * 0.004 : 0;
  strands.forEach((path, i) => {
    const t = i / (strands.length - 1);
    const points = [];
    for (let x = 0; x <= 480; x += 5) {
      const u = x / 480;
      const a = (22 + 14 * energy) * Math.sin(3.14 * u) + 8;
      const y = 55 + 25 * (t - 0.5) + a * Math.sin(11 * u + 3 * t + energy * Math.sin(time));
      points.push(x + "," + y.toFixed(2));
    }
    path.setAttribute("d", "M" + points.join(" L"));
  });
}
draw();

function status(text, error = false) {
  $("status").textContent = text;
  $("status").className = error ? "error" : "";
}
function reset(s) {
  const now = s.ctx.currentTime;
  if (s.bus) {
    s.bus.gain.cancelScheduledValues(now);
    s.bus.gain.setTargetAtTime(0, now, 0.0006);
  }
  s.sources.forEach((node) => node.stop(now + 0.004));
  s.sources.clear();
  s.bus = null;
  s.next = 0;
  s.mean = 0;
  s.expected = null;
  s.offset = Infinity;
}
function schedule(s, packet, now) {
  const header = new DataView(packet);
  const frame = header.getUint32(4, true);
  const data = new Float32Array(packet, 8);
  const ahead = s.next - now;
  if (ahead > target + 0.026) return;
  const restart = s.expected !== frame || ahead < 0.003 || !s.bus;
  s.expected = (frame + data.length / 2) >>> 0;
  if (restart) {
    s.converter.clear();
    s.mean = 0;
    if (ahead < target - 0.004)
      s.next = Math.round((now + target) * s.ctx.sampleRate) / s.ctx.sampleRate;
  }
  const adjust = restart ? 0 : drift(s, ahead, data.length / (2 * s.rate), target);
  const { l, r, peak } = s.converter.convert(data, adjust);
  if (!l.length) return;
  if (restart) {
    const fade = Math.min(Math.ceil(0.0015 * s.ctx.sampleRate), Math.ceil(l.length * 0.45));
    for (let i = 0; i < fade; i++) {
      const gain = 0.5 - 0.5 * Math.cos((Math.PI * i) / fade);
      l[i] *= gain;
      r[i] *= gain;
    }
  }
  const buf = s.ctx.createBuffer(2, l.length, s.ctx.sampleRate);
  buf.getChannelData(0).set(l);
  buf.getChannelData(1).set(r);
  s.peak = Math.max(s.peak, peak);
  const node = s.ctx.createBufferSource();
  node.buffer = buf;
  if (restart) {
    s.bus = s.ctx.createGain();
    s.bus.connect(s.gain);
  } else {
    s.bus.gain.cancelScheduledValues(s.fade);
  }
  node.connect(s.bus);
  node.onended = () => s.sources.delete(node);
  s.sources.add(node);
  node.start(s.next);
  s.next += buf.duration;
  // Cancel this safety fade on the next contiguous block, before the ramp starts.
  s.fade = s.next - Math.min(0.0015, buf.duration * 0.45);
  s.bus.gain.setValueAtTime(1, s.fade);
  s.bus.gain.linearRampToValueAtTime(0, s.next);
}
function mode(fast) {
  if (target === (fast ? 0.02 : 0.085)) return;
  target = fast ? 0.02 : 0.085;
  $("fast").setAttribute("aria-pressed", fast);
  $("safe").setAttribute("aria-pressed", !fast);
  if (connection) reset(connection);
}
$("fast").onclick = () => mode(true);
$("safe").onclick = () => mode(false);
$("volume").oninput = () => {
  $("value").textContent = $("volume").value + "%";
  if (connection)
    connection.gain.gain.setTargetAtTime(
      +$("volume").value / 100,
      connection.ctx.currentTime,
      0.01,
    );
};
function stop(s, text, error = false) {
  if (connection !== s) return;
  connection = null;
  clearTimeout(s.timer);
  clearInterval(s.meter);
  reset(s);
  if (s.ws) s.ws.close();
  setTimeout(() => s.ctx.close().catch(() => {}), 12);
  $("levels").hidden = true;
  $("pair").hidden = false;
  $("go").className = "";
  $("go").textContent = "Start listening";
  $("title").textContent = "Listen to desktop audio";
  draw();
  status(text, error);
}
function play(s, packet) {
  if (!s.rate || packet.byteLength <= 8 || packet.byteLength % 8 !== 0 || s.ctx.state !== "running")
    return;
  const clock = performance.now(),
    now = s.ctx.currentTime;
  const stamp = new DataView(packet).getUint32(0, true);
  // Compare relative arrival times. The two computers need no shared clock.
  const offset = clock - stamp;
  if (clock - s.epoch > 30000 || stamp < s.stamp) {
    s.offset = Infinity;
    s.epoch = clock;
  }
  s.stamp = stamp;
  s.offset = Math.min(s.offset, offset);
  if (offset - s.offset > target * 1000 + 12) {
    if (!s.late) s.late = clock;
    if (clock - s.late < 130) return;
    s.offset = offset;
  }
  s.late = 0;
  schedule(s, packet, now);
}
const errors = {
  wrong: "Wrong code. Check the digits on the sender.",
  busy: "Another listener is connected.",
  limit: "Too many attempts. Try again in 30 seconds.",
  device: "Check the output selected on the sender.",
  stop: "The sender stopped sharing.",
};
$("form").onsubmit = async (event) => {
  event.preventDefault();
  if (connection) return stop(connection, "Listening stopped.");
  const code = $("code").value.replace(/\s/g, "");
  if (!/^\d{8}$/.test(code)) return status("Enter all 8 digits from the sender.", true);
  const Audio = window.AudioContext || window.webkitAudioContext;
  if (!Audio) return status("This browser does not support Web Audio.", true);
  let ctx;
  try {
    ctx = new Audio({ latencyHint: "interactive" });
  } catch (e) {
    return status("The browser could not open an audio output.", true);
  }
  const s = (connection = {
    ctx,
    gain: ctx.createGain(),
    sources: new Set(),
    next: 0,
    peak: 0,
    offset: Infinity,
    epoch: performance.now(),
    stamp: 0,
  });
  s.gain.gain.value = +$("volume").value / 100;
  s.gain.connect(ctx.destination);
  $("pair").hidden = true;
  $("go").textContent = "Stop listening";
  $("go").className = "stop";
  status("Connecting…");
  s.timer = setTimeout(() => stop(s, "No response. Check that the sender is sharing.", true), 7500);
  try {
    await ctx.resume();
    if (connection !== s) return;
    const ws = (s.ws = new WebSocket("ws://" + location.host + "/stream"));
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      if (connection === s) ws.send(code);
    };
    ws.onmessage = (e) => {
      if (connection !== s) return;
      if (typeof e.data !== "string") {
        try {
          play(s, e.data);
        } catch (e) {
          stop(s, "Playback failed. Check your sound output.", true);
        }
        return;
      }
      if (!e.data.startsWith("f32 ")) return stop(s, errors[e.data] || "Session ended.", true);
      s.rate = Number(e.data.slice(4));
      s.converter = new Converter(s.rate, ctx.sampleRate);
      clearTimeout(s.timer);
      $("levels").hidden = false;
      $("title").textContent = "Listening now";
      const fmt = (rate) => (rate / 1000).toLocaleString("en");
      const rates = fmt(s.rate) + (s.rate === ctx.sampleRate ? "" : " → " + fmt(ctx.sampleRate));
      status("Stereo · Float32 · " + rates + " kHz");
      if (!still)
        s.meter = setInterval(() => {
          draw(s.peak);
          s.peak = 0;
        }, 100);
    };
    ws.onclose = () => stop(s, "Connection lost. Check the sender and try again.", true);
    ws.onerror = () => stop(s, "Could not reach the sender.", true);
  } catch (e) {
    stop(s, "Could not start playback.", true);
  }
};
window.addEventListener("pagehide", () => {
  if (connection) stop(connection, "Listening stopped.");
});
