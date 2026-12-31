// 動作の確認と、ドラッグ中の fps の計測。先に `pnpm build` しておくこと。
// 使い方: node scripts/measure.mjs [--shot 保存先のフォルダ] [--ci] [--cloud-only]
// --cloud-only：AI レビュー（Hozo Cloud は偽物）の確認だけを流す
// --tidy-only：図を整える・右クリックのメニュー・パネルを隠す確認だけを流す
// --pen-only：ペン（なぞってつなぐ・囲んで箱にする・書きこむ）の確認だけを流す
// --search-only：部品の検索の確認だけを流す
// --files-only：図のファイルと、新しい図の窓（見本）の確認だけを流す
// --ci：CI の共有の機械では速さが安定しないので、fps は測らず、反映の速さは表示だけにする（失敗に数えない）
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "@playwright/test";

const shotDir = process.argv.includes("--shot")
  ? process.argv[process.argv.indexOf("--shot") + 1]
  : null;
const ci = process.argv.includes("--ci");
const URL = "http://localhost:4173/";
const server = spawn("pnpm", ["exec", "vite", "preview", "--port", "4173", "--strictPort"], {
  stdio: "ignore",
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
const check = (label, ok, detail = "") => {
  if (!ok) failed++;
  console.log(`${ok ? "OK  " : "NG  "} ${label}${detail ? `  (${detail})` : ""}`);
};

async function open(browser, query = "", lang = "ja", base = URL, prepare) {
  // 言葉はブラウザの言語に合わせて決まるので、日本語に固定する（英語は lang で指定したときだけ）
  const page = await browser.newPage({
    viewport: { width: 1680, height: 1000 },
    locale: lang === "en" ? "en-US" : "ja-JP",
  });
  // 開けなかったときに原因が見えるよう、画面のエラーと失敗したリクエストを控えておく
  const trouble = [];
  page.on("console", (m) => {
    if (m.type() === "error") trouble.push(`console: ${m.text()}`);
  });
  page.on("pageerror", (e) => trouble.push(`pageerror: ${e.message}`));
  page.on("requestfailed", (r) =>
    trouble.push(`requestfailed: ${r.url()} ${r.failure()?.errorText}`),
  );
  page.on("response", (r) => {
    if (r.status() >= 400) trouble.push(`${r.status()}: ${r.url()}`);
  });
  if (prepare) await prepare(page);
  for (let i = 0; i < 40; i++) {
    try {
      await page.goto(base + query);
      break;
    } catch (e) {
      if (i === 39) trouble.push(`goto: ${e.message}`);
      await sleep(250);
    }
  }
  try {
    await page.waitForSelector(".react-flow__node");
  } catch (e) {
    console.log(`開けませんでした：${base}${query}`);
    for (const line of trouble) console.log(`  ${line}`);
    throw e;
  }
  await sleep(300);
  return page;
}
const state = (page) =>
  page.evaluate(() => {
    const s = window.__hozo.store.getState();
    return {
      edges: s.edges.map((e) => e.id),
      past: s.past.length,
      nodes: Object.fromEntries(
        s.nodes.map((n) => [
          n.id,
          { ...n.position, w: n.width, h: n.height, parent: n.parentId ?? null },
        ]),
      ),
    };
  });
const rect = (page, id) => page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();

/** 部品の中心をつかみ、(dx, dy) だけ動かす。hold があれば、離す前にその関数を呼ぶ。 */
async function dragBy(page, id, dx, dy, hold) {
  const r = await rect(page, id);
  const x = r.x + 100;
  const y = r.y + 14;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 24 });
  await sleep(350);
  const held = hold ? await hold() : undefined;
  await page.mouse.up();
  await sleep(700);
  return held;
}

const centre = async (page, selector) => {
  const r = await page.locator(selector).first().boundingBox();
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
};
const peg = (page, id) => centre(page, `.react-flow__node[data-id="${id}"] .peg`);
const hole = (page, id) => centre(page, `.react-flow__node[data-id="${id}"] .hole`);

/** 栓から線を引き、(x, y) まで運ぶ。hold があれば、離す前にその関数を呼ぶ。 */
async function pull(page, fromId, x, y, hold) {
  const p = await peg(page, fromId);
  await page.mouse.move(p.x, p.y);
  await page.mouse.down();
  await page.mouse.move(x, y, { steps: 24 });
  const held = hold ? await hold() : undefined;
  await page.mouse.up();
  await sleep(700);
  return held;
}

