export type Kind = "teams" | "organizations" | "pushmirrors" | "actionssyncs";
export type State = "ready" | "waiting" | "failed" | "pending" | "deleting";
export type Tone = "danger" | "warn" | "running" | "idle" | "ok";
export type Phase = "idle" | "queued" | "running";

export interface Count {
  label: string;
  value: number;
  tone?: Tone;
}

export interface Activity {
  phase: Phase;
  requestedAt?: string;
  startedAt?: string;
  finishedAt?: string;
  error?: string;
}

export interface TeamNode {
  slug: string;
  resource?: string;
}

export interface TeamPath {
  organization: string;
  slug: string;
  ancestors: TeamNode[];
  children: TeamNode[];
}

export type Stage = "synced" | "migrated" | "pending" | "paused" | "failed" | "excluded";
export type Stages = Record<Stage, number>;

export interface Migration {
  root: string;
  organization: string;
  stages: Stages;
  complete: boolean;
}

export interface Group {
  name: string;
  path: string;
  url?: string;
  stages: Stages;
}

export interface Level {
  group: string;
  stages: Stages;
  groups: Group[];
}

export interface Summary {
  kind: Kind;
  name: string;
  target: string;
  state: State;
  reason?: string;
  message?: string;
  lastSyncTime?: string;
  created?: string;
  generation?: number;
  observedGeneration?: number;
  counts: Count[];
  activity: Activity;
  team?: TeamPath;
  migration?: Migration;
}

export interface Meta {
  label: string;
  value: string;
  url?: string;
}

export interface Row {
  name: string;
  url?: string;
  target?: string;
  targetUrl?: string;
  role?: string;
  tone: Tone;
  detail?: string;
  time?: string;
  stage?: Stage;
  ci?: CiFiles;
  targetCi?: CiFiles;
}

/** `gitlabCi` is the path of the GitLab CI file, `workflows` the names of the GitHub Actions workflow files. */
export interface CiFiles {
  gitlabCi?: string;
  gitlabCiUrl?: string;
  workflows: string[];
  workflowsUrl?: string;
}

export interface Columns {
  name: string;
  target?: string;
  role?: string;
  time?: string;
}

export interface Condition {
  type: string;
  status: string;
  reason: string;
  message: string;
  lastTransitionTime: string;
}

export interface Detail {
  summary: Summary;
  meta: Meta[];
  conditions: Condition[];
  columns: Columns;
  rows: Row[];
  rowsMatched: number;
  rowsTotal: number;
  level?: Level;
  spec: unknown;
}

export interface ResourceList {
  items: Summary[];
  total: number;
}

export interface Info {
  version: string;
  commit: string;
  buildDate: string;
  ghesUrl: string;
  gitlabUrl?: string;
  manualSync: boolean;
  ready: boolean;
}

export interface SyncAccepted {
  kind: Kind;
  names: string[];
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, { ...init, headers: { Accept: "application/json", ...init?.headers } });
  const body = (await response.json().catch(() => ({}))) as { error?: string };
  if (!response.ok) {
    throw new ApiError(response.status, body.error ?? `request failed with ${response.status}`);
  }
  return body as T;
}

function query(params: Record<string, string | undefined>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value) search.set(key, value);
  }
  const text = search.toString();
  return text ? `?${text}` : "";
}

export const api = {
  info: () => call<Info>("api/v1/info"),
  list: (kind?: Kind, q?: string) => call<ResourceList>(`api/v1/resources${query({ kind, q })}`),
  detail: (kind: Kind, name: string, filter: { q?: string; group?: string; stage?: Stage }) =>
    call<Detail>(`api/v1/resources/${kind}/${encodeURIComponent(name)}${query(filter)}`),
  sync: (kind: Kind, name?: string) =>
    call<SyncAccepted>(
      name ? `api/v1/resources/${kind}/${encodeURIComponent(name)}/sync` : `api/v1/resources/${kind}/sync`,
      { method: "POST", headers: { "X-Requested-By": "console" } },
    ),
};

export interface KindInfo {
  kind: Kind;
  label: string;
  title: string;
  rows: string;
  description: string;
}

export const KINDS: KindInfo[] = [
  {
    kind: "teams",
    label: "Team",
    title: "Teams",
    rows: "Members",
    description: "Teams with their maintainers and members",
  },
  {
    kind: "organizations",
    label: "Organization",
    title: "Organizations",
    rows: "Members",
    description: "Owner and member roles and organization role grants",
  },
  {
    kind: "pushmirrors",
    label: "PushMirror",
    title: "Push mirrors",
    rows: "Projects",
    description: "GitLab groups mirrored into GHES organizations",
  },
  {
    kind: "actionssyncs",
    label: "ActionsSync",
    title: "Actions syncs",
    rows: "Repositories",
    description: "Action repositories copied from GitHub.com",
  },
];

export function kindInfo(kind: Kind): KindInfo {
  return KINDS.find((k) => k.kind === kind) ?? KINDS[0]!;
}

export function isKind(value: string | null): value is Kind {
  return KINDS.some((k) => k.kind === value);
}

export function busy(activity: Activity): boolean {
  return activity.phase !== "idle";
}
