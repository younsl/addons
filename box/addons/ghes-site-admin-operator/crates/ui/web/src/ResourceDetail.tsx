import { useCallback, useRef, useState } from "react";

import { api, busy, kindInfo, type CiFiles, type Detail, type Kind, type Row, type Summary, type TeamNode, type Tone } from "./api";
import type { Nav } from "./App";
import { Flow, GroupRows, MigrationPanel, StageMark, stageLabel } from "./Migration";
import { Banner } from "./Overview";
import { usePoll } from "./poll";
import { href } from "./route";
import { SpecViewer } from "./SpecViewer";
import { Brand, Chip, ChipLink, CopyButton, Dot, Icon, Search, Segmented, Spinner, STATE_LABEL, SyncButton, stateTone, TimeAgo, Tooltip } from "./ui";

const META_ICON: Record<string, string> = {
  Organization: "server",
  Source: "git",
  Interval: "clock",
  URL: "external",
};

type RowFilter = "all" | "problems";

function isProblem(r: Row): boolean {
  return r.tone === "danger" || r.tone === "warn";
}

function isTime(value: string): boolean {
  return /^\d{4}-\d{2}-\d{2}T/.test(value);
}

function Meta({ detail }: { detail: Detail }) {
  return (
    <div className="chips">
      {detail.meta.map((m, i) =>
        m.label === "URL" ? (
          <ChipLink key={i} icon="external" href={m.value}>
            Open on GHES
          </ChipLink>
        ) : m.url ? (
          <ChipLink key={i} icon={META_ICON[m.label] ?? "dot"} href={m.url}>
            <span className="muted">{m.label}</span> {m.value}
          </ChipLink>
        ) : (
          <Chip key={i} icon={META_ICON[m.label] ?? "dot"}>
            <span className="muted">{m.label}</span> {m.value}
          </Chip>
        ),
      )}
    </div>
  );
}

function Hierarchy({ s, nav }: { s: Summary; nav: Nav }) {
  const team = s.team;
  if (!team || (team.ancestors.length === 0 && team.children.length === 0)) return null;
  const link = (node: TeamNode) =>
    node.resource ? (
      <a
        className="mono"
        href={href({ kind: "teams", name: node.resource })}
        onClick={(e) => {
          e.preventDefault();
          nav.go({ kind: "teams", name: node.resource });
        }}
      >
        {node.slug}
      </a>
    ) : (
      <Tooltip text="Team on GHES, no Team resource">
        <span className="mono muted" tabIndex={0}>
          {node.slug}
        </span>
      </Tooltip>
    );
  return (
    <div className="hierarchy">
      <span className="field-label">
        <Icon name="tree" size={14} /> Hierarchy
      </span>
      <span className="hierarchy-path">
        <span className="muted">{team.organization}</span>
        {team.ancestors.map((a) => (
          <span key={a.slug} className="hierarchy-step">
            <span className="slash-small">/</span>
            {link(a)}
          </span>
        ))}
        <span className="hierarchy-step">
          <span className="slash-small">/</span>
          <span className="mono strong">{team.slug}</span>
        </span>
      </span>
      {team.children.length > 0 && (
        <span className="hierarchy-children">
          <span className="muted small">Subteams</span>
          {team.children.map((c) => (
            <span key={c.slug} className="chip">
              {link(c)}
            </span>
          ))}
        </span>
      )}
    </div>
  );
}

function CiMark({ found, label, tip, url }: { found: boolean; label: string; tip: string; url?: string }) {
  const body = (
    <>
      <Icon name={found ? "done" : "minus"} size={12} />
      {label}
    </>
  );
  return (
    <Tooltip text={tip}>
      {url ? (
        <a className="ci-mark ci-found row-link" href={url} target="_blank" rel="noreferrer" aria-label={`Open ${tip}`}>
          {body}
        </a>
      ) : (
        <span className={found ? "ci-mark ci-found" : "ci-mark"} tabIndex={0} aria-label={tip}>
          {body}
        </span>
      )}
    </Tooltip>
  );
}

function CiLine({ ci, side }: { ci?: CiFiles; side: "GitLab" | "GHES" }) {
  if (!ci) return null;
  const n = ci.workflows.length;
  const workflows = n === 1 ? `.github/workflows/${ci.workflows[0]}` : `${n} workflow files in .github/workflows`;
  return (
    <span className="ci-line">
      <CiMark found={ci.gitlabCi !== undefined} label="GitLab CI" tip={ci.gitlabCi ? `${ci.gitlabCi} on ${side}` : `No GitLab CI file on ${side}`} url={ci.gitlabCiUrl} />
      <CiMark found={n > 0} label="Actions" tip={n > 0 ? `${workflows} on ${side}` : `No Actions workflow on ${side}`} url={ci.workflowsUrl} />
    </span>
  );
}