async function behaviour(browser) {
  const page = await open(browser);
  const s0 = await state(page);

  // 1. 吸着：Lambda の栓から線を引き、DynamoDB の穴の 30px 手前で止める
  const h = await hole(page, "dynamodb-1");
  const tipGap = async () => {
    const t = await centre(page, ".react-flow__connectionline .cord-tip");
    return Math.hypot(t.x - h.x, t.y - h.y);
  };
  const pulled = await pull(page, "lambda-1", h.x - 26, h.y + 15, async () => {
    const soon = await tipGap(); // 止めた直後：まだ吸われている途中のはず
    await sleep(450);
    return { soon, settled: await tipGap() };
  });
  check(
    "吸着：線の先を穴の 30px 手前で止めると、穴まで吸い寄せられる",
    pulled.settled < 1.5,
    `止めた直後は残り ${pulled.soon.toFixed(1)}px → 落ち着いたあと ${pulled.settled.toFixed(1)}px`,
  );
  let s = await state(page);
  check("はまる：離すと確定して、線でつながる", s.edges.includes("lambda-1>dynamodb-1"));
  if (shotDir) await page.screenshot({ path: `${shotDir}/1-snapped.png` });

  // 2. 弾かれる：S3 の線を DynamoDB の穴へ（S3 → DynamoDB はつながらない）
  await pull(page, "s3-1", h.x - 10, h.y + 6);
  s = await state(page);
  const said = await page.evaluate(() => window.__hozo.store.getState().toast?.text ?? "");
  check(
    "弾かれる：つながらない相手には線がつかず、理由と直し方が出る",
    s.edges.length === 1 && said.includes("つながりません") && said.includes("挟む"),
    said,
  );

  // 2b. 何もないところで離すと、線は残らない
  await pull(page, "s3-1", h.x + 300, h.y + 300);
  s = await state(page);
  check("何もないところで離しても、線は残らない", s.edges.length === 1 && s.past === 1);

  // 3. 入れ子：Lambda をサブネットの箱に落とす
  const sub = await rect(page, "subnet-1");
  const l2 = await rect(page, "lambda-2");
  await dragBy(page, "lambda-2", sub.x + 40 - l2.x, sub.y + 90 - l2.y);
  s = await state(page);
  check(
    "入れ子：箱の上で離すだけで中に入る",
    s.nodes["lambda-2"].parent === "subnet-1",
    `箱の中の位置 ${s.nodes["lambda-2"].x},${s.nodes["lambda-2"].y}`,
  );

  // 4. 入れ子の弾かれ：S3 は箱に入らない
  const c2 = await rect(page, "s3-1");
  await dragBy(page, "s3-1", sub.x + 60 - c2.x, sub.y + 150 - c2.y);
  s = await state(page);
  check(
    "入れ子：入らない部品は元の位置に戻る",
    s.nodes["s3-1"].parent === null && s.nodes["s3-1"].x === s0.nodes["s3-1"].x,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/2-nested.png` });

  // 5. 箱ごと動かすと中身もついてくる
  const before = await rect(page, "lambda-2");
  const vpc = await rect(page, "vpc-1");
  await page.mouse.move(vpc.x + 400, vpc.y + 20);
  await page.mouse.down();
  await page.mouse.move(vpc.x + 430, vpc.y + 60, { steps: 10 });
  await page.mouse.up();
  await sleep(500);
  const after = await rect(page, "lambda-2");
  const vpcAfter = await rect(page, "vpc-1");
  const boxMove = { x: vpcAfter.x - vpc.x, y: vpcAfter.y - vpc.y };
  const childMove = { x: after.x - before.x, y: after.y - before.y };
  check(
    "入れ子：箱を動かすと中の部品もついてくる",
    boxMove.x > 20 &&
      Math.abs(childMove.x - boxMove.x) < 0.5 &&
      Math.abs(childMove.y - boxMove.y) < 0.5,
    `箱 ${boxMove.x.toFixed(1)},${boxMove.y.toFixed(1)} / 部品 ${childMove.x.toFixed(1)},${childMove.y.toFixed(1)}`,
  );

  // 6. undo / redo
  s = await state(page);
  check(
    "undo：成立した操作の数だけ履歴が積まれている（弾かれた操作は数えない）",
    s.past === 3,
    `${s.past} 手`,
  );
  for (let i = 0; i < 3; i++) await page.keyboard.press("Meta+z");
  await sleep(200);
  s = await state(page);
  check(
    "undo：全部戻すと最初の状態になる",
    JSON.stringify(s.nodes) === JSON.stringify(s0.nodes) && s.edges.length === 0,
  );
  for (let i = 0; i < 3; i++) await page.keyboard.press("Meta+Shift+z");
  await sleep(200);
  s = await state(page);
  check(
    "redo：やり直すと元どおりになる",
    s.edges.length === 1 && s.nodes["lambda-2"].parent === "subnet-1",
  );

  // 7. 箱の大きさを変える
  const grip = (id, corner) =>
    centre(page, `.react-flow__node[data-id="${id}"] .react-flow__resize-control.handle.${corner}`);
  const resize = async (id, corner, dx, dy) => {
    // 部品のつまみは、触れたときに出る
    await page.locator(`.react-flow__node[data-id="${id}"]`).hover({ position: { x: 8, y: 8 } });
    const g = await grip(id, corner);
    await page.mouse.move(g.x, g.y);
    await page.mouse.down();
    await page.mouse.move(g.x + dx, g.y + dy, { steps: 20 });
    await page.mouse.up();
    await sleep(200);
  };
  const s1 = await state(page);
  await resize("vpc-1", "bottom.right", 90, 60);
  s = await state(page);
  check(
    "大きさ：VPC の右下の角を引くと、引いた分だけ広がる",
    s.nodes["vpc-1"].w === s1.nodes["vpc-1"].w + 90 &&
      s.nodes["vpc-1"].h === s1.nodes["vpc-1"].h + 60 &&
      s.past === 4,
    `${s1.nodes["vpc-1"].w}x${s1.nodes["vpc-1"].h} → ${s.nodes["vpc-1"].w}x${s.nodes["vpc-1"].h}`,
  );
  // 左上の角を引いても、中の部品は画面上で動かない
  const childBefore = await rect(page, "lambda-2");
  await resize("subnet-1", "top.left", -12, -8);
  const childAfter = await rect(page, "lambda-2");
  const s2 = await state(page);
  check(
    "大きさ：サブネットの左上の角を引いても、中の部品は動かない",
    s2.nodes["subnet-1"].w > s.nodes["subnet-1"].w &&
      Math.abs(childAfter.x - childBefore.x) < 0.5 &&
      Math.abs(childAfter.y - childBefore.y) < 0.5,
    `${s.nodes["subnet-1"].w}x${s.nodes["subnet-1"].h} → ${s2.nodes["subnet-1"].w}x${s2.nodes["subnet-1"].h}`,
  );
  // 中の部品がはみ出すほどには縮まない
  await resize("subnet-1", "bottom.right", -400, -400);
  const s3 = await state(page);
  const sn = s3.nodes["subnet-1"];
  const ch = s3.nodes["lambda-2"];
  check(
    "大きさ：中の部品がはみ出すところで止まる",
    sn.w === ch.x + 180 + 12 && sn.h === ch.y + 72 + 12,
    `${sn.w}x${sn.h}（中の Lambda は ${ch.x},${ch.y}）`,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/3-resized.png` });
  const steps = s3.past - 3;
  for (let i = 0; i < steps; i++) await page.keyboard.press("Meta+z");
  await sleep(200);
  s = await state(page);
  check(
    "大きさ：undo で元の大きさに戻る",
    JSON.stringify(s.nodes) === JSON.stringify(s1.nodes),
    `${steps} 手`,
  );

  // 7a. 部品の大きさも変えられる。穴と栓は辺の真ん中についてくる。undo で戻る
  {
    const b = await state(page);
    await resize("dynamodb-1", "bottom.right", 60, 40);
    const a = await state(page);
    const box = await page.locator('.react-flow__node[data-id="dynamodb-1"]').boundingBox();
    const port = await page
      .locator('.react-flow__node[data-id="dynamodb-1"] .port')
      .first()
      .boundingBox();
    const mid = Math.abs(port.y + port.height / 2 - (box.y + box.height / 2));
    await page.keyboard.press("Meta+z");
    await sleep(200);
    const back = await state(page);
    check(
      "大きさ：部品の角を引くと広がり、穴は辺の真ん中のまま。undo で戻る",
      a.nodes["dynamodb-1"].w === b.nodes["dynamodb-1"].w + 60 &&
        a.nodes["dynamodb-1"].h === b.nodes["dynamodb-1"].h + 40 &&
        mid < 1 &&
        JSON.stringify(back.nodes) === JSON.stringify(b.nodes),
      `${b.nodes["dynamodb-1"].w}x${b.nodes["dynamodb-1"].h} → ${a.nodes["dynamodb-1"].w}x${a.nodes["dynamodb-1"].h}`,
    );
  }

  // 部品の一覧：分類を畳める。読みこみなおしても畳んだまま
  {
    const count = () => page.locator(".tray-item").count();
    const all = await count();
    await page.getByRole("button", { name: /^連携/ }).click();
    const fewer = await count();
    // 畳んだ分類はブラウザに保存される（次に開いたとき、ここから読む）
    const saved = await page.evaluate(() => localStorage.getItem("tray-shut"));
    await page.getByRole("button", { name: /^連携/ }).click();
    check(
      "部品の一覧：分類を畳めて、畳んだ分類は保存される。開けば戻る",
      fewer === all - 6 && saved === '["連携"]' && (await count()) === all,
      `${all} 個 → ${fewer} 個`,
    );
  }

  // 7b. 部品の一覧から足した部品も、決まりどおりにつながる・弾かれる
  const ids = () => page.evaluate(() => window.__hozo.store.getState().nodes.map((n) => n.id));
  const added = async (label) => {
    const had = await ids();
    await page.getByRole("button", { name: label }).click();
    await sleep(250);
    return (await ids()).find((id) => !had.includes(id));
  };
  const api = await added("API Gateway");
  const rds = await added("RDS");
  const overlap = await page.evaluate(() => {
    const rs = [...document.querySelectorAll(".react-flow__node")].map((e) => ({
      id: e.dataset.id,
      r: e.getBoundingClientRect(),
    }));
    const hit = (a, b) =>
      a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    return rs
      .filter((a) => /^(apigw|rds)-/.test(a.id))
      .flatMap((a) =>
        rs.filter((b) => b.id !== a.id && hit(a.r, b.r)).map((b) => `${a.id}×${b.id}`),
      );
  });
  check(
    "部品：足した部品は、ほかの部品に重ならない場所に置かれる",
    overlap.length === 0,
    overlap.join(" "),
  );
  const before7 = (await state(page)).edges.length;
  const lh = await hole(page, "lambda-1");
  await pull(page, api, lh.x, lh.y);
  const ah = await hole(page, api).catch(() => null);
  s = await state(page);
  const joined = s.edges.includes(`${api}>lambda-1`);
  const rh = await hole(page, rds);
  await pull(page, api, rh.x - 6, rh.y + 4);
  const why = await page.evaluate(() => window.__hozo.store.getState().toast?.text ?? "");
  const rdsPegs = await page.locator(`.react-flow__node[data-id="${rds}"] .peg`).count();
  s = await state(page);
  check(
    "部品：足した API Gateway は Lambda につながり、RDS には理由つきで弾かれる",
    joined &&
      s.edges.length === before7 + 1 &&
      why.includes("Lambda を挟む") &&
      rdsPegs === 0 &&
      ah,
    why,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/3a-parts.png` });

  // AWS の制約でコードにできない線（WAF → API Gateway）は、具体的な理由と直し方つきで弾かれる
  {
    const waf = await added("WAF");
    const before = (await state(page)).edges.length;
    const target = await hole(page, api);
    await pull(page, waf, target.x - 6, target.y + 4);
    const said = await page.evaluate(() => window.__hozo.store.getState().toast?.text ?? "");
    check(
      "部品：コードにできない線（WAF → API Gateway）は、理由と直し方つきで弾かれる",
      (await state(page)).edges.length === before &&
        said.includes("HTTP API") &&
        said.includes("CloudFront"),
      said,
    );
    // 足した WAF を戻して、このあとの手数の確認に影響させない
    await page.keyboard.press("Meta+z");
    await sleep(200);
  }
  for (let i = 0; i < 3; i++) await page.keyboard.press("Meta+z");
  await sleep(200);

  // 7c. AWS の外にいるものと、メモ
  const user = await added("ユーザー");
  const memo = await added("メモ");
  await page.locator(`.react-flow__node[data-id="${memo}"] textarea`).fill("注文は 1 日 1 万件");
  await page.locator(`.react-flow__node[data-id="${memo}"] textarea`).blur();
  const s3h = await hole(page, "s3-1");
  await pull(page, user, s3h.x - 6, s3h.y + 4);
  const told = await page.evaluate(() => window.__hozo.store.getState().toast?.text ?? "");
  const memoText = await page.evaluate(
    (id) => window.__hozo.store.getState().nodes.find((n) => n.id === id)?.data.props.text,
    memo,
  );
  s = await state(page);
  check(
    "外側とメモ：ユーザーは S3 にじかにはつながらず、メモには文字を書ける",
    told.includes("CloudFront を挟む") && memoText === "注文は 1 日 1 万件" && s.past === 6,
    `${told} / メモ「${memoText}」 / ${s.past} 手`,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/3c-outside.png` });
  for (let i = 0; i < 3; i++) await page.keyboard.press("Meta+z");
  await sleep(200);

  // 8. 部品を選んで詳細を編集する。チェックを入れた項目は部品に表示される
  const l1 = await rect(page, "lambda-1");
  await page.mouse.click(l1.x + 100, l1.y + 14);
  await page.getByLabel("メモリ", { exact: true }).fill("512");
  await page.getByLabel("名前").fill("注文を受ける");
  await page.getByLabel("名前").press("Enter");
  await page.getByRole("checkbox", { name: "メモリを部品に表示" }).check();
  await sleep(200);
  const detail = () =>
    page.evaluate(() => {
      const n = window.__hozo.store.getState().nodes.find((m) => m.id === "lambda-1");
      const el = document.querySelector('.react-flow__node[data-id="lambda-1"]');
      return {
        memory: n.data.props.memory,
        h: n.height,
        text: el.textContent,
        past: window.__hozo.store.getState().past.length,
      };
    });
  let d = await detail();
  check(
    "詳細：選んだ部品の値を編集でき、チェックした項目が部品に表示される",
    d.memory === "512" && d.h > 72 && d.text.includes("512 MB") && d.text.includes("注文を受ける"),
    `高さ ${d.h}px、部品の文字「${d.text}」`,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/3b-detail.png` });
  const edits = d.past - 3;
  for (let i = 0; i < edits; i++) await page.keyboard.press("Meta+z");
  await sleep(200);
  d = await detail();
  check(
    "詳細：undo で元の値と表示に戻る",
    d.memory === "128" && d.h === 72 && !d.text.includes("注文"),
    `${edits} 手`,
  );

  // 9. 配色はシステムの設定に合わせる
  const themeNow = () => page.evaluate(() => document.documentElement.dataset.theme);
  await page.emulateMedia({ colorScheme: "dark" });
  await sleep(200);
  const dark = await themeNow();
  if (shotDir) await page.screenshot({ path: `${shotDir}/4-dark.png` });
  await page.emulateMedia({ colorScheme: "light" });
  await sleep(200);
  const light = await themeNow();
  if (shotDir) await page.screenshot({ path: `${shotDir}/5-light.png` });
  await page.getByRole("button", { name: "ダークモードにする" }).click();
  await sleep(200);
  const forced = await themeNow();
  check(
    "配色：システムの設定に合わせて切り替わり、ボタンで上書きできる",
    dark === "dark" && light === "light" && forced === "dark",
    `システムがダーク → ${dark} / ライト → ${light} / ボタン → ${forced}`,
  );
  await page.close();
}

// 図からコードへ：下のドックに、種類ごとに分かれて出る
/** ペンで点を順になぞる（画面上の座標）。 */
async function draw(page, pts) {
  await page.mouse.move(pts[0].x, pts[0].y);
  await page.mouse.down();
  for (const p of pts.slice(1)) await page.mouse.move(p.x, p.y, { steps: 2 });
  await page.mouse.up();
  await sleep(450);
}
const middle = async (page, id) => {
  const r = await rect(page, id);
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
};
/** (x, y) を中心に、半径 r の円を描く点。 */
const ring = (c, r, n = 36) =>
  Array.from({ length: n + 1 }, (_, i) => ({
    x: c.x + Math.cos((i / n) * Math.PI * 2) * r,
    y: c.y + Math.sin((i / n) * Math.PI * 2) * r,
  }));

async function pen(browser) {
  const page = await open(browser);
  const ink = () => page.evaluate(() => window.__hozo.store.getState().ink.length);
  await page.getByRole("button", { name: "ペン", exact: true }).click();
  check("ペン：押すと、描く面がかぶさる", (await page.locator(".pen-pad").count()) === 1);

  // 1. 部品から部品へなぞる → 線でつながる
  const a = await middle(page, "lambda-1");
  const b = await middle(page, "dynamodb-1");
  await draw(page, [a, { x: (a.x + b.x) / 2, y: a.y + 30 }, b]);
  let s = await state(page);
  check(
    "ペン：Lambda から DynamoDB へなぞると、線でつながる",
    s.edges.includes("lambda-1>dynamodb-1") && (await ink()) === 0,
    `線 ${s.edges.join(", ")}、書きこみ ${await ink()}`,
  );

  // 2. つながらない組み合わせ → つながらず、理由が出る。書きこみにもならない
  await draw(page, [await middle(page, "s3-1"), await middle(page, "dynamodb-1")]);
  s = await state(page);
  check(
    "ペン：S3 から DynamoDB へなぞっても、つながらず理由が出る",
    s.edges.length === 1 && (await ink()) === 0 && (await page.locator(".toast").count()) === 1,
  );

  // 3. 何もないところに描く → 書きこみが残る。軽く押すと消え、元に戻すで戻る
  const free = { x: 1300, y: 630 };
  await draw(page, [free, { x: free.x + 60, y: free.y + 20 }, { x: free.x + 120, y: free.y - 10 }]);
  const drawn = await ink();
  await page.mouse.click(free.x + 60, free.y + 20);
  await sleep(300);
  const erased = await ink();
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(300);
  check(
    "ペン：何もないところに描くと残り、押すと消え、元に戻すで戻る",
    drawn === 1 && erased === 0 && (await ink()) === 1,
    `描いた ${drawn} → 押した ${erased} → 戻した ${await ink()}`,
  );

  // 4. 箱の外の Lambda を囲む → VPC とサブネットができ、その中に入る
  await draw(page, ring(await middle(page, "lambda-2"), 115));
  s = await state(page);
  const sub = s.nodes["lambda-2"].parent;
  const vpc = sub ? s.nodes[sub]?.parent : null;
  check(
    "ペン：箱の外の Lambda を囲むと、VPC とサブネットの中に入る",
    !!sub && sub.startsWith("subnet") && !!vpc && vpc.startsWith("vpc") && (await ink()) === 1,
    `Lambda の箱 ${sub}、その外 ${vpc}`,
  );
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(300);
  s = await state(page);
  check(
    "ペン：元に戻すと、囲む前に戻る",
    s.nodes["lambda-2"].parent === null && Object.keys(s.nodes).length === 6,
  );

  // 5. 箱に入らない部品（S3）を囲む → 書きこみとして残り、理由が出る
  await draw(page, ring(await middle(page, "s3-1"), 110));
  s = await state(page);
  check(
    "ペン：S3 を囲むと、箱にはならず書きこみとして残る",
    s.nodes["s3-1"].parent === null && (await ink()) === 2,
  );

  // 6. 書きこみは図と一緒に覚え、Esc でペンを置く
  await sleep(600);
  const saved = await page.evaluate(() => JSON.parse(localStorage.getItem("diagram") ?? "{}"));
  await page.keyboard.press("Escape");
  await sleep(100);
  check(
    "ペン：書きこみは図と一緒に覚え、Esc でペンを置ける",
    saved.ink?.length === 2 && (await page.locator(".pen-pad").count()) === 0,
  );

  // 7. 消しゴム：なぞったところに触れた書きこみだけが消え、元に戻すで戻る
  const eraser = page.getByRole("button", { name: "消しゴム", exact: true });
  await eraser.click();
  const pressed = await eraser.getAttribute("aria-pressed");
  await draw(page, [
    { x: free.x + 60, y: free.y - 50 },
    { x: free.x + 60, y: free.y + 70 },
  ]);
  const rubbed = await ink();
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(300);
  check(
    "ペン：消しゴムでなぞると、触れた書きこみだけが消え、元に戻すで戻る",
    pressed === "true" &&
      (await page.locator(".pen-pad.erase").count()) === 1 &&
      rubbed === 1 &&
      (await ink()) === 2,
    `押した ${pressed} → なぞった ${rubbed} → 戻した ${await ink()}`,
  );

  // 8. 描く面の上の右クリックで、書きこみをすべて消せる。消すものがなければ消しゴムは押せない
  await menuPick(page, ".pen-pad", "書きこみをすべて消す");
  await sleep(200);
  const cleared = await ink();
  await page.keyboard.press("Escape");
  await sleep(100);
  const off = await eraser.isDisabled();
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(300);
  check(
    "ペン：右クリックで書きこみをすべて消せ、消すものがなければ消しゴムは押せない",
    cleared === 0 && off && (await ink()) === 2 && !(await eraser.isDisabled()),
    `消した ${cleared}、押せない ${off}、戻した ${await ink()}`,
  );
  await page.close();
}

async function codegen(browser) {
  const page = await open(browser);
  const code = () => page.locator(".code-scroll").textContent();
  await page.waitForSelector(".code-scroll .block");
  const sections = await page.locator(".code-section").allInnerTexts();
  check(
    "コード：部品を置いただけで出て、種類（部品・権限）ごとに区切られる",
    (await code()).includes("Function1:") && sections.length === 2,
    sections.map((s) => s.replace(/\s+/g, " ")).join(" / "),
  );

  const h = await hole(page, "dynamodb-1");
  await pull(page, "lambda-1", h.x - 10, h.y + 6);
  await sleep(300);
  const text = await code();
  check(
    "即時反映：線をつなぐと、権限と環境変数がコードに出る",
    text.includes("Function1ToTable1Policy:") && text.includes("TABLE_NAME: !Ref Table1"),
  );

  // 線を選ぶと、その線から来た行が光る（ポリシーのかたまりと、関数の中の環境変数）
  await page.evaluate(() => {
    const s = window.__hozo.store;
    s.getState().setEdges((es) => es.map((e) => ({ ...e, selected: true })));
  });
  await sleep(500);
  const lit = await page.locator(".ln.lit").allInnerTexts();
  check(
    "対応づけ：線を選ぶと、その線から来た行だけが光る",
    lit.some((l) => l.includes("TABLE_NAME")) &&
      lit.some((l) => l.includes("dynamodb:PutItem")) &&
      !lit.some((l) => l.includes("Runtime")),
    `${lit.length} 行`,
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/6-code.png` });

  // 線の「できること」を読むだけにすると、書く権限が消える。undo で戻る
  await page.getByLabel("できること").selectOption("read");
  await sleep(200);
  const readOnly = !(await code()).includes("dynamodb:PutItem");
  await page.getByRole("button", { name: "元に戻す" }).click();
  await sleep(200);
  check(
    "線の詳細：読むだけにすると書く権限が消え、undo で戻る",
    readOnly && (await code()).includes("dynamodb:PutItem"),
  );

  // 権限：言葉で読める
  await page.getByRole("tab", { name: /権限/ }).click();
  const perm = (await page.locator(".perms li").allInnerTexts()).map((p) => p.replace(/\s+/g, " "));
  check(
    "権限：誰が・何に・何をできるかが、言葉で並ぶ",
    perm.length === 1 && perm[0].includes("読む"),
    perm[0],
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/7-permissions.png` });

  // お知らせ：図に描かれていないのに補ったこと（サブネットのゾーンの振り分け）
  await page.locator(".notice-chip").click();
  const notice = await page.locator(".notices").textContent();
  check(
    "お知らせ：自動で補ったことが分かる",
    notice.includes("補ったこと") && notice.includes("アベイラビリティゾーン"),
  );
  if (shotDir) await page.screenshot({ path: `${shotDir}/8-notices.png` });

  // 危険箇所：バケットの公開ブロックを切ると、その場で赤くなり、なぜ・どう直すかが出る。戻せば消える
  {
    await page.locator('.react-flow__node[data-id="s3-1"]').click();
    await page.getByLabel("公開ブロック", { exact: true }).click();
    await sleep(200);
    const red = await page.locator('.react-flow__node[data-id="s3-1"] .piece.danger').count();
    const card = await page.locator(".pane .risks").textContent();
    await page.getByRole("tab", { name: /チェック/ }).click();
    const listed = await page.locator(".risk-list").textContent();
    const guide = await page.locator(".checkov").textContent();
    if (shotDir) await page.screenshot({ path: `${shotDir}/9-risk.png` });
    await page.getByLabel("公開ブロック", { exact: true }).click();
    await sleep(200);
    const cleared = await page.locator('.react-flow__node[data-id="s3-1"] .piece.danger').count();
    check(
      "危険箇所：公開ブロックを切ると赤くなり、理由と直し方が出る。戻すと消える。Checkov の使い方も出る",
      red === 1 &&
        card.includes("公開ブロックがオフ") &&
        card.includes("オンにしてください") &&
        listed.includes("危険") &&
        guide.includes("checkov -f template.yaml") &&
        cleared === 0,
    );
  }

  // 詳細設計：スキーマから作った「すべての項目」で、CloudFormation のプロパティを直接書ける。undo で戻る
  {
    await page.getByRole("tab", { name: "コード" }).click();
    await page.locator('.react-flow__node[data-id="lambda-1"]').click();
    await page.getByRole("button", { name: /すべての項目/ }).click();
    const rows = await page.locator(".cfn-row").count();
    await page.getByLabel("プロパティを探す").fill("Description");
    const desc = page.locator('.cfn-row input[id$="-Description"]');
    await desc.fill("注文を受ける");
    await desc.press("Enter");
    await sleep(200);
    const written = (await code()).includes("注文を受ける");
    if (shotDir) await page.screenshot({ path: `${shotDir}/10-cfn.png` });
    await page.getByRole("button", { name: "元に戻す" }).click();
    await sleep(200);
    check(
      "詳細設計：すべての項目（スキーマから）で値を書くとコードに出て、undo で消える",
      rows > 20 && written && !(await code()).includes("注文を受ける"),
      `項目 ${rows} 個`,
    );
  }

  // 付随するリソース（関数のロール）も、選んで書ける。undo で戻る
  {
    await page
      .getByLabel("書きかえるリソース")
      .selectOption({ label: "Function1Role（AWS::IAM::Role）" });
    await page.getByLabel("プロパティを探す").fill("MaxSessionDuration");
    const field = page.locator('.cfn-row input[id$="-Role-MaxSessionDuration"]');
    await field.fill("7200");
    await field.press("Enter");
    await sleep(200);
    const written = (await code()).includes("MaxSessionDuration: 7200");
    await page.getByRole("button", { name: "元に戻す" }).click();
    await sleep(200);
    check(
      "詳細設計：付随するリソース（関数のロール）を選んで書け、undo で消える",
      written && !(await code()).includes("MaxSessionDuration"),
    );
  }

  // 料金：部品ごとの月額の目安が出て、使われ方を変えると使った分が変わる。固定のぶんは変わらない
  {
    await page.getByRole("tab", { name: /料金/ }).click();
    const read = async () => ({
      total: await page.locator(".cost-total strong").textContent(),
      split: await page.locator(".cost-split").textContent(),
      rows: await page.locator(".cost-list li").count(),
    });
    const medium = await read();
    await page.getByLabel("使われ方").selectOption("large");
    await sleep(200);
    const large = await read();
    if (shotDir) await page.screenshot({ path: `${shotDir}/11-cost.png` });
    await page.getByLabel("使われ方").selectOption("medium");
    // 部品を選ぶと、その部品だけ想定の量を変えられる。円でも見られる
    await page.locator(".cost-list button", { hasText: "Lambda" }).first().click();
    const field = page.getByLabel("月のリクエスト（回）");
    await field.fill("50000000");
    await field.blur();
    await sleep(200);
    const busy = await read();
    await page.getByLabel("円でも見る：1 ドル").fill("150");
    await sleep(100);
    const yen = await page.locator(".cost-yen").textContent();
    await page.getByRole("button", { name: "元に戻す" }).click();
    await sleep(200);
    const back = await read();
    await page.evaluate(() => localStorage.removeItem("estimate"));
    check(
      "料金：部品ごとに想定の量を変えられ（undo で戻る）、円でも見られる",
      busy.total !== medium.total && back.total === medium.total && /¥[\d,]+/.test(yen),
      `${medium.total} → ${busy.total}（${yen}）→ undo ${back.total}`,
    );
    const fixed = (t) => t.match(/固定 (\S+)/)?.[1];
    check(
      "料金：部品ごとの月額が出て、使われ方を多くすると合計が増え、固定のぶんは変わらない",
      medium.rows >= 4 &&
        medium.total.startsWith("$") &&
        medium.total !== large.total &&
        fixed(medium.split) === fixed(large.split),
      `ふつう ${medium.total} → 多い ${large.total}（${medium.split}）`,
    );
    await page.getByRole("tab", { name: "コード" }).click();
  }

  // コードのかたまりを押すと、図の部品が選ばれる
  await page.getByRole("tab", { name: "コード" }).click();
  await page.locator(".block", { hasText: "Table1:" }).first().click();
  await sleep(100);
  const picked = await page.evaluate(() =>
    window.__hozo.store
      .getState()
      .nodes.filter((n) => n.selected)
      .map((n) => n.id),
  );
  check("対応づけ：コードのかたまりを押すと、図の部品が選ばれる", picked.join() === "dynamodb-1");

  // 形式：CDK と Terraform に切り替えられ、選んだ部品の行が光る。CloudFormation に戻せる
  {
    const formats = page.locator(".formats");
    await formats.getByRole("button", { name: "CDK" }).click();
    await sleep(200);
    const cdk = await code();
    const cdkLit = await page.locator(".ln.lit").allInnerTexts();
    await formats.getByRole("button", { name: "Terraform" }).click();
    await sleep(200);
    const tf = await code();
    const tfLit = await page.locator(".ln.lit").allInnerTexts();
    if (shotDir) await page.screenshot({ path: `${shotDir}/12-terraform.png` });
    await formats.getByRole("button", { name: "CFN" }).click();
    await sleep(200);
    const back = await code();
    await page.evaluate(() => localStorage.removeItem("format"));
    check(
      "形式：CDK と Terraform に切り替えられ、選んだ部品の行が光り、CloudFormation に戻せる",
      cdk.includes('new dynamodb.CfnTable(this, "Table1"') &&
        cdkLit.some((l) => l.includes("dynamodb.CfnTable")) &&
        tf.includes('resource "awscc_dynamodb_table" "table1"') &&
        tfLit.some((l) => l.includes("awscc_dynamodb_table")) &&
        back.includes("Table1:"),
    );
  }

  // 持ち出し：コードをコピーでき、形式に合った名前のファイルに保存できる。頭にお知らせが入る
  {
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin: URL });
    await page.getByRole("button", { name: "コードをコピー" }).click();
    await sleep(100);
    const said = await page.locator(".code-said").textContent();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    await page.locator(".formats").getByRole("button", { name: "Terraform" }).click();
    await sleep(200);
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      page.getByRole("button", { name: "main.tf として保存" }).click(),
    ]);
    const saved = await (await download.createReadStream()).toArray();
    const file = Buffer.concat(saved).toString("utf8");
    await page.locator(".formats").getByRole("button", { name: "CFN" }).click();
    await page.evaluate(() => localStorage.removeItem("format"));
    check(
      "持ち出し：コードをコピーでき、形式に合った名前で保存でき、頭にお知らせが入る",
      said === "コピーしました" &&
        copied.startsWith("# 補ったこと") &&
        copied.includes("Table1:") &&
        download.suggestedFilename() === "main.tf" &&
        file.includes('resource "awscc_dynamodb_table"'),
      `${download.suggestedFilename()}、${file.split("\n").length} 行`,
    );
  }

  // 詳細カード：見出しをつかんで動かせて、開きなおしても同じ場所に出る
  {
    await page.locator('.react-flow__node[data-id="dynamodb-1"]').click();
    const h = await centre(page, ".pane h2");
    const from = await page.locator(".pane").boundingBox();
    await page.mouse.move(h.x, h.y);
    await page.mouse.down();
    await page.mouse.move(h.x - 300, h.y + 120, { steps: 10 });
    await page.mouse.up();
    const to = await page.locator(".pane").boundingBox();
    await page.reload();
    await page.waitForSelector(".react-flow__node");
    await page.locator('.react-flow__node[data-id="dynamodb-1"]').click();
    const again = await page.locator(".pane").boundingBox();
    check(
      "詳細カード：見出しをつかんで動かせて、読みこみなおしても同じ場所に出る",
      Math.abs(to.x - (from.x - 300)) < 1 &&
        Math.abs(to.y - (from.y + 120)) < 1 &&
        Math.abs(again.x - to.x) < 1 &&
        Math.abs(again.y - to.y) < 1,
      `${Math.round(from.x)},${Math.round(from.y)} → ${Math.round(again.x)},${Math.round(again.y)}`,
    );
    // 右下の角で大きさを変えられて、読みこみなおしても同じ大きさで出る
    const g = await centre(page, ".pane-grip");
    await page.mouse.move(g.x, g.y);
    await page.mouse.down();
    await page.mouse.move(g.x + 120, g.y + 80, { steps: 10 });
    await page.mouse.up();
    const grown = await page.locator(".pane").boundingBox();
    await page.reload();
    await page.waitForSelector(".react-flow__node");
    await page.locator('.react-flow__node[data-id="dynamodb-1"]').click();
    const kept = await page.locator(".pane").boundingBox();
    check(
      "詳細カード：右下の角で大きさを変えられて、読みこみなおしても同じ大きさで出る",
      Math.abs(grown.width - (again.width + 120)) < 2 &&
        Math.abs(kept.width - grown.width) < 1 &&
        Math.abs(kept.height - grown.height) < 1,
      `${Math.round(again.width)}x${Math.round(again.height)} → ${Math.round(kept.width)}x${Math.round(kept.height)}`,
    );
    await page.evaluate(() => {
      localStorage.removeItem("pane-pos");
      localStorage.removeItem("pane-size");
    });
  }

  // 置き場所：右に置けて、キャンバスはそのぶん縮む。読みこみなおしても右のまま
  {
    await page.getByRole("button", { name: "生成結果を右に置く" }).click();
    await sleep(200);
    const dock = await page.locator(".dock").boundingBox();
    const canvas = await page.locator(".canvas").boundingBox();
    const lines = await page.locator(".code-scroll .ln").count();
    await page.reload();
    await page.waitForSelector(".code-scroll .block");
    const again = await page.locator(".dock").boundingBox();
    if (shotDir) await page.screenshot({ path: `${shotDir}/11-right.png` });
    await page.getByRole("button", { name: "生成結果を下に置く" }).click();
    await sleep(200);
    const back = await page.locator(".dock").boundingBox();
    check(
      "置き場所：生成結果を右に置けて、読みこみなおしても右のまま。下にも戻せる",
      dock.x > 1000 &&
        dock.height > 800 &&
        canvas.x + canvas.width <= dock.x &&
        lines > 50 &&
        Math.abs(again.x - dock.x) < 1 &&
        back.width > 1600,
      `幅 ${dock.width}px、高さ ${dock.height}px、コード ${lines} 行、キャンバスの右端 ${canvas.x + canvas.width} / ドックの左端 ${dock.x}`,
    );
  }

  // 英語：ブラウザが英語なら英語で始まり、ボタンで日本語に切り替えられる
  {
    const en = await open(browser, "", "en");
    await en.waitForSelector(".code-scroll .block");
    const tray = await en.locator(".tray").textContent();
    const text = await en.locator(".code-scroll").textContent();
    await en.locator('.react-flow__node[data-id="s3-1"]').click();
    const detail = await en.locator(".pane").textContent();
    const japanese = /[\u3040-\u30ff\u4e00-\u9fff]/;
    const clean = !japanese.test(
      tray + text + detail + (await en.locator(".dock-bar").textContent()),
    );
    await en.getByRole("button", { name: "日本語にする" }).click();
    await sleep(200);
    const back = await en.locator(".tray").textContent();
    check(
      "英語：部品の一覧・詳細・コードに日本語が残らず、ボタンで日本語に戻せる",
      tray.includes("Bucket") &&
        text.includes("Resources:Parts") &&
        detail.includes("Versioning") &&
        clean &&
        back.includes("バケット"),
    );
    if (shotDir) {
      await en.getByRole("button", { name: "Switch to English" }).click();
      await sleep(200);
      await en.screenshot({ path: `${shotDir}/10-english.png` });
    }
    await en.close();
  }

  // 畳む・開く
  await page.getByRole("button", { name: "生成結果を畳む" }).click();
  const shut = await page.locator(".dock").boundingBox();
  check(
    "ドック：畳むと 1 行になり、行数が見える",
    shut.height === 36,
    await page.locator(".dock-count").textContent(),
  );
  await page.close();

  // 変換にかかる時間（目標：ドロップからコード反映まで 100ms 以内）
  for (const [n, format] of [
    [0, "CFN"],
    [200, "CFN"],
    [200, "CDK"],
    [200, "Terraform"],
  ]) {
    const big = await open(browser, n ? `?n=${n}` : "");
    await big.waitForSelector(".code-scroll .block");
    if (format !== "CFN") {
      await big.locator(".formats").getByRole("button", { name: format }).click();
      await sleep(300);
    }
    const hb = await hole(big, "dynamodb-1");
    const t = await big.evaluate(() => performance.now());
    await pull(big, "lambda-1", hb.x - 10, hb.y + 6);
    await big.waitForFunction(() =>
      document.querySelector(".code-scroll")?.textContent.includes("TABLE_NAME"),
    );
    const r = await big.evaluate(() => {
      const e = window.__hozo.engine;
      return { last: e.last, lines: document.querySelectorAll(".ln").length };
    });
    // 線を足してから、コードの画面が描き直されるまで
    const paint = await big.evaluate(async () => {
      const s = window.__hozo.store;
      const t0 = performance.now();
      s.getState().setEdges((es) => [
        ...es,
        { id: "t", source: "lambda-2", target: "s3-1", type: "cord" },
      ]);
      await new Promise((done) => {
        const tick = () =>
          document.querySelector(".code-scroll")?.textContent.includes("BUCKET_NAME")
            ? done()
            : requestAnimationFrame(tick);
        tick();
      });
      return performance.now() - t0;
    });
    if (format !== "CFN") await big.evaluate(() => localStorage.removeItem("format"));
    check(
      `反映の速さ：部品 ${6 + n} 個・${format}（コード ${r.lines} 行）`,
      ci || paint < 100,
      `変換 ${r.last.toFixed(1)}ms、線を足してから画面に出るまで ${paint.toFixed(1)}ms${ci ? "、CI では判定しない" : ""}`,
    );
    void t;
    await big.close();
  }
}

/** 新しい図の窓から、空の図を選ぶ */
async function blank(page) {
  await page.getByRole("button", { name: "新しい図" }).click();
  await page.locator(".presets .preset", { hasText: "空の図" }).click();
  await sleep(200);
}

/** 新しい図の窓：見本の図を選んで始められ、元に戻すで戻せる */
async function presets(browser) {
  const page = await open(browser);
  const kinds = () =>
    page.evaluate(() =>
      window.__hozo.store
        .getState()
        .nodes.map((n) => n.data.kind)
        .sort()
        .join(","),
    );
  const first = await kinds();
  await page.getByRole("button", { name: "新しい図" }).click();
  const thumbs = page.locator(".preset-thumb:not(.preset-blank) svg");
  await thumbs.nth(5).waitFor({ timeout: 5000 });
  check(
    "見本：新しい図の窓に、空の図と 6 つの見本が縮図つきで並ぶ",
    (await page.locator(".presets .preset").count()) === 7 && (await thumbs.count()) === 6,
  );
  await page.keyboard.press("Escape");
  await sleep(200);
  check(
    "見本：Esc で窓を閉じても、図は変わらない",
    !(await page.locator(".presets").isVisible()) && (await kinds()) === first,
  );

  await page.getByRole("button", { name: "新しい図" }).click();
  await page.locator(".presets .preset", { hasText: "サーバーレス API" }).click();
  await sleep(400);
  const opened = await kinds();
  const toast = await page.locator(".toast").textContent();
  const code = await page.locator(".code-scroll").textContent();
  check(
    "見本：サーバーレス API を選ぶと、その図になり、コードも変わる",
    opened === "apigw,cognito,dynamodb,lambda,user" &&
      toast.includes("サーバーレス API を開きました") &&
      code.includes("AWS::Cognito::UserPool"),
    `${opened} / ${toast}`,
  );
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(300);
  check("見本：元に戻すと、前の図に戻る", (await kinds()) === first);
  await page.close();

  const en = await open(browser, "", "en");
  await en.getByRole("button", { name: "New diagram" }).click();
  check(
    "見本：英語では、見本の名前も英語になる",
    (await en.locator(".presets .preset", { hasText: "Serverless API" }).count()) === 1,
  );
  await en.close();
}

async function files(browser) {
  const page = await open(browser);
  const count = () => page.evaluate(() => window.__hozo.store.getState().nodes.length);
  const first = await count();

  // 部品を足すと、読みこみなおしても残る
  await page.locator(".tray-item", { hasText: "SQS" }).first().click();
  await sleep(600);
  const added = await count();
  await page.reload();
  await page.waitForSelector(".react-flow__node");
  const kept = await count();
  check(
    "図：部品を足すと、読みこみなおしても残る",
    added === first + 1 && kept === added,
    `${first} → ${kept} 個`,
  );

  // ファイルに保存し、新しい図にしてから開くと、元に戻る。新しい図は undo で戻せる
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "図をファイルに保存" }).click(),
  ]);
  const path = await download.path();
  await blank(page);
  const empty = await count();
  await page.getByRole("button", { name: "元に戻す" }).click();
  await sleep(200);
  const undone = await count();
  await blank(page);
  await page.locator('input[type="file"]').setInputFiles(path);
  await sleep(500);
  const opened = await count();
  const code = await page.locator(".code-scroll").textContent();
  // 図でないファイルは、理由を出して開かない
  await page.locator('input[type="file"]').setInputFiles({
    name: "x.json",
    mimeType: "application/json",
    buffer: Buffer.from('{"hello": 1}'),
  });
  await sleep(200);
  const refused = await page.locator(".toast").textContent();
  check(
    "図：ファイルに保存して開きなおせる。新しい図は undo で戻せ、図でないファイルは理由つきで断る",
    download.suggestedFilename() === "diagram.json" &&
      empty === 0 &&
      undone === added &&
      opened === added &&
      code.includes("Queue") &&
      refused.includes("図のファイルではありません") &&
      (await count()) === added,
    `空 ${empty} 個 → undo ${undone} 個 → 開く ${opened} 個 / ${refused}`,
  );
  await page.close();
}

/** 左（部品の一覧）と右（詳細）のパネルを隠せて、読みこみなおしても覚えている */
async function panels(browser) {
  const page = await open(browser);
  const count = (sel) => page.locator(sel).count();
  const left = page.getByRole("button", { name: "部品の一覧", exact: true });
  const right = page.getByRole("button", { name: "コードの欄", exact: true });
  // 見えているか（コードの欄は、隠しても画面からは外さない）
  const seen = async () => [
    await count(".tray"),
    await page.locator(".dock").evaluate((d) => (d.getBoundingClientRect().height > 0 ? 1 : 0)),
  ];
  // 隠しても、危ない組み方の印は出続けるか（チェックの結果はコードの欄が配っている）
  const marks = () => count(".react-flow__node .risk-mark");
  const shown = await seen();
  await left.click();
  await right.click();
  await sleep(200);
  const gone = await seen();
  const pressed = [
    await left.getAttribute("aria-pressed"),
    await right.getAttribute("aria-pressed"),
  ];
  const dockH = await page.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--dock-h").trim(),
  );
  await page.reload();
  await page.waitForSelector(".react-flow__node");
  const kept = await seen();
  // 隠したまま、バケットの公開ブロックを切る
  const before = await marks();
  await page.evaluate(() =>
    window.__hozo.store
      .getState()
      .setNodes((ns) =>
        ns.map((n) =>
          n.id === "s3-1"
            ? { ...n, data: { ...n.data, props: { ...n.data.props, block: false } } }
            : n,
        ),
      ),
  );
  await sleep(300);
  const after = await marks();
  await left.click();
  await right.click();
  await sleep(200);
  const back = await seen();
  check(
    "パネル：部品の一覧とコードの欄を隠せる。キャンバスが広がり、読みこみなおしても隠れたまま、押せばまた出る",
    shown.join() === "1,1" &&
      gone.join() === "0,0" &&
      pressed.join() === "false,false" &&
      dockH === "0px" &&
      kept.join() === "0,0" &&
      back.join() === "1,1" &&
      before === 0 &&
      after > 0,
    `出ている ${shown} → 隠す ${gone}（--dock-h ${dockH}） → 読みこみなおし ${kept} → 出す ${back}、隠したまま公開ブロックを切ると危ない印 ${before} → ${after}`,
  );
  await page.close();
}

/** 右クリックを送る。上に何が重なっていても、そのものに届くよう、要素へ直接送る */
async function rightClick(page, selector) {
  const el = page.locator(selector).first();
  const r = await el.boundingBox();
  await el.dispatchEvent("contextmenu", {
    clientX: r.x + Math.min(40, r.width / 2),
    clientY: r.y + Math.min(30, r.height / 2),
    button: 2,
  });
  await page.locator(".ctx").waitFor();
}

/** 右クリックのメニューを開いて、項目を選ぶ */
async function menuPick(page, selector, label) {
  await rightClick(page, selector);
  await page.getByRole("menuitem", { name: label, exact: true }).click();
}

/** 右クリックのメニュー：押したものに合う項目が出て、選ぶと効き、元に戻すで戻る。キーボードでも使える */
async function menu(browser) {
  const page = await open(browser);
  const labels = () => page.locator(".ctx [role=menuitem]").allTextContents();
  check(
    "メニュー：上の帯には、図を整えるボタンがない（メニューに移した）",
    (await page.getByRole("button", { name: "図を整える" }).count()) === 0,
  );

  await rightClick(page, ".react-flow__pane");
  const pane = await labels();
  await page.keyboard.press("Escape");
  await sleep(100);
  check(
    "メニュー：何もないところでは、整える・全体を表示・ペンが出て、Esc で閉じる",
    pane.join("|") === "図を整える|全体を表示|ペンで描く" &&
      (await page.locator(".ctx").count()) === 0,
    pane.join("|"),
  );

  await rightClick(page, '.react-flow__node[data-id="subnet-1"]');
  const box = await labels();
  await page.mouse.click(1300, 630);
  await sleep(100);
  check(
    "メニュー：箱では、箱の中を整える・全体を整える・削除が出て、外を押すと閉じる",
    box.join("|") === "この箱の中を整える|図全体を整える|削除⌫" &&
      (await page.locator(".ctx").count()) === 0,
    box.join("|"),
  );

  const count = () => page.evaluate(() => window.__hozo.store.getState().nodes.length);
  const first = await count();
  await menuPick(page, '.react-flow__node[data-id="lambda-1"]', "削除");
  await sleep(200);
  const removed = await count();
  await page.keyboard.press("ControlOrMeta+z");
  await sleep(200);
  check(
    "メニュー：部品を削除でき、元に戻すで戻る",
    removed === first - 1 && (await count()) === first,
    `${first} → ${removed} → ${await count()}`,
  );

  await page.evaluate(() =>
    window.__hozo.store
      .getState()
      .setEdges(() => [
        { id: "lambda-1>dynamodb-1", source: "lambda-1", target: "dynamodb-1", type: "cord" },
      ]),
  );
  await sleep(200);
  await menuPick(page, '.react-flow__edge[data-id="lambda-1>dynamodb-1"]', "線を外す");
  await sleep(200);
  const edges = await page.evaluate(() => window.__hozo.store.getState().edges.length);
  check("メニュー：線の上では、線を外せる", edges === 0);

  // キーボード：Shift+F10 で開き、矢印で移り、Enter で選ぶ
  await page.locator(".react-flow__pane").click({ position: { x: 5, y: 5 }, force: true });
  await page.keyboard.press("Shift+F10");
  await page.locator(".ctx").waitFor();
  await page.keyboard.press("ArrowDown");
  const focused = await page.evaluate(() => document.activeElement?.textContent);
  await page.keyboard.press("Escape");
  check(
    "メニュー：Shift+F10 で開き、矢印で項目を移れる",
    focused === "全体を表示",
    `focus ${focused}`,
  );
  await page.close();

  const en = await open(browser, "", "en");
  await rightClick(en, ".react-flow__pane");
  const english = await en.locator(".ctx [role=menuitem]").allTextContents();
  check(
    "メニュー：英語では、項目も英語になる",
    english[0] === "Tidy the diagram",
    english.join("|"),
  );
  await en.close();
}

/** 図を整える：重ならない・箱に収まる・線の向きに並ぶ・ばねで動く・undo 1 回で戻る・箱の中だけも整えられる */
async function tidyUp(browser) {
  const page = await open(browser);
  const before = await page.evaluate(() => {
    const s = window.__hozo.store.getState();
    // サブネットに関数を入れ、関数 → 表、関数 → S3、S3 → 2 つ目の関数 とつなぐ
    s.setNodes((ns) =>
      ns.map((n) =>
        n.id === "lambda-2" ? { ...n, parentId: "subnet-1", position: { x: 40, y: 60 } } : n,
      ),
    );
    s.setEdges(() =>
      [
        ["lambda-1", "dynamodb-1"],
        ["lambda-1", "s3-1"],
        ["s3-1", "lambda-2"],
      ].map(([a, b]) => ({ id: `${a}>${b}`, source: a, target: b, type: "cord" })),
    );
    return s.past.length;
  });
  const start = await state(page);
  const tidyAll = () => menuPick(page, ".react-flow__pane", "図を整える");
  await tidyAll();
  await sleep(60);
  const mid = await state(page);
  await sleep(900);
  const done = await state(page);

  const n = done.nodes;
  const ids = Object.keys(n);
  const box = (id) => n[id];
  let overlap = "";
  let outside = "";
  for (const a of ids) {
    for (const b of ids) {
      if (a >= b || n[a].parent !== n[b].parent) continue;
      const A = box(a);
      const B = box(b);
      const apart =
        A.x + A.w + 12 <= B.x ||
        B.x + B.w + 12 <= A.x ||
        A.y + A.h + 12 <= B.y ||
        B.y + B.h + 12 <= A.y;
      if (!apart) overlap = `${a} と ${b}`;
    }
    const p = n[a].parent && n[n[a].parent];
    if (p && (n[a].x < 0 || n[a].y < 0 || n[a].x + n[a].w > p.w || n[a].y + n[a].h > p.h))
      outside = a;
  }
  const flows = n["lambda-1"].x < n["dynamodb-1"].x && n["lambda-1"].x < n["s3-1"].x;
  check(
    "整える：部品が重ならず、箱からはみ出さず、線の向き（左から右）に並ぶ。undo の控えは 1 つ",
    !overlap && !outside && flows && done.past === before + 1,
    overlap
      ? `重なる：${overlap}`
      : outside
        ? `はみ出す：${outside}`
        : `控え ${before} → ${done.past}`,
  );
  const moving = ids.find((id) => {
    const a = start.nodes[id];
    const m = mid.nodes[id];
    const b = done.nodes[id];
    return Math.abs(a.x - b.x) > 40 && Math.abs(m.x - a.x) > 1 && Math.abs(m.x - b.x) > 1;
  });
  check("整える：行き先へ、途中を通って動く（一瞬で飛ばない）", Boolean(moving), moving ?? "");

  await page.getByRole("button", { name: "元に戻す" }).click();
  await sleep(200);
  const undone = await state(page);
  check(
    "整える：undo 1 回で、整える前の図に戻る",
    JSON.stringify(undone.nodes) === JSON.stringify(start.nodes) && undone.past === before,
  );

  await page.getByRole("button", { name: "やり直す" }).click();
  await sleep(200);
  await tidyAll();
  await sleep(300);
  const again = await state(page);
  const toast = await page.locator(".toast").textContent();
  check(
    "整える：もう整っていれば何も動かさず、そう伝える",
    again.past === before + 1 && toast.includes("もう整っています"),
    toast,
  );

  // 箱の上で開いたメニューからは、その箱の中だけ
  await page.evaluate(() => {
    const s = window.__hozo.store.getState();
    s.setNodes((ns) =>
      ns.map((n) =>
        n.id === "lambda-2"
          ? { ...n, position: { x: n.position.x + 90, y: n.position.y + 50 } }
          : n.id === "s3-1"
            ? { ...n, position: { x: n.position.x + 300, y: n.position.y + 300 } }
            : n,
      ),
    );
  });
  const scoped = await state(page);
  await menuPick(page, '.react-flow__node[data-id="subnet-1"]', "この箱の中を整える");
  await sleep(900);
  const after = await state(page);
  check(
    "整える：箱の上の右クリックから、その箱の中だけを整える",
    after.nodes["lambda-2"].x !== scoped.nodes["lambda-2"].x &&
      after.nodes["s3-1"].x === scoped.nodes["s3-1"].x &&
      after.nodes["subnet-1"].x === scoped.nodes["subnet-1"].x,
  );
  await page.close();

  // 部品 206 個：メニューの項目を押してから、行き先が決まって最初の 1 コマを描くまで
  const big = await open(browser, "?n=200");
  await rightClick(big, ".react-flow__pane");
  const ms = await big.evaluate(async () => {
    const item = [...document.querySelectorAll("[role=menuitem]")].find(
      (b) => b.textContent === "図を整える",
    );
    const t = performance.now();
    item.click();
    await new Promise((r) => requestAnimationFrame(() => r()));
    return performance.now() - t;
  });
  await sleep(1200);
  const bigDone = await state(big);
  const nodes = Object.entries(bigDone.nodes).filter(([, v]) => !v.parent);
  let bigOverlap = 0;
  for (const [a, A] of nodes) {
    for (const [b, B] of nodes) {
      if (a >= b) continue;
      if (!(A.x + A.w <= B.x || B.x + B.w <= A.x || A.y + A.h <= B.y || B.y + B.h <= A.y))
        bigOverlap++;
    }
  }
  check(
    "整える：部品 206 個でも重ならない",
    bigOverlap === 0,
    `押してから最初のコマまで ${ms.toFixed(1)}ms`,
  );
  await big.close();
}

/**
 * AI レビュー（Hozo Cloud）のつなぐ側。
 * つなぐ先はビルドのときに決まるので、偽の URL を入れて別のフォルダにもう 1 度ビルドし、別のポートで開く。
 * Hozo Cloud への通信は Playwright で横取りして、決まった答えを返す（外には出ない）。
 */
async function cloud(browser) {
  // つなぐ先のないビルド（公開しているデモと同じ）には、AI の欄が出ない
  const plain = await open(browser);
  await plain.getByRole("tab", { name: "チェック" }).click();
  await sleep(200);
  check(
    "AI：つなぐ先のないビルドには、AI の欄が出ない",
    (await plain.locator(".ai").count()) === 0,
  );
  await plain.close();

  const CLOUD = "https://cloud.hozo.test";
  const PORT = 4174;
  const dir = mkdtempSync(join(tmpdir(), "hozo-cloud-"));
  const built = spawnSync(
    "pnpm",
    ["exec", "vite", "build", "--outDir", dir, "--emptyOutDir", "--logLevel", "warn"],
    // 末尾の / は、画面の側で落とす
    {
      env: {
        ...process.env,
        VITE_HOZO_CLOUD_URL: `${CLOUD}/`,
        VITE_HOZO_CLOUD_JOIN_URL:
          "https://github.com/example/hozo/issues/new?template=ai-review-beta.yml",
      },
      stdio: "inherit",
    },
  );
  if (built.status !== 0) {
    check("AI：つなぐ先を入れてビルドできる", false);
    rmSync(dir, { recursive: true, force: true });
    return;
  }
  const preview = spawn(
    "pnpm",
    // 4173 の配信と同時に動かすので、Vite の「1 つのプロジェクトに配信は 1 つ」の決まりを外す
    [
      "exec",
      "vite",
      "preview",
      "--outDir",
      dir,
      "--port",
      String(PORT),
      "--strictPort",
      "--bypass-lock",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  // 配信が立ち上がらないときに原因が見えるよう、出力を控えておく
  let served = "";
  preview.stdout.on("data", (d) => {
    served += d;
  });
  preview.stderr.on("data", (d) => {
    served += d;
  });
  preview.on("exit", (code) => {
    served += `\n(exit ${code})`;
  });
  const REVIEW = {
    summary: "確かめ用の答えです。",
    proposals: [
      {
        id: "p1",
        title: "まとめて直す",
        why: "確かめのため。",
        level: "caution",
        ops: [
          { op: "set_prop", node: "s3-1", key: "versioning", value: true },
          { op: "add_edge", source: "lambda-1", target: "dynamodb-1", access: "read" },
          { op: "add_node", ref: "new-1", kind: "sqs", title: "jobs" },
          { op: "add_edge", source: "lambda-2", target: "new-1", access: "both" },
          { op: "add_node", ref: "new-2", kind: "rds", parent: "subnet-1" },
        ],
      },
      {
        id: "p2",
        title: "つながらない線",
        why: "弾かれるはず。",
        level: "caution",
        ops: [{ op: "add_edge", source: "s3-1", target: "dynamodb-1", access: "both" }],
      },
    ],
    remainingToday: 6,
  };
  const seen = { auth: new Set(), paths: [], review: null };
  const cors = {
    "access-control-allow-origin": "*",
    "access-control-allow-headers": "authorization, content-type",
    "access-control-allow-methods": "GET, POST, OPTIONS",
  };
  const reply = (route, body) =>
    route.fulfill({
      status: 200,
      headers: cors,
      contentType: "application/json",
      body: JSON.stringify(body),
    });
  try {
    const page = await open(
      browser,
      "#keep=1&hozo_token=test-token",
      "ja",
      `http://localhost:${PORT}/`,
      (p) =>
        p.route(`${CLOUD}/**`, async (route) => {
          const req = route.request();
          if (req.method() === "OPTIONS") return route.fulfill({ status: 204, headers: cors });
          const path = new globalThis.URL(req.url()).pathname; // URL はこのファイルでは配信の文字列
          seen.paths.push(path);
          seen.auth.add(req.headers().authorization ?? "");
          if (path === "/me")
            return reply(route, { login: "tester", limitPerDay: 10, remainingToday: 7 });
          if (path === "/review") {
            seen.review = req.postDataJSON();
            await sleep(300); // 待っているあいだの表示が出る
            return reply(route, REVIEW);
          }
          return route.fulfill({ status: 404, headers: cors, body: "{}" });
        }),
    );
    const where = await page.evaluate(() => ({
      token: localStorage.getItem("hozo-cloud-token"),
      href: location.href,
    }));
    check(
      "AI：ログインから戻ったトークンを覚え、URL からは消す（ほかの # の値は残す）",
      where.token === "test-token" &&
        !where.href.includes("hozo_token") &&
        where.href.endsWith("#keep=1"),
      where.href,
    );

    // 指摘の欄を開くと、ログインした人と残りの回数が出る。最初の 1 回は、送る前に同意を聞く
    await page.getByRole("tab", { name: "チェック" }).click();
    await page.locator(".ai-me", { hasText: "tester" }).waitFor({ timeout: 5000 });
    const shot = async () =>
      page.evaluate(() => JSON.stringify(window.__hozo.store.getState().snap()));
    const before = await shot();
    const pastBefore = await page.evaluate(() => window.__hozo.store.getState().past.length);
    await page.getByRole("button", { name: "図全体を AI に見てもらう" }).click();
    await page.locator(".ai-consent").waitFor({ timeout: 2000 });
    const asked = await page.locator(".ai-consent").count();
    await page.getByRole("button", { name: "同意して送る" }).click();
    await page.locator(".ai-busy").waitFor({ timeout: 2000 });
    await page.locator(".ai-card").first().waitFor({ timeout: 10000 });
    const r = seen.review ?? {};
    const s3 = r.graph?.nodes?.find((n) => n.id === "s3-1");
    check(
      "AI：同意のあとで送る。トークン・図（詳細設計は入れない）・部品の決まり・チェックの結果が届く",
      asked === 1 &&
        [...seen.auth].every((a) => a === "Bearer test-token") &&
        seen.paths.every((p) => p === "/me" || p === "/review") &&
        r.version === 1 &&
        r.lang === "ja" &&
        !!s3 &&
        !("cfn" in s3.props) &&
        r.catalog?.parts?.lambda?.targets?.includes("dynamodb") &&
        Array.isArray(r.findings),
      `${seen.paths.join(", ")}`,
    );

    // 通らない提案は、理由つきで押せない
    const bad = page.locator(".ai-card", { hasText: "つながらない線" });
    const badText = await bad.textContent();
    check(
      "AI：つながらない線の提案は、理由つきで適用できない",
      (await bad.getByRole("button", { name: "適用", exact: true }).isDisabled()) &&
        badText.includes("適用できません") &&
        badText.includes("つながりません"),
      badText.slice(0, 80),
    );

    // 適用すると図が変わり、1 手として積まれる。undo 1 回で元に戻る
    const good = page.locator(".ai-card", { hasText: "まとめて直す" });
    const words = await good.locator(".ai-ops").textContent();
    await good.getByRole("button", { name: "適用", exact: true }).click();
    await sleep(300);
    const after = await page.evaluate(() => {
      const s = window.__hozo.store.getState();
      const s3n = s.nodes.find((n) => n.id === "s3-1");
      const sqs = s.nodes.find((n) => n.data.kind === "sqs");
      const rds = s.nodes.find((n) => n.data.kind === "rds");
      const read = s.edges.find((e) => e.id === "lambda-1>dynamodb-1");
      return {
        past: s.past.length,
        versioning: s3n?.data.props.versioning,
        read: read?.data?.access,
        sqs: sqs?.data.props.name,
        toSqs: !!sqs && s.edges.some((e) => e.source === "lambda-2" && e.target === sqs.id),
        rds: rds?.parentId,
      };
    });
    const appliedText = await good.textContent();
    check(
      "AI：提案を適用すると図が変わり、言葉の説明も出る",
      after.versioning === true &&
        after.read === "read" &&
        after.sqs === "jobs" &&
        after.toSqs &&
        after.rds === "subnet-1" &&
        after.past === pastBefore + 1 &&
        appliedText.includes("適用しました") &&
        words.includes("バージョン管理 を オン にする"),
      JSON.stringify(after),
    );
    const left = await page.locator(".ai-me").textContent();
    await page.getByRole("button", { name: "元に戻す" }).click();
    await sleep(300);
    const undone = await shot();
    const again = await good.getByRole("button", { name: "適用", exact: true }).isEnabled();
    check(
      "AI：undo 1 回で、適用する前の図に戻る（提案はまた適用できる）",
      undone === before && again,
      `残り：${left}`,
    );
    if (shotDir) await page.screenshot({ path: `${shotDir}/ai-review.png` });
    await page.close();

    // ベータの対象外のアカウントは、送るボタンの代わりに、申しこみの場所を案内する
    const outside = await open(
      browser,
      "#hozo_token=test-token",
      "ja",
      `http://localhost:${PORT}/`,
      (p) =>
        p.route(`${CLOUD}/**`, (route) =>
          route.request().method() === "OPTIONS"
            ? route.fulfill({ status: 204, headers: cors })
            : route.fulfill({
                status: 403,
                headers: cors,
                contentType: "application/json",
                body: JSON.stringify({ error: "not_allowed" }),
              }),
        ),
    );
    await outside.getByRole("tab", { name: "チェック" }).click();
    await sleep(400);
    const join = outside.getByRole("link", { name: "ベータに申しこむ" });
    const href = (await join.count()) ? await join.getAttribute("href") : null;
    const send = await outside.getByRole("button", { name: "図全体を AI に見てもらう" }).count();
    check(
      "AI：ベータの対象外なら、送るボタンは出さず、申しこみの場所を案内する",
      href?.endsWith("template=ai-review-beta.yml") === true && send === 0,
      href ?? "案内なし",
    );
    await outside.close();
  } catch (e) {
    console.log(`AI の確認で止まりました。配信（ポート ${PORT}）の出力：\n${served || "(なし)"}`);
    throw e;
  } finally {
    preview.kill();
    rmSync(dir, { recursive: true, force: true });
  }
}

