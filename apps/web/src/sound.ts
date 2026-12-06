// 木の部品の音。素材は未決（AGENTS.md 第 8 節）なので、試作では Web Audio で合成する。

export type Knock = "snap" | "nest" | "reject" | "place";

let ctx: AudioContext | null = null;
let noise: AudioBuffer | null = null;
let muted = false;

export function setMuted(m: boolean) {
  muted = m;
}

/** ブラウザは操作の前に音を出せないので、最初の操作で呼ぶ。 */
export function unlockAudio() {
  if (!ctx) {
    ctx = new AudioContext({ latencyHint: "interactive" });
    noise = ctx.createBuffer(1, Math.floor(ctx.sampleRate * 0.03), ctx.sampleRate);
    const d = noise.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
  }
  if (ctx.state === "suspended") void ctx.resume();
}

function hit(at: number, f0: number, level: number, length: number, bright: number) {
  if (!ctx || !noise) return;
  const out = ctx.createGain();
  out.gain.value = level;
  out.connect(ctx.destination);

  // 胴の鳴り：音程がすっと下がる短い音
  const body = ctx.createOscillator();
  body.type = "triangle";
  body.frequency.setValueAtTime(f0, at);
  body.frequency.exponentialRampToValueAtTime(f0 * 0.62, at + length * 0.5);
  const bodyGain = ctx.createGain();
  bodyGain.gain.setValueAtTime(0.0001, at);
  bodyGain.gain.exponentialRampToValueAtTime(1, at + 0.001);
  bodyGain.gain.exponentialRampToValueAtTime(0.0001, at + length);
  body.connect(bodyGain).connect(out);
  body.start(at);
  body.stop(at + length + 0.02);

  // 木らしさ：整数倍でない上の音を、もっと短く
  const over = ctx.createOscillator();
  over.type = "sine";
  over.frequency.setValueAtTime(f0 * 2.76, at);
  const overGain = ctx.createGain();
  overGain.gain.setValueAtTime(0.0001, at);
  overGain.gain.exponentialRampToValueAtTime(0.35 * bright, at + 0.001);
  overGain.gain.exponentialRampToValueAtTime(0.0001, at + length * 0.45);
  over.connect(overGain).connect(out);
  over.start(at);
  over.stop(at + length);

  // 当たった瞬間の「カ」
  const click = ctx.createBufferSource();
  click.buffer = noise;
  const band = ctx.createBiquadFilter();
  band.type = "bandpass";
  band.frequency.value = f0 * 2.4;
  band.Q.value = 0.9;
  const clickGain = ctx.createGain();
  clickGain.gain.setValueAtTime(0.5 * bright, at);
  clickGain.gain.exponentialRampToValueAtTime(0.0001, at + 0.012);
  click.connect(band).connect(clickGain).connect(out);
  click.start(at);
  click.stop(at + 0.03);
}

export function knock(kind: Knock) {
  if (muted || !ctx) return;
  const t = ctx.currentTime;
  if (kind === "snap") hit(t, 1040, 0.5, 0.07, 1);
  else if (kind === "nest") hit(t, 560, 0.4, 0.09, 0.6);
  else if (kind === "place") hit(t, 760, 0.16, 0.05, 0.4);
  else {
    // 弾かれた音：低く鈍い二つ打ち
    hit(t, 210, 0.34, 0.08, 0.15);
    hit(t + 0.085, 170, 0.24, 0.09, 0.1);
  }
}
