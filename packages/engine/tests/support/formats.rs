//! CDK と Terraform の出力を、本物の道具で確かめる（`combos.rs` の、遅いテストから使う）。
//!
//! - CDK：tsc で型を確かめ、CDK で合成し、できたテンプレートが CloudFormation の出力と同じ中身かを比べる
//! - Terraform：`terraform validate` に通す
//!
//! 道具の場所は、環境変数で渡す（リポジトリの依存には入れていない）。
//!
//! - `HOZO_CDK_DIR`：`aws-cdk-lib`・`constructs`・`typescript` を `npm install` したフォルダ
//! - `HOZO_TF_DIR`：`awscc`（`~> 1.0`）と `aws`（`~> 6.0`）を `terraform init` したフォルダ
//!   （`.terraform/providers` と `.terraform.lock.hcl` があるところ。プロバイダはここから取り、ネットにはつながない）
//!
//! どちらも図ごとに道具を起動すると遅い（CDK は aws-cdk-lib、Terraform は awscc のスキーマの読みこみが重い）ので、
//! 組にまとめて流す。CI（`.github/workflows/ci.yml`）で、push のたびにすべての図を流している。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use engine::build::Built;
use engine::ir::Val;
use engine::model::Graph;
use serde_json::{Map, Value, json};

fn parse(g: &Value) -> Graph {
    serde_json::from_value(g.clone()).unwrap()
}

fn with_format(g: &Value, format: &str) -> Graph {
    let mut g = g.clone();
    g["format"] = json!(format);
    parse(&g)
}

fn tool_dir(var: &str) -> PathBuf {
    let dir = std::env::var(var)
        .unwrap_or_else(|_| panic!("環境変数 {var} に、道具のフォルダを入れてください"));
    PathBuf::from(dir)
}

fn fresh(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
}

/// 仕事を、いくつかのスレッドで分けて流す。失敗したものの説明を返す。
fn parallel<T: Sync>(items: &[T], run: impl Fn(&T) -> Option<String> + Sync) -> Vec<String> {
    let bad = Mutex::new(Vec::new());
    let next = Mutex::new(0usize);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        let i = *n;
                        *n += 1;
                        i
                    };
                    let Some(item) = items.get(i) else { break };
                    if let Some(problem) = run(item) {
                        bad.lock().unwrap().push(problem);
                    }
                }
            });
        }
    });
    let mut bad = bad.into_inner().unwrap();
    bad.sort();
    bad
}

// ── CloudFormation の JSON（比べるときの正解） ──

fn cfn_value(v: &Val) -> Value {
    match v {
        Val::Str(t) | Val::Text(t) => json!(t),
        Val::Num(n) => json!(n),
        Val::Bool(b) => json!(b),
        Val::List(items) => Value::Array(items.iter().map(cfn_value).collect()),
        Val::Map(entries) => Value::Object(
            entries
                .iter()
                .map(|(k, v)| (k.clone(), cfn_value(v)))
                .collect(),
        ),
        Val::Ref(id) => json!({"Ref": id}),
        Val::GetAtt(id, name) => json!({"Fn::GetAtt": [id, name]}),
        Val::Sub(t) => json!({"Fn::Sub": t}),
        Val::Zone(i) => json!({"Fn::Select": [i, {"Fn::GetAZs": ""}]}),
        Val::Owned(_, inner) => cfn_value(inner),
    }
}

fn expected(built: &Built) -> Value {
    let mut resources = Map::new();
    for r in &built.resources {
        let mut o = Map::new();
        o.insert("Type".into(), json!(r.typ));
        o.insert("Properties".into(), cfn_value(&r.props));
        if !r.depends_on.is_empty() {
            o.insert("DependsOn".into(), json!(r.depends_on));
        }
        if let Some(p) = r.deletion_policy {
            o.insert("DeletionPolicy".into(), json!(p));
        }
        if let Some(p) = r.update_replace_policy {
            o.insert("UpdateReplacePolicy".into(), json!(p));
        }
        resources.insert(r.id.clone(), Value::Object(o));
    }
    let params: Map<String, Value> = built
        .params
        .iter()
        .map(|(k, v)| (k.clone(), cfn_value(v)))
        .collect();
    json!({"Resources": resources, "Parameters": params})
}