async function record(page, moveTo, label) {
  await page.evaluate(() => window.__hozo.perf.start());
  const t0 = Date.now();
  while (Date.now() - t0 < 5000) await moveTo((Date.now() - t0) / 1000);
  const r = await page.evaluate(() => window.__hozo.perf.stop());
  await page.mouse.up();
  console.log(
    `${label}: 平均 ${r.fps.toFixed(1)} fps / 95% ${r.p95Ms.toFixed(1)}ms / 99% ${r.p99Ms.toFixed(1)}ms / 最長 ${r.maxMs.toFixed(1)}ms / コマ落ち ${r.dropped} 回（${r.frames} コマ中）`,
  );
  if (r.fps < 59 || r.dropped > 0) failed++;
}

/** 5 秒ずつ、(1) 線を引き回す (2) 線のついた部品を引き回す、の 2 通りでフレームの間隔を記録する。 */
async function fps(browser, extra, slow = 1) {
  const page = await open(browser, extra ? `?n=${extra}` : "");
  if (slow > 1) {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: slow });
  }
  const tag = `部品 ${String(6 + extra).padStart(3)} 個${slow > 1 ? `・CPU 1/${slow}` : ""}`;
  const h = await hole(page, "dynamodb-1");

  // (1) 穴の前を中心に、吸着の内と外を行き来する
  const p = await peg(page, "lambda-1");
  await page.mouse.move(p.x, p.y);
  await page.mouse.down();
  await record(
    page,
    (t) => page.mouse.move(h.x - 40 + Math.cos(t * 2.4) * 110, h.y + Math.sin(t * 3.1) * 90),
    `${tag}・線を引く  `,
  );

  // (2) 線をつないでから、その部品をつかんで動かす
  await pull(page, "lambda-1", h.x, h.y);
  const a = await rect(page, "lambda-1");
  await page.mouse.move(a.x + 100, a.y + 14);
  await page.mouse.down();
  await page.mouse.move(a.x + 105, a.y + 19);
  await record(
    page,
    (t) =>
      page.mouse.move(a.x + 100 + Math.cos(t * 2.4) * 130, a.y + 150 + Math.sin(t * 3.1) * 120),
    `${tag}・部品を動かす`,
  );
  await page.close();
}

