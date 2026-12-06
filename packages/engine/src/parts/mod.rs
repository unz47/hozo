//! 部品ごとの決まり。1 つの部品が 1 つのファイル。
//!
//! 部品を足すときは、その部品のファイルだけを書く。ここ（登録）は 29 種ぶん書いてあるので、触らなくてよい。

pub mod alb;
pub mod apigw;
pub mod apprunner;
pub mod appsync;
pub mod bedrock;
pub mod cloudfront;
pub mod cognito;
pub mod dynamodb;
pub mod ec2;
pub mod ecs;
pub mod efs;
pub mod elasticache;
pub mod eventbridge;
pub mod firehose;
pub mod kinesis;
pub mod lambda;
pub mod natgw;
pub mod opensearch;
pub mod rds;
pub mod route53;
pub mod s3;
pub mod secrets;
pub mod ses;
pub mod sns;
pub mod sqs;
pub mod stepfunctions;
pub mod subnet;
pub mod vpc;
pub mod waf;

use crate::model::Node;
use crate::wire::{Ctx, Out, Wire};

/// 部品のファイルが実装するもの。書いていないところは「何もしない」になる。
pub trait Part: Sync {
    /// 論理 ID の接頭辞（例：`Function` → `Function1`）。`None` のあいだは「まだコードに出ない部品」として扱う。
    fn prefix(&self) -> Option<&'static str> {
        None
    }

    /// 主なリソース（論理 ID が `cx.lid` のもの）がテンプレートに出るか。
    /// 条件がそろうまで出ない部品（配信先のない Firehose など）は、ここで `false` を返す。
    /// 出ない部品を target にする線は、どのファイルにも届かない（`build` が飛ばす）。
    /// 出ない部品が source の線は、その部品の `outgoing` に届くので、そこで自分で確かめる。
    /// 理由のお知らせは、出ない側の部品が `emit` で出す。
    ///
    /// 線を回す前に呼ばれるので、図（`cx.edges` など）だけを見て決める。`cx.facts` は、まだ空。
    fn emits(&self, _cx: &Ctx, _n: &Node) -> bool {
        true
    }

    /// 部品が出すリソース。パラメータとお知らせもここで出す。
    ///
    /// 何を待つかを調べるために、試しに呼ぶことがある。同じ入力には、同じものを出すこと。
    fn emit(&self, _cx: &Ctx, _n: &Node, _out: &mut Out) {}

    /// 出ていく線（自分が source）。source が「処理の部品」でないときに呼ばれる。
    fn outgoing(&self, _cx: &Ctx, _w: &Wire, _out: &mut Out) {}

    /// 入ってくる線（自分が target）。source が「処理の部品」のときに呼ばれる。
    fn incoming(&self, _cx: &Ctx, _w: &Wire, _out: &mut Out) {}
}

/// 部品の種類から、その決まりを引く。コードにならないもの（ユーザー、メモなど）は `None`。
pub fn of(kind: &str) -> Option<&'static dyn Part> {
    Some(match kind {
        "lambda" => &lambda::Def,
        "dynamodb" => &dynamodb::Def,
        "s3" => &s3::Def,
        "sqs" => &sqs::Def,
        "sns" => &sns::Def,
        "eventbridge" => &eventbridge::Def,
        "apigw" => &apigw::Def,
        "cognito" => &cognito::Def,
        "stepfunctions" => &stepfunctions::Def,
        "bedrock" => &bedrock::Def,
        "kinesis" => &kinesis::Def,
        "firehose" => &firehose::Def,
        "cloudfront" => &cloudfront::Def,
        "route53" => &route53::Def,
        "waf" => &waf::Def,
        "appsync" => &appsync::Def,
        "secrets" => &secrets::Def,
        "ses" => &ses::Def,
        "apprunner" => &apprunner::Def,
        "vpc" => &vpc::Def,
        "subnet" => &subnet::Def,
        "natgw" => &natgw::Def,
        "rds" => &rds::Def,
        "ecs" => &ecs::Def,
        "ec2" => &ec2::Def,
        "elasticache" => &elasticache::Def,
        "opensearch" => &opensearch::Def,
        "efs" => &efs::Def,
        "alb" => &alb::Def,
        _ => return None,
    })
}
