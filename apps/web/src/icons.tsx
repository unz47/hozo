// 線のアイコン。依存を増やさないよう、SVG をここに直接書いている。
// 操作のアイコン（戻す・やり直す・音・太陽・月・ペン・消しゴム・虫めがね）と雲は Lucide の形をもとにしている。
// Lucide: ISC License, Copyright (c) Lucide Contributors. https://lucide.dev/license
// 部品のアイコンは AWS 公式（AWS Architecture Icons）。加工せず、画像としてそのまま表示する。
// 扱いの決まりは aws-icons/NOTICE.md にある。

import type { ReactNode } from "react";
import apigwIcon from "./aws-icons/Arch_Amazon-API-Gateway_48.svg";
import bedrockIcon from "./aws-icons/Arch_Amazon-Bedrock_48.svg";
import cloudfrontIcon from "./aws-icons/Arch_Amazon-CloudFront_48.svg";
import cognitoIcon from "./aws-icons/Arch_Amazon-Cognito_48.svg";
import firehoseIcon from "./aws-icons/Arch_Amazon-Data-Firehose_48.svg";
import dynamodbIcon from "./aws-icons/Arch_Amazon-DynamoDB_48.svg";
import ec2Icon from "./aws-icons/Arch_Amazon-EC2_48.svg";
import efsIcon from "./aws-icons/Arch_Amazon-EFS_48.svg";
import elasticacheIcon from "./aws-icons/Arch_Amazon-ElastiCache_48.svg";
import ecsIcon from "./aws-icons/Arch_Amazon-Elastic-Container-Service_48.svg";
import eventbridgeIcon from "./aws-icons/Arch_Amazon-EventBridge_48.svg";
import kinesisIcon from "./aws-icons/Arch_Amazon-Kinesis-Data-Streams_48.svg";
import opensearchIcon from "./aws-icons/Arch_Amazon-OpenSearch-Service_48.svg";
import rdsIcon from "./aws-icons/Arch_Amazon-RDS_48.svg";
import route53Icon from "./aws-icons/Arch_Amazon-Route-53_48.svg";
import sesIcon from "./aws-icons/Arch_Amazon-Simple-Email-Service_48.svg";
import snsIcon from "./aws-icons/Arch_Amazon-Simple-Notification-Service_48.svg";
import sqsIcon from "./aws-icons/Arch_Amazon-Simple-Queue-Service_48.svg";
import s3Icon from "./aws-icons/Arch_Amazon-Simple-Storage-Service_48.svg";
import apprunnerIcon from "./aws-icons/Arch_AWS-App-Runner_48.svg";
import appsyncIcon from "./aws-icons/Arch_AWS-AppSync_48.svg";
import lambdaIcon from "./aws-icons/Arch_AWS-Lambda_48.svg";
import secretsIcon from "./aws-icons/Arch_AWS-Secrets-Manager_48.svg";
import stepfunctionsIcon from "./aws-icons/Arch_AWS-Step-Functions_48.svg";
import wafIcon from "./aws-icons/Arch_AWS-WAF_48.svg";
import albIcon from "./aws-icons/Arch_Elastic-Load-Balancing_48.svg";
import privateSubnetIcon from "./aws-icons/Private-subnet_32.svg";
import publicSubnetIcon from "./aws-icons/Public-subnet_32.svg";
import natgwIcon from "./aws-icons/Res_Amazon-VPC_NAT-Gateway_48.svg";
import vpcIcon from "./aws-icons/Virtual-private-cloud-VPC_32.svg";
import type { PartData, PartKind } from "./parts";

