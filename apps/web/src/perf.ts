// 60fps を数字で確かめるための記録係。フレームの間隔をそのまま貯める。

let frames: number[] = [];
let last = 0;
let raf = 0;
let running = false;

function loop(t: number) {
  if (!running) return;
  if (last) frames.push(t - last);
  last = t;
  raf = requestAnimationFrame(loop);
}

export const perf = {
  start() {
    frames = [];
    last = 0;
    running = true;
    raf = requestAnimationFrame(loop);
  },
  stop() {
    running = false;
    cancelAnimationFrame(raf);
    const sorted = [...frames].sort((a, b) => a - b);
    const at = (q: number) =>
      sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * q))] ?? 0;
    const mean = frames.reduce((a, b) => a + b, 0) / (frames.length || 1);
    return {
      frames: frames.length,
      fps: 1000 / mean,
      meanMs: mean,
      p95Ms: at(0.95),
      p99Ms: at(0.99),
      maxMs: sorted.at(-1) ?? 0,
      // 60Hz の 1 コマは 16.7ms。25ms を超えたら 1 コマ落としたとみなす
      dropped: frames.filter((f) => f > 25).length,
    };
  },
};
