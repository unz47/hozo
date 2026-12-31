// 画面の言葉の切り替え（日本語・英語）。
//
// 日本語の文をそのまま鍵にして、英語を引く。部品の定義（parts.ts）などは日本語のまま書き、
// 画面に出すところで t() を通す。英語が見つからない文は、日本語のまま出る。

import { create } from "zustand";

export type Lang = "ja" | "en";

const EN: Record<string, string> = {
  // 部品
  ユーザー: "User",
  利用者: "Person",
  端末: "Device",
  "アプリ・機器": "App, hardware",
  外部システム: "External",
  "AWS の外": "Outside AWS",
  メモ: "Note",
  自由に書く: "Free text",
  配信: "Delivery",
  ロードバランサー: "Load balancer",
  関数: "Function",
  コンテナ: "Containers",
  テーブル: "Table",
  バケット: "Bucket",
  データベース: "Database",
  キュー: "Queue",
  トピック: "Topic",
  イベント: "Events",
  ネットワーク: "Network",
  サブネット: "Subnet",
  区画: "Zone",
  サーバー: "Server",
  ワークフロー: "Workflow",
  キャッシュ: "Cache",
  検索: "Search",
  ファイル: "Files",
  ストリーム: "Stream",
  配送: "Delivery",
  メール: "Email",
  ファイアウォール: "Firewall",
  秘密の値: "Secrets",
  "生成 AI": "Generative AI",
  "NAT ゲートウェイ": "NAT Gateway",
  外への出口: "Way out",
  ドメイン: "Domain",
  "API キー": "API key",
  標準のルール: "Managed rules",
  サインイン: "Sign-in",
  メールアドレス: "Email",
  ユーザー名: "Username",
  多要素認証: "MFA",
  標準: "Standard",
  高速: "Express",
  暗号化: "Encryption",
  容量: "Capacity",
  ためる時間: "Buffer",
  自動で更新: "Rotation",
  モデル: "Model",
  守る: "Security",
  // 部品の一覧
  外側: "Outside",
  入口: "Entry",
  処理: "Compute",
  データ: "Data",
  連携: "Messaging",
  書きこみ: "Notes",
  // つながらないとき・入らないとき
  "{a} から {b} へは、じかにはつながりません。": "{a} cannot connect straight to {b}.",
  "向きが逆です。{b} の栓から {a} の穴へ引くと、つながります。":
    "The direction is reversed. Pull from the peg of {b} to the hole of {a}.",
  "あいだに {via} を挟むと、つながります。": "Put {via} in between to connect them.",
  "{a} からつなげるのは、{list} です。": "{a} can connect to {list}.",
  "{a} は、線を受ける側の部品です。": "{a} only receives lines.",
  "{a} は、VPC にじかには置けません。": "{a} cannot sit directly in a VPC.",
  "サブネットの箱の中に落としてください。": "Drop it inside a subnet box.",
  "サブネットの中に、サブネットは入りません。": "A subnet cannot go inside a subnet.",
  "VPC の箱のほうに落としてください。": "Drop it in the VPC box.",
  "{a} は、AWS の外にいます。": "{a} lives outside AWS.",
  "箱の外に置いて、入口の部品に線でつないでください。":
    "Keep it outside the boxes and connect it to an entry part.",
  "{a} は、VPC の外で動く部品です。": "{a} runs outside a VPC.",
  "箱の外に置けば、そのままつなげます。": "Keep it outside the boxes and connect it as it is.",
  "、": ", ",
  "WAF は、HTTP API には付けられません。": "WAF cannot be attached to an HTTP API.",
  "API Gateway の手前に CloudFront を置き、WAF を CloudFront につないでください。":
    "Put CloudFront in front of API Gateway and connect WAF to CloudFront.",
  "App Runner の独自ドメインは、テンプレートでは設定できません。":
    "A custom domain for App Runner cannot be set in a template.",
  "App Runner のコンソールで、ドメインを関連付けてください。":
    "Link the domain in the App Runner console.",
  "ロードバランサーでの認証は HTTPS でしか使えず、証明書をまだ図で指定できません。":
    "Load balancer auth works only over HTTPS, and certificates cannot be set in the diagram yet.",
  "認証が要るなら、API Gateway を入口にして Cognito へつないでください。":
    "If you need auth, use API Gateway as the entry and connect it to Cognito.",
  "AppSync は、VPC の中の OpenSearch を使えません。": "AppSync cannot use OpenSearch inside a VPC.",
  "App Runner は VPC の外で動くので、{b} に届きません。":
    "App Runner runs outside the VPC, so it cannot reach {b}.",
  "サブネットの箱に ECS を置いて、そこからつないでください。":
    "Place ECS in a subnet box and connect from there.",
  // 詳細
  名前: "Name",
  ランタイム: "Runtime",
  メモリ: "Memory",
  タイムアウト: "Timeout",
  秒: "sec",
  台: "tasks",
  キー: "Key",
  課金: "Billing",
  オンデマンド: "On-demand",
  プロビジョンド: "Provisioned",
  バージョン管理: "Versioning",
  公開ブロック: "Block public",
  種類: "Type",
  ブラウザ: "Browser",
  スマホアプリ: "Mobile app",
  "IoT 機器": "IoT device",
  店舗の端末: "In-store terminal",
  接続先: "Endpoint",
  "HTTPS のみ": "HTTPS only",
  配信地域: "Regions",
  すべて: "All",
  "北米・欧州・アジア": "N. America, Europe, Asia",
  "北米・欧州": "N. America, Europe",
  認証: "Auth",
  なし: "None",
  向き: "Scheme",
  インターネット向け: "Internet-facing",
  内部: "Internal",
  台数: "Count",
  エンジン: "Engine",
  サイズ: "Size",
  "マルチ AZ": "Multi-AZ",
  可視性: "Visibility",
  スケジュール: "Schedule",
  間隔: "Interval",
  プライベート: "Private",
  パブリック: "Public",
  オン: "On",
  オフ: "Off",
  詳細: "Details",
  線の詳細: "Line details",
  表示: "Pin",
  項目: "Field",
  部品に表示: "Pin to the part",
  "{label}を部品に表示": "Pin {label} to the part",
  できること: "Access",
  "読む・書く": "Read and write",
  読むだけ: "Read only",
  書くだけ: "Write only",
  "この線に、選べる項目はありません。": "This line has no settings.",
  "{name} の穴": "Hole of {name}",
  "{name} の栓": "Peg of {name}",
  // 上の帯
  "元に戻す（⌘Z）": "Undo (⌘Z)",
  元に戻す: "Undo",
  "やり直す（⇧⌘Z）": "Redo (⇧⌘Z)",
  やり直す: "Redo",
  図を整える: "Tidy the diagram",
  ペン: "Pen",
  "ペン（なぞってつなぐ・囲んで箱にする・書きこむ）":
    "Pen (trace between parts to connect, circle parts to box them, or draw)",
  "ペンを置く（Esc）": "Put the pen down (Esc)",
  "部品から部品へなぞるとつながり、囲むと箱になります。書きこみは、消しゴムでなぞると消えます。":
    "Trace from one part to another to connect them, or circle parts to put them in a box. Rub drawings out with the eraser.",
  消しゴム: "Eraser",
  部品をさがす: "Search parts",
  合う部品がありません: "No matching parts",
  "消しゴムを置く（Esc）": "Put the eraser down (Esc)",
  "消しゴム（なぞった書きこみを消す）": "Eraser (rub out drawings)",
  "消しゴム（消す書きこみがありません）": "Eraser (no drawings to erase)",
  消しゴムで消す: "Erase with the eraser",
  消しゴムを置く: "Put the eraser down",
  書きこみをすべて消す: "Clear all drawings",
  "書きこみをすべて消しました（元に戻すで戻せます）。":
    "Cleared all drawings (undo brings them back).",
  "書きこみとして残しました。": "Kept as a drawing.",
  "別々の箱にある部品は、まとめて囲めません。":
    "Parts in different boxes can't be circled together.",
  "同じ箱の中の部品だけを囲んでください。": "Circle parts that are in the same box.",
  "もう VPC の中にあります。": "They are already in a VPC.",
  "もうサブネットの中にあります。": "They are already in a subnet.",
  "サブネットの箱ごと囲むと、VPC にできます。": "Circle the whole subnet box to make a VPC.",
  "もう整っています。": "Already tidy.",
  部品の一覧: "Parts list",
  部品の一覧を出す: "Show the parts list",
  部品の一覧を隠す: "Hide the parts list",
  コードの欄: "Code panel",
  コードの欄を出す: "Show the code panel",
  コードの欄を隠す: "Hide the code panel",
  音を出す: "Unmute",
  音を消す: "Mute",
  ライトモードにする: "Switch to light mode",
  ダークモードにする: "Switch to dark mode",
  // 生成結果
  部品: "Parts",
  権限: "Permissions",
  配線: "Wiring",
  コード: "Code",
  生成結果: "Generated output",
  コードの目次: "Code sections",
  コピーしました: "Copied",
  "月のリクエスト（回）": "Requests per month",
  "ためるデータ（GB）": "Stored data (GB)",
  "外へ送るデータ（GB／月）": "Data out (GB/month)",
  "月の利用者（人）": "Monthly users",
  "円でも見る：1 ドル": "Also in yen: $1 =",
  円: "yen",
  "約 {y}": "about {y}",
  "部品を押すと、その部品だけ想定の量を変えられます。":
    "Select a part to change the amounts assumed for it alone.",
  書きかえるリソース: "Resource to edit",
  この部品: "This part",
  "もっと詳しく調べる（Checkov）": "Check more deeply (Checkov)",
  "ここでは、図から分かる危険だけを見ています。保存したコードを Checkov（無料の検査ツール）にかけると、数百のルールで調べられます。":
    "This tab only shows risks that the diagram reveals. Run the saved code through Checkov, a free scanner, to check it against hundreds of rules.",
  新しい図: "New diagram",
  図のファイルを開く: "Open a diagram file",
  図をファイルに保存: "Save the diagram to a file",
  "図を diagram.json に保存しました": "Saved the diagram as diagram.json",
  図を開けませんでした: "Could not open the diagram",
  "{name} を開きました": "Opened {name}",
  感想を送る: "Send feedback",
  感想: "Feedback",
  "書いた文だけが届きます。図は送りません。返信はできません。":
    "Only the text you write is sent. Your diagram is not. We can't reply.",
  "使いにくかったところ、ほしい部品など": "What was hard to use, parts you want, anything",
  送信する: "Send",
  "感想を送りました。ありがとうございます": "Thanks, your feedback was sent",
  今日はこれ以上送れません: "You can't send more today",
  送れませんでした: "Could not send",
  見本の図が見つかりません: "There is no example with that name",
  全体を表示: "Fit to screen",
  ペンで描く: "Draw with the pen",
  ペンを置く: "Put the pen down",
  削除: "Delete",
  選んだものを削除: "Delete selected",
  この箱の中を整える: "Tidy inside this box",
  図全体を整える: "Tidy the whole diagram",
  線を外す: "Remove the line",
  "{name} を開きました（元に戻すで戻せます）": "Opened {name} (Undo brings the old one back)",
  "空の図か、見本から始めます。今の図は、元に戻すで戻せます。":
    "Start empty or from an example. Undo brings your current diagram back.",
  空の図: "Empty",
  部品のない図: "No parts yet",
  読めませんでした: "Could not load",
  "サーバーレス API": "Serverless API",
  静的サイト: "Static site",
  "3 層の Web アプリ": "Three-tier web app",
  "SNS と SQS のファンアウト": "SNS/SQS fan-out",
  ストリームの取りこみ: "Streaming ingest",
  "生成 AI のチャット": "Generative AI chat",
  "新しい図にしました（元に戻すで戻せます）":
    "Started a new diagram (Undo brings the old one back)",
  図のファイルではありません: "This is not a diagram file",
  新しい版で保存された図です: "This diagram was saved by a newer version",
  知らない部品が入っています: "It contains unknown parts",
  コピーできませんでした: "Copy failed",
  "{file} を保存しました": "Saved {file}",
  コードをコピー: "Copy the code",
  "{file} として保存": "Save as {file}",
  "部品を置くと、ここにコードが出ます。": "Place a part and its code appears here.",
  "線をつなぐと、ここに権限が出ます。": "Connect a line and its permissions appear here.",
  "{n} か所": "{n} here",
  "{n} 個のアクション": "{n} actions",
  "{n} 行": "{n} lines",
  補ったこと: "Adjusted",
  まだコードに出ないもの: "Not in the code yet",
  未対応: "Pending",
  "・": " · ",
  お知らせ: "Notices",
  下に置く: "Dock to bottom",
  右に置く: "Dock to right",
  生成結果を下に置く: "Dock generated output to the bottom",
  生成結果を右に置く: "Dock generated output to the right",
  大きさを変える: "Resize",
  危険: "Danger",
  注意: "Caution",
  チェック: "Checks",
  危険箇所: "Risks",
  "危険な組み方は見つかっていません。": "No risky setups found.",
  書かない: "Not set",
  すべての項目: "All properties",
  "{n} 件を設定": "{n} set",
  プロパティを探す: "Search properties",
  作り直し: "Replaces",
  "変えると、リソースが作り直しになります": "Changing this replaces the resource",
  "JSON として読めません": "Not valid JSON",
  料金: "Cost",
  "AWS の部品を置くと、ここに月額の目安が出ます。":
    "Place AWS parts to see a monthly estimate here.",
  置いておくだけでかかる: "Always on",
  使った分: "Pay per use",
  "／月（目安）": "/ month (estimate)",
  "固定 {a}・使った分 {b}": "Always on {a} · Per use {b}",
  "金額を出せない部品 {n} つ": "{n} parts without a price",
  地域: "Region",
  東京: "Tokyo",
  バージニア北部: "N. Virginia",
  使われ方: "Usage",
  "少ない（月 10 万リクエスト）": "Light (100K requests/month)",
  "ふつう（月 100 万リクエスト）": "Medium (1M requests/month)",
  "多い（月 1000 万リクエスト）": "Heavy (10M requests/month)",
  "オンデマンドの単価で、無料枠と税は引いていません。":
    "On-demand prices, before free tier and tax.",
  "価格表：{d}": "Price list: {d}",
  不明: "Unknown",
  畳む: "Collapse",
  開く: "Expand",
  生成結果を畳む: "Collapse generated output",
  生成結果を開く: "Expand generated output",
  読む: "read",
  書く: "write",
  送る: "send",
  受け取る: "receive",
  呼び出す: "invoke",
  変更を受け取る: "receive changes",
  // AI レビュー（Hozo Cloud）
  "AI レビュー": "AI review",
  "GitHub でログイン": "Sign in with GitHub",
  ログアウト: "Sign out",
  "{login}・今日あと {n} 回": "{login} · {n} left today",
  "図全体を AI に見てもらう": "Review the whole diagram with AI",
  "AI に直し方を聞く": "Ask AI how to fix",
  "図の中身（部品・線・項目の値・チェックの結果）を、Hozo Cloud を通して Anthropic の API に送ります。":
    "The diagram (parts, lines, field values and check results) is sent through Hozo Cloud to Anthropic's API.",
  同意して送る: "Agree and send",
  やめる: "Cancel",
  "AI が図を見ています。1 分ほどかかることがあります。":
    "AI is reviewing the diagram. This can take about a minute.",
  "AI が「{a}」の直し方を考えています。1 分ほどかかることがあります。":
    "AI is working out how to fix “{a}”. This can take about a minute.",
  "「{a}」について": "About “{a}”",
  "直す提案はありませんでした。": "No changes suggested.",
  適用: "Apply",
  見送る: "Skip",
  適用しました: "Applied",
  "適用できません：{reason}": "Cannot apply: {reason}",
  見送りました: "Skipped",
  戻す: "Show again",
  "「{a}」を適用しました。元に戻すで戻せます。": "Applied “{a}”. Undo to revert.",
  "図はもう、この形になっています。": "The diagram already looks like this.",
  "Hozo Cloud が図を読み取れませんでした。ページを読みこみなおしてから、もう一度試してください。":
    "Hozo Cloud could not read the diagram. Reload the page and try again.",
  "ログインの期限が切れました。もう一度ログインしてください。":
    "Your sign-in has expired. Sign in again.",
  "このアカウントは、まだベータの対象に入っていません。": "This account is not in the beta yet.",
  ベータに申しこむ: "Ask to join",
  "図が大きすぎて送れません（300KB まで）。部品を減らしてから試してください。":
    "The diagram is too large to send (300 KB max). Remove some parts and try again.",
  "今日の回数を使い切りました。日付が変わると、また使えます。":
    "Today's reviews are used up. They reset at the start of the next day.",
  "今日の回数を使い切りました。{at} から、また使えます。":
    "Today's reviews are used up. Available again from {at}.",
  "いまは使えません。しばらくしてから試してください。":
    "AI review is unavailable right now. Try again later.",
  "ログインできませんでした。もう一度試してください。": "Sign-in did not complete. Try again.",
  "AI の答えが得られませんでした。少し待ってから、もう一度試してください。":
    "No answer from the AI. Wait a moment and try again.",
  "答えが返ってきませんでした。少し待ってから、もう一度試してください。":
    "No answer came back. Wait a moment and try again.",
  "Hozo Cloud につながりませんでした。通信を確かめてから、もう一度試してください。":
    "Could not reach Hozo Cloud. Check your connection and try again.",
  "Hozo Cloud で問題が起きました。少し待ってから、もう一度試してください。":
    "Hozo Cloud had a problem. Wait a moment and try again.",
  // 提案の確かめ
  "操作の数が決まりの外です。": "The number of steps is out of range.",
  "「{id}」が図にありません。": "“{id}” is not in the diagram.",
  "「{a}」は箱ではありません。": "“{a}” is not a box.",
  "{a} に「{key}」という項目はありません。": "{a} has no field “{key}”.",
  "{label} に入れられない値です（{value}）。": "{value} is not a valid value for {label}.",
  "知らない権限です（{v}）。": "Unknown access: {v}.",
  "この線では、できることを選べません。": "This line has no access setting.",
  "同じ部品どうしはつなげません。": "A part cannot connect to itself.",
  "この線は、もうつながっています。": "This line is already connected.",
  "知らない部品です（{v}）。": "Unknown part: {v}.",
  "提案の中で、足す部品の印（{v}）が重なっています。":
    "The new part label {v} is used twice in this proposal.",
  "知らない操作が入っています（{v}）。": "Contains an unknown step: {v}.",
  // 提案の操作を言葉にする
  "「{v}」": "“{v}”",
  "「{a}」→「{b}」": "“{a}” → “{b}”",
  "「{a}」の {key} を {value} にする": "Set {key} of “{a}” to {value}",
  "{edge} の線を「{access}」にする": "Set the line {edge} to “{access}”",
  "{edge} の線を外す": "Remove the line {edge}",
  "「{a}」から「{b}」へ線をつなぐ（{access}）": "Connect “{a}” to “{b}” ({access})",
  "「{a}」から「{b}」へ線をつなぐ": "Connect “{a}” to “{b}”",
  "「{a}」を「{b}」の箱に入れる": "Put “{a}” in the “{b}” box",
  "「{a}」を箱の外に出す": "Take “{a}” out of its box",
  "「{b}」の中に {kind}「{a}」を足す": "Add {kind} “{a}” in “{b}”",
  "「{b}」の中に {kind} を足す": "Add {kind} in “{b}”",
  "{kind}「{a}」を足す": "Add {kind} “{a}”",
  "{kind} を足す": "Add {kind}",
};