function RowLink({ text, url, className }: { text: string; url?: string; className: string }) {
  return url ? (
    <a className={`${className} row-link`} href={url} target="_blank" rel="noreferrer">
      {text}
    </a>
  ) : (
    <span className={className}>{text}</span>
  );
}

function Rows({ detail, kind, nav, q, setQuery, searchError }: { detail: Detail; kind: Kind; nav: Nav; q: string; setQuery: (v: string) => void; searchError?: string }) {
  const [filter, setFilter] = useState<RowFilter>("all");
  const { columns, level } = detail;
  const problems = detail.rows.filter(isProblem).length;
  const rows = filter === "problems" ? detail.rows.filter(isProblem) : detail.rows;
  const total = level ? Object.values(level.stages).reduce((sum, n) => sum + n, 0) : detail.rowsTotal;
  const template = columns.target
    ? "16px minmax(180px, 1.4fr) 16px minmax(180px, 1.4fr) minmax(140px, 0.8fr) 104px"
    : ["16px", "minmax(180px, 1.2fr)", columns.role && "120px", "minmax(160px, 1.4fr)", columns.time && "120px"].filter(Boolean).join(" ");
  const tone = (t: Tone) => (t === "running" ? <Spinner /> : <Dot tone={t} />);

  return (
    <section className="section">
      <div className="section-head">
        <h2 className="section-title">
          {kindInfo(kind).rows} <span className="muted mono">{total}</span>
        </h2>
        <div className="toolbar compact">
          <Search value={q} onChange={setQuery} placeholder={`Search ${kindInfo(kind).rows.toLowerCase()}`} error={searchError} />
          {!level && (
            <Segmented
              label="Filter rows"
              value={filter}
              onChange={setFilter}
              options={[
                { value: "all", label: "All" },
                { value: "problems", label: "Problems", count: problems, tone: problems ? "danger" : undefined },
              ]}
            />
          )}
        </div>
      </div>
      <div className="card table detail-table">
        <div className="table-head" style={{ gridTemplateColumns: template }} aria-hidden="true">
          <span />
          <span className="inline">
            {level && <Brand name="gitlab" />}
            {columns.name}
          </span>
          {columns.target && (
            <>
              <span className="cell-arrow">
                <Icon name="arrow" size={14} />
              </span>
              <span className="inline">
                <Brand name="ghes" />
                {columns.target}
              </span>
            </>
          )}
          {columns.role && <span>{columns.role}</span>}
          <span>Status</span>
          {columns.time && <span>{columns.time}</span>}
        </div>
        {level && <GroupRows s={detail.summary} level={level} nav={nav} template={template} />}
        {rows.length === 0 && level?.groups.length ? null : rows.length === 0 ? (
          <p className="empty muted">{detail.rowsTotal === 0 ? "Nothing here until the first sync" : "Nothing matches this search and filter"}</p>
        ) : (
          rows.map((r, i) => (
            <div key={`${r.name}-${i}`} className={`table-row static${r.stage ? ` row-${r.stage}` : ""}`} style={{ gridTemplateColumns: template }}>
              <span className="cell-status">{r.stage ? <StageMark stage={r.stage} tone={r.tone} /> : tone(r.tone)}</span>
              <span className="name-cell">
                <RowLink text={r.name} url={r.url} className="mono strong full-name" />
                <CiLine ci={r.ci} side="GitLab" />
              </span>
              {columns.target && (
                <>
                  <span className="cell-arrow">{r.target && <Icon name={r.stage === "migrated" || r.stage === "paused" ? "arrowOff" : "arrow"} size={14} />}</span>
                  <span className="name-cell">
                    <RowLink text={r.target ?? ""} url={r.targetUrl} className="mono muted full-name" />
                    <CiLine ci={r.targetCi} side="GHES" />
                  </span>
                </>
              )}
              {columns.role && <span className="muted">{r.role}</span>}
              <span className={`detail${r.tone === "danger" ? " tone-danger" : ""}`}>
                {r.stage && r.stage !== "failed" && (
                  <span className={`stage-label stage-${r.stage}`}>{r.stage === "migrated" ? "Migrated, sync off" : stageLabel(r.stage)}</span>
                )}
                {r.stage && r.stage !== "failed" ? (
                  (r.stage === "migrated" || r.stage === "excluded") && <span className="muted small">{r.detail}</span>
                ) : r.detail && r.detail.length > 48 ? (
                  <Tooltip text={r.detail} wide>
                    <span className="ellipsis" tabIndex={0}>
                      {r.detail}
                    </span>
                  </Tooltip>
                ) : (
                  (r.detail ?? "In sync")
                )}
              </span>
              {columns.time && <span className="muted">{r.time && isTime(r.time) ? <TimeAgo iso={r.time} /> : (r.time ?? "")}</span>}
            </div>
          ))
        )}
      </div>
      {detail.rowsMatched > detail.rows.length && (
        <p className="table-foot muted">
          Showing {detail.rows.length} of {detail.rowsMatched}. Narrow the search to see the rest.
        </p>
      )}
    </section>
  );
}

