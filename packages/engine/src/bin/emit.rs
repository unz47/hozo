//! 図の JSON を標準入力から読み、コードを標準出力に書く（形式は図の `format`。なければ CloudFormation）。
//! 生成物を cfn-lint などで検証するときに使う。

use std::io::Read;

fn main() {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .expect("標準入力を読めません");
    let graph: engine::model::Graph = serde_json::from_str(&input).expect("図の JSON を読めません");
    println!("{}", engine::generate(&graph).code);
}
