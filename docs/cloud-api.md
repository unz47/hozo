# Hozo Cloud とのやりとり（AI レビュー）

AI レビューは有料側（Hozo Cloud）の機能で、サーバーとプロンプトは非公開のリポジトリにある。このリポジトリにあるのは、つなぐ側（ログイン、送る、提案を見せる、適用する）と、この文書（やりとりの形）だけ。

- つなぐ先はビルドのときに `VITE_HOZO_CLOUD_URL` で渡す。なければ AI の機能は画面に出ない
- 図の中身は Hozo Cloud を通して Anthropic の API に送られる。最初に使うときに、そのことを画面で伝える

## ログイン（GitHub）

1. 画面が `GET {URL}/auth/github/start?return={いまのページの URL}` へ移る
   - `return` のオリジンは、サーバーが許したものだけ（`https://unz47.github.io`、`http://localhost:5173`、`http://localhost:4173` など）
2. GitHub で許可すると、サーバーが `{return}#hozo_token={トークン}` へ戻す
   - ログインできなかったとき（許可しなかった、など）は `{return}#hozo_error=login` へ戻す。画面は `#hozo_error=...` を消し、「ログインできませんでした」と出す
3. 画面はトークンを `localStorage` の `hozo-cloud-token` に置き、URL の `#hozo_token=...` を消す
4. 以後のリクエストは `Authorization: Bearer {トークン}` を付ける。トークンの期限は 30 日。401 が返ったら、トークンを消してログインからやりなおす

## `GET {URL}/me`

```json
{ "login": "octocat", "limitPerDay": 10, "remainingToday": 7 }
```

## `POST {URL}/pv`（デモが開かれた回数）

ログインはいらない。ページを開いたときに 1 回だけ、`navigator.sendBeacon` で送る（`Content-Type: text/plain`。プリフライトなし、答えは見ない）。本文は 1KB まで。

```json
{ "ref": "t.co", "src": "x", "lang": "ja" }
```

- `ref`：よそのサイトから来たときの、そのサイトのドメイン。直接開いた・サイトの中から来たときは `null`
- `src`：URL の `utm_source`。なければ `null`
- `lang`：画面の言語（`ja` か `en`）
- 答えはいつも 204（本文なし）。形がおかしければ 400、大きすぎれば 413
- 送らないとき：Do Not Track / Global Privacy Control を選んでいる、自動操作のブラウザ、などは画面の側で送らない（`shouldCount`）
- サーバーは、`https://` で始まる許したオリジン以外とボットは数えない。IP アドレスは残さず、その月だけの秘密の値と User-Agent を混ぜたハッシュにして、1 か月の中での人数だけを数える

## `POST {URL}/feedback`（感想）

ログインはいらない。上の帯の「感想を送る」から、書いた文だけを送る（`Content-Type: text/plain`。プリフライトなし）。本文は 8KB まで。

```json
{ "text": "ECS の見本もほしい", "lang": "ja" }
```

- `text`：書いた文。前後の空白を除いて 1〜1000 文字
- `lang`：画面の言語（`ja` か `en`）
- 置いたら 204。空・JSON でない・長すぎれば 400、本文が大きすぎれば 413、許したオリジン以外とボットは 403、送りすぎは 429（同じ人は 1 日 5 回、全員で 1 日 100 回。UTC で切りかわる）
- サーバーは、文と言語と時刻だけを 13 か月置いて消す。IP アドレスは置かない。送りすぎを数えるキーにだけ、`/pv` と同じその月のハッシュを使い、3 日で消す。文はログに出さない
- 図は送らない

## `POST {URL}/review`

`Content-Type: application/json`。本文は 300KB まで。

```json
{
  "version": 1,
  "lang": "ja",
  "catalog": { ... },
  "graph": {
    "nodes": [{ "id": "s3-1", "kind": "s3", "parent": null, "title": "画像", "props": { "name": "画像", "block": false } }],
    "edges": [{ "id": "e1", "source": "lambda-1", "target": "s3-1", "access": "both" }]
  },
  "findings": [
    { "rule": "s3-public-access", "level": "danger", "ids": ["s3-1"], "title": "...", "why": "...", "fix": "..." }
  ],
  "focus": "s3-public-access|s3-1"
}
```

