import type { ReactNode } from "react";

import type { Summary } from "./api";
import type { Nav } from "./App";
import { Flow, OnGhes, StageBar } from "./Migration";
import { href } from "./route";
import { activityLabel, Dot, Icon, LinkBox, Spinner, SyncButton, stateTone, TimeAgo, Tooltip } from "./ui";

function unit(label: string, value: number): string {
  const lower = label.toLowerCase();
  if (value !== 1) return lower;
  if (lower.endsWith("ies")) return `${lower.slice(0, -3)}y`;
  if (lower.endsWith("s")) return lower.slice(0, -1);
  return lower;
}

function Counts({ s }: { s: Summary }) {
  return (
    <span className="counts">
      {s.counts.map((c) => (
        <span key={c.label} className="count">
          <span className={`mono${c.tone ? ` tone-${c.tone}` : ""}`}>{c.value}</span>
          <span className="muted">{unit(c.label, c.value)}</span>
        </span>
      ))}
    </span>
  );
}

export interface TreeProps {
  depth: number;
  expander?: ReactNode;
  aggregate?: ReactNode;
}

export function Row({ s, nav, onSync, tree }: { s: Summary; nav: Nav; onSync: () => void; tree?: TreeProps }) {
  const phase = activityLabel(s.activity);
  return (
    <LinkBox className="table-row" href={href({ kind: s.kind, name: s.name })} onOpen={() => nav.go({ kind: s.kind, name: s.name })} label={s.name}>
      <span className="cell-status">{phase ? <Spinner /> : <Dot tone={stateTone(s.state)} />}</span>
      <span className="cell-name tree-cell" style={tree ? { paddingLeft: tree.depth * 22 } : undefined}>
        {tree && <span className="expander-slot">{tree.expander}</span>}
        <span className="name-stack">
          <span className="mono strong">{s.name}</span>
          <span className="muted small">
            {s.migration ? <Flow m={s.migration} /> : s.target}
            {tree?.aggregate}
          </span>
        </span>
      </span>
      <span className="cell-counts">
        {s.migration ? (
          <span className="stage-summary">
            <StageBar stages={s.migration.stages} />
            <OnGhes stages={s.migration.stages} />
          </span>
        ) : (
          <Counts s={s} />
        )}
      </span>
      <span className="cell-reason">
        {phase ? (
          <span className="muted">{phase}</span>
        ) : s.message ? (
          <Tooltip text={s.message}>
            <span className="reason" tabIndex={0}>
              {s.reason}
            </span>
          </Tooltip>
        ) : (
          <span className="muted">{s.reason ?? "Not synced yet"}</span>
        )}
      </span>
      <span className="cell-time muted">
        <TimeAgo iso={s.lastSyncTime} />
      </span>
      <span className="cell-action">
        <SyncButton variant="icon" label={`Sync ${s.name}`} activity={s.activity} allowed={nav.info?.manualSync ?? false} onSync={onSync} />
      </span>
    </LinkBox>
  );
}

/** A parent team no Team resource manages, kept so its subteams have a place. */
export function PlaceholderRow({ slug, organization, hidden, tree }: { slug: string; organization: string; hidden: boolean; tree: TreeProps }) {
  return (
    <div className="table-row static placeholder-row">
      <span className="cell-status">
        <Icon name="tree" size={14} />
      </span>
      <span className="cell-name tree-cell" style={{ paddingLeft: tree.depth * 22 }}>
        <span className="expander-slot">{tree.expander}</span>
        <span className="name-stack">
          <span className="mono">{slug}</span>
          <span className="muted small">
            {organization}
            {tree.aggregate}
          </span>
        </span>
      </span>
      <span className="cell-counts muted small">{hidden ? "Hidden by this search or filter" : "Team on GHES, no Team resource"}</span>
      <span />
      <span />
      <span />
    </div>
  );
}