export function ResourceDetail({ nav, kind, name }: { nav: Nav; kind: Kind; name: string }) {
  const k = kindInfo(kind);
  const q = nav.route.q ?? "";
  const { group, stage } = nav.route;
  const { data: fresh, error, loading, refresh } = usePoll(
    () => api.detail(kind, name, { q, group, stage }),
    `${kind}/${name}?${q}&${group ?? ""}&${stage ?? ""}`,
    (d) => busy(d.summary.activity),
  );
  // Keeps the page, and the focus in its search box, while a new filter loads.
  const last = useRef<Detail>(undefined);
  if (fresh) last.current = fresh;
  const data = fresh ?? last.current;
  const setQuery = useCallback((value: string) => nav.go({ ...nav.route, q: value || undefined }, true), [nav]);
  const searchError = error?.status === 400 ? error.message : undefined;

  if (!data) {
    return (
      <div className="page">
        {error && !searchError ? <Banner status={error.status} message={error.message} /> : loading && <div className="card hero skeleton" />}
      </div>
    );
  }

  const s = data.summary;
  const ready = data.conditions.find((c) => c.type === "Ready");
  const stale = s.generation !== undefined && s.observedGeneration !== undefined && s.generation !== s.observedGeneration;

  return (
    <div className="page">
      <div className="card hero">
        <div className="hero-top">
          <div className="hero-title">
            <span className="eyebrow">{k.label}</span>
            <h1 className="mono">
              {s.name}
              <CopyButton value={s.name} label="Copy name" />
            </h1>
            <p className="muted">{s.migration ? <Flow m={s.migration} /> : s.target}</p>
          </div>
          <div className="hero-actions">
            <SyncButton variant="primary" label="Sync now" activity={s.activity} allowed={nav.info?.manualSync ?? false} onSync={() => void nav.sync(kind, name).then(refresh)} />
          </div>
        </div>

        <div className="hero-grid">
          <div>
            <span className="field-label">Status</span>
            <span className="status-line">
              <Dot tone={stateTone(s.state)} />
              <span className="strong">{STATE_LABEL[s.state]}</span>
              {s.reason && <span className="muted mono small">{s.reason}</span>}
            </span>
          </div>
          <div>
            <span className="field-label">Last sync</span>
            <TimeAgo iso={s.lastSyncTime} />
          </div>
          <div>
            <span className="field-label">{s.state === "ready" ? "Ready since" : "Since"}</span>
            <TimeAgo iso={ready?.lastTransitionTime} empty="Not synced yet" />
          </div>
          <div>
            <span className="field-label">Generation</span>
            <span className="mono">
              {s.observedGeneration ?? "-"} / {s.generation ?? "-"}
            </span>
          </div>
        </div>

        {s.message && <p className="message">{s.message}</p>}
        {stale && (
          <p className="notice notice-warn">
            <Icon name="alert" size={14} /> The spec changed since the last sync. The next pass applies it.
          </p>
        )}
        {s.activity.error && (
          <p className="notice notice-danger">
            <Icon name="alert" size={14} /> Last pass failed, {s.activity.error}
          </p>
        )}
        <Meta detail={data} />
        <Hierarchy s={s} nav={nav} />
      </div>

      <SpecViewer spec={data.spec} />

      {data.level ? (
        <MigrationPanel s={s} level={data.level} nav={nav} stage={stage} />
      ) : (
        <div className="card numbers numbers-wide">
          {s.counts.map((c) => (
            <div key={c.label}>
              <span className={`number${c.tone ? ` tone-${c.tone}` : ""}`}>{c.value}</span>
              <span className="number-label">{c.label}</span>
            </div>
          ))}
        </div>
      )}

      <Rows detail={data} kind={kind} nav={nav} q={q} setQuery={setQuery} searchError={searchError} />
    </div>
  );
}