const KEY = "lang";

function initial(): Lang {
  try {
    const saved = localStorage.getItem(KEY);
    if (saved === "ja" || saved === "en") return saved;
  } catch {
    // 保存できない環境では、ブラウザの言語に合わせる
  }
  return navigator.language.toLowerCase().startsWith("ja") ? "ja" : "en";
}

export const useLang = create<{ lang: Lang; setLang: (lang: Lang) => void }>((set) => ({
  lang: initial(),
  setLang: (lang) => {
    try {
      localStorage.setItem(KEY, lang);
    } catch {
      // 保存できなくても、切り替えはする
    }
    document.documentElement.lang = lang;
    set({ lang });
  },
}));
document.documentElement.lang = useLang.getState().lang;

/** いまの言葉で返す。{a} のような印は、vars の値で置きかえる。 */
/** 日本語と英語の両方の言い方。部品の検索で、どちらの言葉でも見つかるようにする。 */
export function bothOf(ja: string): string[] {
  return EN[ja] ? [ja, EN[ja]] : [ja];
}

export function t(ja: string, vars?: Record<string, string | number>): string {
  const text = useLang.getState().lang === "en" ? (EN[ja] ?? ja) : ja;
  return vars ? text.replace(/\{(\w+)\}/g, (m, k) => String(vars[k] ?? m)) : text;
}

/** 言葉が切り替わったら描き直す部品で使う。 */
export function useT(): typeof t {
  useLang((s) => s.lang);
  return t;
}