- `lang`：`ja` か `en`。答えの言葉
- `catalog`：部品の種類ごとの項目と、つながる相手（`apps/web/src/cloud.ts` の `catalog()` が `parts.ts` から作る）。形は次のとおり

  ```json
  {
    "parts": {
      "lambda": {
        "label": "Lambda",
        "box": false,
        "fields": [
          { "key": "runtime", "label": "ランタイム", "type": "select", "options": ["nodejs22.x", "python3.13"], "init": "nodejs22.x" },
          { "key": "memory", "label": "メモリ", "type": "number", "unit": "MB", "init": "128" }
        ],
        "targets": ["dynamodb", "s3", "sqs"]
      }
    }
  }
  ```

  - `label` と `unit` は画面の言葉（`lang` に合わせる）。`unit` は単位のある項目だけに付く。どちらも省略できる。操作で指すときは `key` を使う
- `graph`：エンジンに渡すものと同じ形（`props` は、部品の項目の値。`cfn`・`cfnParts`・`usage` は入れない）
- `findings`：エンジンが出した危険箇所（ルールベース）
- `focus`：省略できる。特定の指摘（`{rule}|{先頭の id}`）について聞くとき

### 答え（200）

```json
{
  "summary": "公開されている S3 が 1 つあります。…",
  "proposals": [
    {
      "id": "p1",
      "title": "S3 の公開ブロックをオンにする",
      "why": "…",
      "level": "danger",
      "ops": [{ "op": "set_prop", "node": "s3-1", "key": "block", "value": true }]
    }
  ],
  "remainingToday": 6
}
```

`proposals` は 0〜8 件。1 つの提案の `ops` は 1〜20 件で、まとめて適用する（undo 1 回で戻る）。

### 操作（`ops` の要素）

| `op` | 項目 | 意味 |
|---|---|---|
| `set_prop` | `node`、`key`、`value`（文字列・数・真偽） | 部品の項目を変える。`key` は `catalog` にある項目だけ |
| `set_access` | `edge`、`access`（`read`・`write`・`both`） | 線の権限を変える |
| `remove_edge` | `edge` | 線を外す |
| `add_edge` | `source`、`target`、`access` | 線を足す。`catalog` の `targets` にある組み合わせだけ |
| `move_into` | `node`、`parent`（箱の id か `null`） | 部品を箱に入れる・出す |
| `add_node` | `ref`（`new-1` など）、`kind`、`title`（省略可）、`parent`（省略可）、`props`（省略可） | 部品を足す。同じ提案の後の操作から `ref` で指せる |

- 値の型は `catalog` の `type` に合わせる：`toggle` は真偽、`select` は `options` のどれか（日本語のままの値）、`number` は数か数字の文字列、`text` は文字列
- `access` が意味を持つのは、Lambda から DynamoDB・S3 への線だけ。ほかの線への `set_access` は通らず、`add_edge` の `access` は使われない
- `add_node` の `title` は、部品の名前（`name` の項目）になる
- サーバーは、存在しない id や `ref`、知らない `op` を含む提案を落として返す
- 画面も、適用する前に `catalog` と同じ決まり（項目・値・つながる相手・入れ子）で確かめ、通らない操作があれば、その提案は適用できないと表示する

### エラー

| 状態 | 本文 | 画面の動き |
|---|---|---|
| 400 | `{ "error": "bad_request" }` | 送った形がおかしい |
| 401 | `{ "error": "auth" }` | トークンを消して、ログインからやりなおす |
| 403 | `{ "error": "not_allowed" }` | ベータの対象ではない |
| 413 | `{ "error": "too_large" }` | 図が大きすぎる |
| 429 | `{ "error": "limit", "resetAt": "2026-12-10T00:00:00Z" }` | 今日の回数を使い切った（日付は UTC で切りかわる） |
| 429 | 本文なし、または `error` が `limit` でない | いまは使えない（サーバーを止めているときなど）。しばらくしてから試す |
| 502 | `{ "error": "ai" }` | AI の答えが得られなかった。少し待ってやりなおす |