/// 文字列をつなぐもの（`Fn::Sub`・`Fn::Join`）を、部品の並びにする。
fn pieces(v: &Value) -> Option<Vec<Value>> {
    let o = v.as_object()?;
    if o.len() != 1 {
        return None;
    }
    if let Some(Value::String(t)) = o.get("Fn::Sub") {
        let mut out = Vec::new();
        let mut rest = t.as_str();
        while let Some(start) = rest.find("${") {
            out.push(json!(rest[..start]));
            let after = &rest[start + 2..];
            let end = after.find('}')?;
            let name = &after[..end];
            out.push(match name.split_once('.') {
                Some((id, att)) => json!({"Fn::GetAtt": [id, att]}),
                None => json!({"Ref": name}),
            });
            rest = &after[end + 1..];
        }
        out.push(json!(rest));
        return Some(out);
    }
    if let Some(Value::Array(j)) = o.get("Fn::Join")
        && j.first() == Some(&json!(""))
    {
        let mut out = Vec::new();
        for p in j.get(1)?.as_array()? {
            match norm(p) {
                Value::Object(m) if m.contains_key("@join") => {
                    out.extend(m["@join"].as_array().unwrap().iter().cloned())
                }
                other => out.push(other),
            }
        }
        return Some(out);
    }
    None
}

/// 同じ意味の書き方を、1 つにそろえる。
fn norm(v: &Value) -> Value {
    if let Some(parts) = pieces(v) {
        let mut out: Vec<Value> = Vec::new();
        for p in parts {
            let p = if p.is_string() { p } else { norm(&p) };
            match (&p, out.last_mut()) {
                (Value::String(s), _) if s.is_empty() => {}
                (Value::String(s), Some(Value::String(last))) => last.push_str(s),
                _ => out.push(p),
            }
        }
        return match out.as_slice() {
            [Value::String(s)] => json!(s),
            [] => json!(""),
            _ => json!({"@join": out}),
        };
    }
    match v {
        Value::Object(o) => {
            if let Some(Value::String(t)) = o.get("Fn::GetAtt")
                && let Some((id, att)) = t.split_once('.')
            {
                return json!({"Fn::GetAtt": [id, att]});
            }
            let mut m = Map::new();
            for (k, x) in o {
                let mut x = norm(x);
                // CDK はタグをキーの順に並べかえる
                if k == "Tags"
                    && let Value::Array(items) = &mut x
                {
                    items.sort_by_key(|t| t["Key"].to_string());
                }
                if k == "DependsOn"
                    && let Value::Array(items) = &mut x
                {
                    items.sort_by_key(|t| t.to_string());
                }
                m.insert(k.clone(), x);
            }
            if m.get("Properties") == Some(&json!({})) {
                m.remove("Properties");
            }
            Value::Object(m)
        }
        Value::Array(items) => Value::Array(items.iter().map(norm).collect()),
        Value::Bool(b) => json!(b.to_string()),
        Value::Number(n) => json!(n.to_string()),
        other => other.clone(),
    }
}

/// 最初に違うところ。
fn diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => diff(p, q, &format!("{path}.{k}")),
                (p, _) => Some(format!(
                    "{path}.{k}：{} にしかない",
                    if p.is_some() { "CloudFormation" } else { "CDK" }
                )),
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (p, q))| diff(p, q, &format!("{path}[{i}]"))),
        _ if a == b => None,
        _ => Some(format!("{path}：{a} と {b}")),
    }
}

/// CDK で合成したテンプレートを、比べられる形にする（CDK が足すものを外す）。
fn synthesized(t: &Value) -> Value {
    let mut resources = Map::new();
    for (k, r) in t["Resources"].as_object().cloned().unwrap_or_default() {
        if r["Type"] == "AWS::CDK::Metadata" {
            continue;
        }
        let mut r = r.as_object().cloned().unwrap_or_default();
        r.remove("Metadata");
        resources.insert(k, Value::Object(r));
    }
    let mut params = t["Parameters"].as_object().cloned().unwrap_or_default();
    params.remove("BootstrapVersion");
    json!({"Resources": resources, "Parameters": params})
}

/// 図の名前を、使えるスレッドの数の組に分ける。
fn chunks(names: &[String]) -> Vec<Vec<String>> {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let size = names.len().div_ceil(n).max(1);
    names.chunks(size).map(<[String]>::to_vec).collect()
}

/// 引数の図を順に読みこむ。読みこむ直前に CDK_OUTDIR を変えるので、図ごとに別のフォルダへ合成される。
const SYNTH: &str = r#"for (const name of process.argv.slice(2)) {
  process.env.CDK_OUTDIR = new URL(`./out/${name}`, import.meta.url).pathname;
  await import(`./src/${name}.ts`);
}
"#;