function Svg({ size = 18, children }: { size?: number; children: ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export const UndoIcon = () => (
  <Svg>
    <path d="M9 14 4 9l5-5" />
    <path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11" />
  </Svg>
);
export const RedoIcon = () => (
  <Svg>
    <path d="m15 14 5-5-5-5" />
    <path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13" />
  </Svg>
);
export const TidyIcon = () => (
  <Svg>
    <rect x="3" y="9" width="6" height="6" rx="1.5" />
    <rect x="15" y="4" width="6" height="6" rx="1.5" />
    <rect x="15" y="14" width="6" height="6" rx="1.5" />
    <path d="M9 12h3M12 7v10M12 7h3M12 17h3" />
  </Svg>
);
/** ペン（Lucide の pen-line） */
export const PenIcon = () => (
  <Svg>
    <path d="M13 21h8" />
    <path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z" />
  </Svg>
);
export const SearchIcon = () => (
  <Svg>
    <path d="m21 21-4.34-4.34" />
    <circle cx="11" cy="11" r="8" />
  </Svg>
);
export const EraserIcon = () => (
  <Svg>
    <path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21" />
    <path d="M22 21H7" />
    <path d="m5 11 9 9" />
  </Svg>
);
/** 左右のパネルを出す・隠す。出ているときは、パネルの側を塗る */
/** パネルの出し入れ。出ているときは、その側を塗る。 */
export const PanelIcon = ({
  side,
  shown,
}: {
  side: "left" | "right" | "bottom";
  shown: boolean;
}) => {
  const line = { left: "M9 4v16", right: "M15 4v16", bottom: "M3 14h18" }[side];
  const fill = {
    left: { x: 3, y: 4, width: 6, height: 16 },
    right: { x: 15, y: 4, width: 6, height: 16 },
    bottom: { x: 3, y: 14, width: 18, height: 6 },
  }[side];
  return (
    <Svg>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d={line} />
      {shown && <rect {...fill} rx="2" fill="currentColor" fillOpacity="0.35" stroke="none" />}
    </Svg>
  );
};
export const SoundOnIcon = () => (
  <Svg>
    <path d="M11 5 6 9H2v6h4l5 4z" />
    <path d="M15.5 8.5a5 5 0 0 1 0 7" />
    <path d="M19 5a10 10 0 0 1 0 14" />
  </Svg>
);
export const SoundOffIcon = () => (
  <Svg>
    <path d="M11 5 6 9H2v6h4l5 4z" />
    <path d="m22 9-6 6" />
    <path d="m16 9 6 6" />
  </Svg>
);
export const SunIcon = () => (
  <Svg>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M6.3 17.7l-1.4 1.4M19.1 4.9l-1.4 1.4" />
  </Svg>
);
export const FeedbackIcon = () => (
  <Svg>
    <path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" />
  </Svg>
);
export const MoonIcon = () => (
  <Svg>
    <path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9z" />
  </Svg>
);

export const ChevronIcon = ({ open }: { open: boolean }) => (
  <Svg size={14}>{open ? <path d="m6 9 6 6 6-6" /> : <path d="m9 6 6 6-6 6" />}</Svg>
);

/** 写す（Lucide の copy の形）。写したあとは、チェックの形にする。 */
export const CopyIcon = ({ done }: { done?: boolean }) => (
  <Svg size={14}>
    {done ? (
      <path d="M20 6 9 17l-5-5" />
    ) : (
      <>
        <rect x="8" y="8" width="14" height="14" rx="2" />
        <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
      </>
    )}
  </Svg>
);

/** ファイルに保存する（Lucide の download の形）。 */
export const DownloadIcon = () => (
  <Svg size={14}>
    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
    <path d="m7 10 5 5 5-5" />
    <path d="M12 15V3" />
  </Svg>
);

/** 新しい図（Lucide の file-plus の形）。 */
export const NewIcon = () => (
  <Svg size={14}>
    <path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
    <path d="M14 2v4a2 2 0 0 0 2 2h4" />
    <path d="M9 15h6" />
    <path d="M12 18v-6" />
  </Svg>
);

/** ファイルを開く（Lucide の folder-open の形）。 */
export const OpenIcon = () => (
  <Svg size={14}>
    <path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2" />
  </Svg>
);

/** 生成結果を置く場所（下・右）の目印。 */
export const SideIcon = ({ side }: { side: "bottom" | "right" }) => (
  <Svg size={14}>
    <rect x="3" y="4" width="18" height="16" rx="2" />
    {side === "bottom" ? <path d="M3 14h18" /> : <path d="M14 4v16" />}
  </Svg>
);

/** コードの中の種類（部品・権限・配線）の目印。 */
export const GroupIcon = ({ group }: { group: "part" | "permission" | "wiring" }) => (
  <Svg size={14}>
    {group === "part" ? (
      <path d="M12 3 20 7.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9" />
    ) : group === "permission" ? (
      <>
        <circle cx="8" cy="15" r="4" />
        <path d="m11 12 9-9M16 7l3 3" />
      </>
    ) : (
      <>
        <circle cx="5" cy="12" r="2.5" />
        <circle cx="19" cy="12" r="2.5" />
        <path d="M7.5 12h9" />
      </>
    )}
  </Svg>
);

/** AWS の外にいるものとメモは、AWS のアイコンではなく線のアイコンで描く（形は Lucide をもとにしている）。 */
const PLAIN_ICONS: Partial<Record<PartKind, ReactNode>> = {
  user: (
    <>
      <circle cx="12" cy="8" r="4" />
      <path d="M4 21a8 8 0 0 1 16 0" />
    </>
  ),
  device: (
    <>
      <rect x="7" y="2" width="10" height="20" rx="2" />
      <path d="M11 18h2" />
    </>
  ),
  external: (
    <>
      <rect x="3" y="3.5" width="18" height="7" rx="2" />
      <rect x="3" y="13.5" width="18" height="7" rx="2" />
      <path d="M7 7h.01M7 17h.01" />
    </>
  ),
  note: (
    <>
      <path d="M4 4h16v10l-6 6H4z" />
      <path d="M14 20v-6h6" />
    </>
  ),
};

const PART_ICONS: Partial<Record<PartKind, string>> = {
  route53: route53Icon,
  appsync: appsyncIcon,
  waf: wafIcon,
  cognito: cognitoIcon,
  stepfunctions: stepfunctionsIcon,
  ec2: ec2Icon,
  apprunner: apprunnerIcon,
  elasticache: elasticacheIcon,
  opensearch: opensearchIcon,
  efs: efsIcon,
  kinesis: kinesisIcon,
  firehose: firehoseIcon,
  ses: sesIcon,
  secrets: secretsIcon,
  bedrock: bedrockIcon,
  natgw: natgwIcon,
  cloudfront: cloudfrontIcon,
  apigw: apigwIcon,
  alb: albIcon,
  lambda: lambdaIcon,
  ecs: ecsIcon,
  rds: rdsIcon,
  sqs: sqsIcon,
  sns: snsIcon,
  eventbridge: eventbridgeIcon,
  dynamodb: dynamodbIcon,
  s3: s3Icon,
  vpc: vpcIcon,
  subnet: privateSubnetIcon,
};

/** 部品のアイコン。サブネットは、詳細の「種類」に合わせてパブリック用に替わる。 */
export function PartIcon({
  kind,
  size = 36,
  data,
}: {
  kind: PartKind;
  size?: number;
  data?: PartData;
}) {
  const plain = PLAIN_ICONS[kind];
  if (plain) {
    return (
      <span className="plain-icon" style={{ width: size, height: size }}>
        <Svg size={Math.round(size * 0.6)}>{plain}</Svg>
      </span>
    );
  }
  const src =
    kind === "subnet" && data?.props.scope === "パブリック" ? publicSubnetIcon : PART_ICONS[kind];
  return (
    <img className="part-icon" src={src} width={size} height={size} alt="" draggable={false} />
  );
}
