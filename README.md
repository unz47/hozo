# Hozo

**Infrastructure that clicks.** Build AWS infrastructure by snapping parts together like a puzzle,
and get CloudFormation, CDK (TypeScript) and Terraform out of it.

**Try it in the browser: https://unz47.github.io/hozo/** (nothing to install, no sign-in)

Or open a common architecture and change it:
[static site](https://unz47.github.io/hozo/?example=static-site) ·
[serverless API](https://unz47.github.io/hozo/?example=serverless-api) ·
[three-tier web app](https://unz47.github.io/hozo/?example=three-tier) ·
[SNS/SQS fan-out](https://unz47.github.io/hozo/?example=fan-out) ·
[streaming ingest](https://unz47.github.io/hozo/?example=stream) ·
[generative AI chat](https://unz47.github.io/hozo/?example=genai-chat)
(also under **New diagram** in the editor)

![Drawing a line from Lambda to DynamoDB: it snaps in, and the IAM policy and environment variable light up in the code panel. A line from S3 to DynamoDB is rejected with the reason and a fix.](docs/media/snap.gif)

![Tidying the diagram: parts spring into a left-to-right layout and the VPC and subnet boxes fit their contents.](docs/media/tidy.gif)

- **The diagram is the source.** Drop parts on the canvas, draw lines between them, and put them
  inside VPC and subnet boxes. IAM policies, event wiring and network rules follow from the lines.
- **Three outputs.** CloudFormation (YAML), CDK (TypeScript, L1 constructs) and Terraform (awscc
  provider, with the aws provider for a few resource types). Every push checks the output with
  cfn-lint, `cdk synth` and `terraform validate` on about 2,200 generated diagrams.
- **Risks show up as you build.** Public buckets, `0.0.0.0/0` and similar problems turn red right
  away, each with the reason and a way to fix it. For a deeper scan, the app shows how to run
  [Checkov](https://www.checkov.io/) on the exported code.
- **Rough monthly cost**, from the AWS public price list.
- 28 parts so far: Route 53, CloudFront, API Gateway, AppSync, ALB, Lambda, ECS, EC2,
  Step Functions, DynamoDB, S3, RDS, ElastiCache, OpenSearch, EFS, SQS, SNS, EventBridge, Kinesis,
  Data Firehose, SES, WAF, Cognito, Secrets Manager, Bedrock, VPC, subnet and NAT gateway, plus
  users, devices, outside services and notes. Press `/` to search them by name, Japanese or English.
- **Pen.** Trace from one part to another to connect them, circle parts to put them in a VPC and
  subnet, or just draw on the diagram. Rub drawings out with the eraser next to the pen. Drawings are
  saved with the diagram but never reach the code.
- **Tidy.** Right-click the canvas and pick Tidy the diagram (or right-click a box to tidy just its
  contents). Lays the diagram out left to right along the connections, fits VPCs and
  subnets to their contents, and springs every part into place. One undo puts it back.
- Japanese and English UI. Unlimited undo. Diagrams are saved in your browser or as files.

Hozo only writes code. It never deploys anything and never talks to your AWS account. Review the
generated code before you deploy it yourself.

## Privacy

The demo at unz47.github.io/hozo counts visits on its own server, with no cookies and no
third-party analytics. When the page opens it sends one request with the referring site's domain,
the `utm_source` from the URL and the UI language. The server adds mobile or desktop and a
visitor hash made from a secret that changes every month, your IP address and your browser's
User-Agent. The IP address itself is not stored, and the hash cannot be followed from one month
to the next (months are counted in UTC). Records are deleted after 13 months. Nothing is sent if
your browser has Do Not Track or Global Privacy Control turned on, from automated browsers, or
from pages not served over https, and builds without `VITE_HOZO_CLOUD_URL` (including local
ones) send nothing. To count a tab only once, the page keeps a one-line flag in that tab's
`sessionStorage`; it is not an ID and goes away when the tab is closed. Your diagrams never leave your browser unless you use the AI review.

If you use **Send feedback**, the text you write and the UI language are sent and kept for 13 months, then deleted. Only the maintainer reads it. The IP address is not stored with it; to stop flooding, the same monthly visitor hash is used as a counter for 3 days.

## Status

Early. The editor works end to end, but the generated code and the saved diagram format may
still change.

## Run it locally

You need Rust (stable) with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` 0.2.130,
Node.js 24 and pnpm 10.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cd apps/web
pnpm install
pnpm dev      # builds the engine to WASM, then starts Vite
```

Other commands in `apps/web`: `pnpm check` (Biome), `pnpm build`, `pnpm measure` (frame rate and
behaviour checks in headless Chrome).

The engine has its own tests: `cd packages/engine && cargo test`. The checks against cfn-lint,
CDK and Terraform are heavy and run in CI (`.github/workflows/ci.yml`); see
`packages/engine/tests/support/formats.rs` to run them yourself.

## Layout

| Path | What it is |
|---|---|
| `apps/web/` | The editor: TypeScript, React, [React Flow](https://reactflow.dev), Vite |
| `packages/engine/` | Diagram → code, risk checks and cost estimate, in Rust. Runs in the browser as WASM |
| `docs/decisions.md` | Design decisions and the options we turned down (Japanese) |
| `AGENTS.md` | The spec, written for the people and coding agents working on it (Japanese) |

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

The AWS Architecture Icons in `apps/web/src/aws-icons/` belong to Amazon Web Services and are not
covered by the Apache License; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This project
is not affiliated with, sponsored or endorsed by Amazon Web Services.