/** 部品の検索：日本語・英語・読み・別名で見つかり、Enter で置け、「/」で欄に移る */
async function search(browser) {
  const page = await open(browser);
  const box = page.getByRole("searchbox", { name: "部品をさがす" });
  const hits = () => page.locator(".tray-item strong").allTextContents();
  const count = async (kind) =>
    Object.keys((await state(page)).nodes).filter((id) => id.startsWith(`${kind}-`)).length;

  await box.fill("ラムダ");
  const lam = await hits();
  const before = await count("lambda");
  await box.press("Enter");
  await sleep(200);
  check(
    "検索：「ラムダ」で Lambda が先頭に出て、Enter で置ける",
    lam[0] === "Lambda" && (await count("lambda")) === before + 1,
    `${lam.join(", ")}／Lambda ${before} → ${await count("lambda")}`,
  );

  await box.fill("db");
  const db = await hits();
  await box.fill("ｑｕｅｕｅ");
  const q = await hits();
  check(
    "検索：「db」で DynamoDB と RDS、全角の「ｑｕｅｕｅ」で SQS が出る",
    db.includes("DynamoDB") && db.includes("RDS") && q[0] === "SQS",
    `db → ${db.join(", ")}／queue → ${q.join(", ")}`,
  );

  await box.fill("zzz");
  const none = await page.locator(".tray-empty").count();
  await box.press("Escape");
  check(
    "検索：合わなければそう出て、Esc で消すと、まとまりの一覧に戻る",
    none === 1 &&
      (await box.inputValue()) === "" &&
      (await page.locator(".tray-group").count()) > 5,
  );

  // 一覧を隠していても、「/」で出して欄に移る
  await page.getByRole("button", { name: "部品の一覧", exact: true }).click();
  await page.locator(".react-flow__pane").click({ position: { x: 600, y: 500 } });
  const shut = (await page.locator(".tray").count()) === 0;
  await page.keyboard.press("/");
  await sleep(100);
  const focused = await page.evaluate(() => document.activeElement?.getAttribute("type"));
  check(
    "検索：「/」で、隠していた一覧を出して欄に移る",
    shut && focused === "search",
    `隠れていた ${shut}、移った先 ${focused}`,
  );
  await page.close();

  const en = await open(browser, "", "en");
  const enBox = en.getByRole("searchbox", { name: "Search parts" });
  await enBox.fill("auth");
  const auth = await en.locator(".tray-item strong").allTextContents();
  check("検索：英語でも探せる（auth → Cognito）", auth[0] === "Cognito", auth.join(", "));
  await en.close();
}

