// Run on an idle receiver page in the browser console. Offline rendering only.
(async () => {
  const report = [];
  for (const [rate, hz] of [
    [48000, 997],
    [44100, 997],
    [96000, 997],
    [96000, 30000],
    [48000, 0],
  ]) {
    const ctx = new OfflineAudioContext(2, 48000, 48000);
    const s = {
      ctx,
      rate,
      gain: ctx.createGain(),
      sources: new Set(),
      peak: 0,
      next: 0,
      converter: new Converter(rate, 48000),
    };
    s.gain.connect(ctx.destination);
    const frame = rate / 100;
    for (let i = 0; i < 90; i++) {
      if (hz === 0 && i === 42) continue;
      const packet = new ArrayBuffer(8 * (frame + 1));
      new DataView(packet).setUint32(4, i * frame, true);
      const data = new Float32Array(packet, 8);
      for (let j = 0; j < frame; j++) {
        data[j * 2] =
          hz === 0
            ? i < 42
              ? 0.6
              : -0.6
            : 0.7 * Math.sin((2 * Math.PI * hz * (i * frame + j)) / rate);
      }
      schedule(s, packet, i / 100);
    }
    const out = await ctx.startRendering(),
      audio = out.getChannelData(0);
    let error = 0,
      power = 0,
      maxStep = 0;
    const initial = Math.round(target * 48000);
    for (let j = initial + 480; j < initial + 480 * 87; j++) {
      const x = audio[j],
        expected = 0.7 * Math.sin((2 * Math.PI * hz * (j - initial)) / 48000);
      error += (hz > 24000 ? x : x - expected) ** 2;
      power += expected ** 2;
      maxStep = Math.max(maxStep, Math.abs(x - audio[j - 1]));
    }
    const relativeDB = hz ? 10 * Math.log10(error / power) : null;
    report.push({ rate, hz, relativeDB, maxStep });
    if (hz ? relativeDB > -90 : maxStep > 0.02) throw Error(JSON.stringify(report));
  }
  console.table(report);
  return report;
})();