/// CDK に書き出し、型を確かめ、合成して、CloudFormation の出力と比べる。違いの説明を返す。
pub fn cdk(root: &Path, graphs: &[(String, Value)]) -> Vec<String> {
    let tools = tool_dir("HOZO_CDK_DIR");
    fresh(root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    let mut names = Vec::new();
    for (name, g) in graphs {
        std::fs::write(root.join(format!("{name}.json")), g.to_string()).unwrap();
        let out = engine::generate(&with_format(g, "cdk"));
        if out.code.is_empty() {
            continue;
        }
        std::fs::write(
            root.join(format!("src/{name}.ts")),
            format!("{}\n", out.code),
        )
        .unwrap();
        names.push(name.clone());
    }
    std::fs::write(
        root.join("package.json"),
        r#"{"private":true,"type":"module"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","strict":true,"noEmit":true,"skipLibCheck":true,"types":[]},"include":["src/*.ts"]}"#,
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(tools.join("node_modules"), root.join("node_modules")).unwrap();

    let mut bad = Vec::new();
    let tsc = Command::new(tools.join("node_modules/.bin/tsc"))
        .arg("-p")
        .arg(root)
        .output()
        .expect("tsc を実行できません");
    let text = String::from_utf8_lossy(&tsc.stdout);
    for line in text.lines().filter(|l| l.contains("error TS")).take(20) {
        bad.push(format!("tsc：{line}"));
    }
    if !bad.is_empty() {
        return bad;
    }

    // aws-cdk-lib を読みこむのに時間がかかるので、node は組ごとに 1 回だけ起動し、図をまとめて合成する。
    // 図の `new cdk.App()` は、作られたときの CDK_OUTDIR を覚え、node が終わるときに合成する
    std::fs::write(root.join("synth.mjs"), SYNTH).unwrap();
    let groups: Vec<Vec<String>> = chunks(&names);
    parallel(&groups, |group| {
        let _ = Command::new("node")
            .arg("--no-warnings")
            .arg(root.join("synth.mjs"))
            .args(group)
            .current_dir(root)
            .output();
        None
    });

    let synth = parallel(&names, |name| {
        let out = root.join("out").join(name);
        let template = out.join("AppStack.template.json");
        if !template.exists() {
            // まとめて合成できなかった（どれかが失敗すると、同じ組の残りも出ない）。1 つずつ流して理由を見る
            let _ = std::fs::remove_dir_all(&out);
            let run = Command::new("node")
                .arg("--no-warnings")
                .arg(root.join(format!("src/{name}.ts")))
                .env("CDK_OUTDIR", &out)
                .current_dir(root)
                .output()
                .ok()?;
            if !run.status.success() {
                return Some(format!(
                    "{name}：合成できない {}",
                    String::from_utf8_lossy(&run.stderr)
                        .lines()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" / ")
                ));
            }
        }
        let text = std::fs::read_to_string(&template).ok()?;
        let got = synthesized(&serde_json::from_str(&text).ok()?);
        let graph = graphs.iter().find(|(n, _)| n == name)?;
        let want = expected(&engine::build::build(&parse(&graph.1)));
        diff(&norm(&want), &norm(&got), "").map(|d| format!("{name}：{d}"))
    });
    eprintln!(
        "CDK：{} 個を合成して比べた。違い {} 個",
        names.len(),
        synth.len()
    );
    synth
}

/// 検証が働いているかを確かめるための、わざと間違えたモジュールの名前。
const CANARY: &str = "canary";

/// provider の設定（`provider "…" {` から、行頭の `}` まで）を外す。
fn without_providers(code: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for line in code.lines() {
        if line.starts_with("provider \"") {
            inside = true;
        } else if inside {
            inside = line != "}";
        } else {
            out.push(line);
        }
    }
    out.join("\n")
}

/// 初期値のない変数の名前。
fn without_default(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<(String, bool)> = None;
    for line in code.lines() {
        if let Some(rest) = line.strip_prefix("variable \"") {
            let name = rest.split('"').next().unwrap_or("").to_string();
            current = Some((name, false));
        } else if line == "}" {
            if let Some((name, false)) = current.take() {
                out.push(name);
            }
        } else if let Some((_, has)) = &mut current
            && line.trim_start().starts_with("default ")
        {
            *has = true;
        }
    }
    out
}

/// Terraform に書き出し、`terraform validate` に通す。通らなかったものの説明を返す。
pub fn terraform(root: &Path, graphs: &[(String, Value)]) -> Vec<String> {
    let tools = tool_dir("HOZO_TF_DIR");
    let lock = tools.join(".terraform.lock.hcl");
    fresh(root);
    let mut names = Vec::new();
    let mut required: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut whole: Option<(String, String)> = None;
    for (name, g) in graphs {
        let out = engine::generate(&with_format(g, "terraform"));
        if out.code.is_empty() {
            continue;
        }
        let dir = root.join("graphs").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(root.join(format!("{name}.json")), g.to_string()).unwrap();
        // まとめて確かめるときは provider の設定を外す（設定ごとにプロバイダが別に起動し、メモリが足りなくなる）
        std::fs::write(
            dir.join("main.tf"),
            format!("{}\n", without_providers(&out.code)),
        )
        .unwrap();
        required.insert(name.clone(), without_default(&out.code));
        if whole.is_none() {
            whole = Some((name.clone(), out.code.clone()));
        }
        names.push(name.clone());
    }

    // `terraform validate` は起動のたびにプロバイダのスキーマ（awscc は大きい）を読みこむ。
    // 図をモジュールにして、組ごとに 1 つのルートから呼び、1 回の validate でまとめて確かめる
    // わざと間違えたモジュールを 1 つ混ぜる。これが指摘されなければ、検証が働いていない
    let canary = root.join("graphs").join(CANARY);
    std::fs::create_dir_all(&canary).unwrap();
    std::fs::write(
        canary.join("main.tf"),
        "resource \"awscc_s3_bucket\" \"x\" {\n  no_such_argument = 1\n}\n",
    )
    .unwrap();
    required.insert(CANARY.into(), Vec::new());
    let mut with_canary = names.clone();
    with_canary.insert(0, CANARY.into());

    // （フォルダ名、main.tf、どの図か分からない指摘を誰のものにするか）
    let mut groups: Vec<(String, String, String)> = Vec::new();
    for (i, group) in chunks(&with_canary).into_iter().enumerate() {
        let mut main = String::new();
        for (j, name) in group.iter().enumerate() {
            main += &format!("module \"m{j}\" {{\n  source = \"../graphs/{name}\"\n");
            // 初期値のない変数は、値なし（null）で渡す。validate は値を評価しない
            for var in &required[name] {
                main += &format!("  {var} = null\n");
            }
            main += "}\n";
        }
        groups.push((format!("root{i}"), main, format!("root{i}")));
    }
    // 外した provider の設定は、最初の図だけ、元の形のまま確かめる
    if let Some((name, code)) = &whole {
        groups.push(("whole".into(), format!("{code}\n"), name.clone()));
    }
    let bad = parallel(&groups, |(i, main, fallback)| {
        let dir = root.join(i);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tf"), main).unwrap();
        std::fs::copy(&lock, dir.join(".terraform.lock.hcl")).unwrap();
        let init = Command::new("terraform")
            .args(["init", "-input=false", "-backend=false", "-no-color"])
            .arg(format!(
                "-plugin-dir={}",
                tools.join(".terraform/providers").display()
            ))
            .current_dir(&dir)
            .output()
            .ok()?;
        if !init.status.success() {
            return Some(format!(
                "{i}：init できない {}",
                String::from_utf8_lossy(&init.stderr)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" / ")
            ));
        }
        let run = Command::new("terraform")
            .args(["validate", "-json", "-no-color"])
            .current_dir(&dir)
            .output()
            .ok()?;
        let report: Value = serde_json::from_slice(&run.stdout).unwrap_or_default();
        if report["valid"] == json!(true) {
            return None;
        }
        // 指摘を、図ごとにまとめる（ファイル名 `../graphs/<図>/main.tf` から図を引く）
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in report["diagnostics"].as_array().into_iter().flatten() {
            if d["severity"] != "error" {
                continue;
            }
            let file = d["range"]["filename"].as_str().unwrap_or("");
            let name = file
                .split('/')
                .skip_while(|s| *s != "graphs")
                .nth(1)
                .unwrap_or(fallback)
                .to_string();
            let line = d["range"]["start"]["line"].as_i64().unwrap_or(0);
            found.entry(name).or_default().push(format!(
                "{} {} (main.tf:{line})",
                d["summary"].as_str().unwrap_or(""),
                d["detail"]
                    .as_str()
                    .unwrap_or("")
                    .lines()
                    .next()
                    .unwrap_or("")
            ));
        }
        if found.is_empty() {
            return Some(format!(
                "{i}：validate できない {}",
                String::from_utf8_lossy(&run.stderr).trim()
            ));
        }
        Some(
            found
                .into_iter()
                .map(|(name, errs)| format!("{name}：{}", errs.join(" / ")))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    });
    let mut bad: Vec<String> = bad
        .iter()
        .flat_map(|b| b.lines().map(str::to_string))
        .collect();
    let caught = bad.iter().any(|b| b.starts_with(&format!("{CANARY}：")));
    bad.retain(|b| !b.starts_with(&format!("{CANARY}：")));
    if !caught {
        bad.push("わざと間違えたモジュールが指摘されない（検証が働いていない）".into());
    }
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for b in &bad {
        let key = b
            .split_once('：')
            .map_or(b.as_str(), |(_, t)| t)
            .chars()
            .take(80)
            .collect();
        *kinds.entry(key).or_default() += 1;
    }
    eprintln!(
        "Terraform：{} 個を validate。通らない {} 個 {kinds:#?}",
        names.len(),
        bad.len()
    );
    bad
}
