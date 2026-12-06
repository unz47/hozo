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
export function t(ja: string, vars?: Record<string, string | number>): string {
  const text = useLang.getState().lang === "en" ? (EN[ja] ?? ja) : ja;
  return vars ? text.replace(/\{(\w+)\}/g, (m, k) => String(vars[k] ?? m)) : text;
}

/** 言葉が切り替わったら描き直す部品で使う。 */
export function useT(): typeof t {
  useLang((s) => s.lang);
  return t;
}