// 計測は画面なし（ヘッドレス）の Chrome で行う
const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  if (process.argv.includes("--tidy-only")) {
    console.log("— 図を整える —");
    await tidyUp(browser);
    console.log("— 右クリックのメニュー —");
    await menu(browser);
    console.log("— パネル —");
    await panels(browser);
  } else if (process.argv.includes("--files-only")) {
    console.log("— 図のファイル —");
    await files(browser);
    console.log("— 新しい図の窓（見本）—");
    await presets(browser);
  } else if (process.argv.includes("--search-only")) {
    console.log("— 部品の検索 —");
    await search(browser);
  } else if (process.argv.includes("--pen-only")) {
    console.log("— ペン —");
    await pen(browser);
  } else if (process.argv.includes("--cloud-only")) {
    console.log("— AI レビュー（Hozo Cloud は偽物）—");
    await cloud(browser);
  } else if (!process.argv.includes("--fps-only")) {
    console.log("— 動作の確認 —");
    await behaviour(browser);
    console.log("— ペン —");
    await pen(browser);
    console.log("— 部品の検索 —");
    await search(browser);
    console.log("— 図からコードへ —");
    await codegen(browser);
    console.log("— 図のファイル —");
    await files(browser);
    console.log("— 新しい図の窓（見本）—");
    await presets(browser);
    console.log("— 図を整える —");
    await tidyUp(browser);
    console.log("— 右クリックのメニュー —");
    await menu(browser);
    console.log("— パネル —");
    await panels(browser);
    console.log("— AI レビュー（Hozo Cloud は偽物）—");
    await cloud(browser);
  }
  if (
    !ci &&
    !process.argv.includes("--cloud-only") &&
    !process.argv.includes("--tidy-only") &&
    !process.argv.includes("--pen-only") &&
    !process.argv.includes("--search-only") &&
    !process.argv.includes("--files-only")
  ) {
    console.log("— ドラッグ中の fps（ヘッドレスの Chrome、各 5 秒）—");
    for (const n of [0, 60, 200]) await fps(browser, n);
    await fps(browser, 200, 4);
  }
} finally {
  await browser.close();
  server.kill();
}
process.exit(failed ? 1 : 0);
