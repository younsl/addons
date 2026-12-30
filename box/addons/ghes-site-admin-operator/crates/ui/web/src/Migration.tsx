import type { Level, Migration, Stage, Stages, Summary, Tone } from "./api";
import type { Nav } from "./App";
import { href } from "./route";
import { Brand, ChipLink, Dot, Icon, LinkBox, Spinner, TimeAgo, Tooltip } from "./ui";

interface StageInfo {
  stage: Stage;
  label: string;
  hint: string;
}

const STAGES: StageInfo[] = [
  { stage: "synced", label: "In sync", hint: "On GHES, and GitLab pushes every change" },
  { stage: "migrated", label: "Migrated", hint: "Excluded from the mirror and exists on GHES, sync is off" },
  { stage: "pending", label: "Pending", hint: "Waiting for the first push to finish" },
  { stage: "paused", label: "Paused", hint: "On GHES, with the mirrors turned off in the spec" },
  { stage: "failed", label: "Failed", hint: "Not mirrored, or the last push failed" },
  { stage: "excluded", label: "Excluded", hint: "Left out by the spec, with no copy on GHES" },
];

const STAGE_ICON: Partial<Record<Stage, string>> = { migrated: "done", paused: "pause", excluded: "minus" };

export function isStage(value: string | null | undefined): value is Stage {
  return STAGES.some((s) => s.stage === value);
}

export function stageLabel(stage: Stage): string {
  return STAGES.find((s) => s.stage === stage)!.label;
}

/** Source group on GitLab, destination organization on GHES. */
export function Flow({ m }: { m: Migration }) {
  return (
    <span className="flow">
      <Brand name="gitlab" />
      <span>{m.root || "Every group"}</span>
      <Icon name="arrow" size={12} />
      <Brand name="ghes" />
      <span>{m.organization}</span>
    </span>
  );
}

function progress(s: Stages) {
  const done = s.synced + s.migrated + s.paused;
  return { done, total: done + s.pending + s.failed };
}

function sum(all: Stages[]): Stages {
  const out: Stages = { synced: 0, migrated: 0, pending: 0, paused: 0, failed: 0, excluded: 0 };
  for (const s of all) for (const { stage } of STAGES) out[stage] += s[stage];
  return out;
}

export function StageMark({ stage, tone }: { stage: Stage; tone?: Tone }) {
  if (tone === "running") return <Spinner />;
  const icon = STAGE_ICON[stage];
  if (icon) {
    return (
      <span className={`stage-mark stage-${stage}`}>
        <Icon name={icon} size={14} />
      </span>
    );
  }
  return stage === "pending" ? <span className="dot stage-dot-pending" aria-hidden="true" /> : <Dot tone={stage === "synced" ? "ok" : "danger"} />;
}

export function StageBar({ stages }: { stages: Stages }) {
  const parts = STAGES.filter(({ stage }) => stages[stage] > 0);
  return (
    <div className="status-bar" aria-hidden="true">
      {parts.length === 0 ? (
        <span className="seg seg-empty" style={{ flexGrow: 1 }} />
      ) : (
        parts.map(({ stage }) => <span key={stage} className={`seg seg-stage-${stage}`} style={{ flexGrow: stages[stage] }} />)
      )}
    </div>
  );
}

export function OnGhes({ stages }: { stages: Stages }) {
  const { done, total } = progress(stages);
  return (
    <span className="on-ghes small">
      {total > 0 && (
        <span>
          <span className="mono strong">
            {done} / {total}
          </span>{" "}
          <span className="muted">on GHES</span>
        </span>
      )}
      {stages.migrated > 0 && <span className="stage-migrated">{stages.migrated} migrated</span>}
      {stages.failed > 0 && <span className="tone-danger">{stages.failed} failed</span>}
      {total === 0 && <span className="muted">{stages.excluded > 0 ? `${stages.excluded} excluded` : "No projects yet"}</span>}
    </span>
  );
}

function Legend({ stages, value, onChange }: { stages: Stages; value?: Stage; onChange?: (stage?: Stage) => void }) {
  return (
    <div className="stage-legend" role={onChange ? "group" : undefined} aria-label={onChange ? "Filter projects by stage" : undefined}>
      {STAGES.map(({ stage, label, hint }) => {
        const content = (
          <>
            <span className="stage-legend-label">
              <StageMark stage={stage} /> {label}
            </span>
            <span className={`number${stage === "failed" && stages.failed ? " tone-danger" : ""}`}>{stages[stage]}</span>
          </>
        );
        return (
          <Tooltip key={stage} text={hint}>
            {onChange ? (
              <button type="button" className="stage-cell" aria-pressed={value === stage} onClick={() => onChange(value === stage ? undefined : stage)}>
                {content}
              </button>
            ) : (
              <span className="stage-cell" tabIndex={0}>
                {content}
              </span>
            )}
          </Tooltip>
        );
      })}
    </div>
  );
}

function Progress({ stages }: { stages: Stages }) {
  const { done, total } = progress(stages);
  return (
    <span className="migration-progress">
      <span className="number">{total ? Math.floor((done / total) * 100) : 0}%</span>
      <span className="muted">
        {done} of {total} projects on GHES
      </span>
    </span>
  );
}

function Learning() {
  return (
    <p className="muted small inline">
      <Spinner /> Migrated and excluded projects appear once the first pass since the operator started ends
    </p>
  );
}

/** Every push mirror at a glance, the top of the drill-down. */
export function MigrationOverview({ items, nav }: { items: Summary[]; nav: Nav }) {
  const mirrors = items.filter((s) => s.migration);
  if (mirrors.length === 0) return null;
  const total = sum(mirrors.map((s) => s.migration!.stages));
  return (
    <section className="section">
      <h2 className="section-title">GitLab to GHES migration</h2>
      <div className="card migration">
        <div className="migration-body">
          <Progress stages={total} />
          <StageBar stages={total} />
          {mirrors.some((s) => !s.migration!.complete) && <Learning />}
        </div>
        <Legend stages={total} />
        <div className="migration-list">
          {mirrors.map((s) => {
            const to = { kind: s.kind, name: s.name };
            return (
              <LinkBox key={s.name} className="migration-row" href={href(to)} onOpen={() => nav.go(to)} label={`PushMirror ${s.name}`}>
                <span className="cell-name">
                  <span className="mono strong">{s.name}</span>
                  <span className="muted small">
                    <Flow m={s.migration!} />
                  </span>
                </span>
                <StageBar stages={s.migration!.stages} />
                <OnGhes stages={s.migration!.stages} />
                <span className="cell-time muted">
                  <TimeAgo iso={s.lastSyncTime} />
                </span>
                <Icon name="chevron" size={14} />
              </LinkBox>
            );
          })}
        </div>
      </div>
    </section>
  );
}

/** The level a PushMirror page shows: its group trail, progress, and stage filter. */
export function MigrationPanel({ s, level, nav, stage }: { s: Summary; level: Level; nav: Nav; stage?: Stage }) {
  const { root, organization, complete } = s.migration!;
  const base = { kind: s.kind, name: s.name };
  const rest = level.group === root ? "" : root ? level.group.slice(root.length + 1) : level.group;
  const parts = rest.split("/").filter(Boolean);
  const steps = [
    { label: root || "Every group", group: undefined as string | undefined },
    ...parts.map((label, i) => ({ label, group: [root, ...parts.slice(0, i + 1)].filter(Boolean).join("/") })),
  ];
  return (
    <div className="card migration">
      <div className="migration-body">
        <div className="migration-flow">
          <Brand name="gitlab" size={16} />
          <span className="muted small">Source</span>
          <nav className="group-trail mono" aria-label="GitLab group">
            {steps.map((step, i) => {
              const to = { ...base, group: step.group, stage };
              return (
                <span key={step.group ?? ""} className="hierarchy-step">
                  {i > 0 && <span className="slash-small">/</span>}
                  {i === steps.length - 1 ? (
                    <span className="strong" aria-current="true">
                      {step.label}
                    </span>
                  ) : (
                    <a
                      className="muted row-link"
                      href={href(to)}
                      onClick={(e) => {
                        e.preventDefault();
                        nav.go(to);
                      }}
                    >
                      {step.label}
                    </a>
                  )}
                </span>
              );
            })}
          </nav>
          <span className="cell-arrow">
            <Icon name="arrow" size={14} />
          </span>
          <Brand name="ghes" size={16} />
          <span className="muted small">Destination</span>
          <span className="mono strong">{organization}</span>
        </div>
        <Progress stages={level.stages} />
        <StageBar stages={level.stages} />
        {!complete && <Learning />}
      </div>
      <Legend stages={level.stages} value={stage} onChange={(next) => nav.go({ ...nav.route, stage: next }, true)} />
    </div>
  );
}

/** Rows for the groups below, in the grid of the project table. */
export function GroupRows({ s, level, nav, template }: { s: Summary; level: Level; nav: Nav; template: string }) {
  return level.groups.map((g) => {
    const to = { kind: s.kind, name: s.name, group: g.path };
    return (
      <LinkBox key={g.path} className="table-row group-row" style={{ gridTemplateColumns: template }} href={href(to)} onOpen={() => nav.go(to)} label={`Group ${g.path}`}>
        <span className="cell-status muted">
          <Icon name="folder" size={14} />
        </span>
        <span className="mono strong full-name">{g.name}/</span>
        <span className="cell-arrow">
          <Icon name="arrow" size={14} />
        </span>
        <StageBar stages={g.stages} />
        <OnGhes stages={g.stages} />
        <span className="group-end">
          {g.url && (
            <span onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
              <ChipLink icon="external" href={g.url}>
                GitLab
              </ChipLink>
            </span>
          )}
          <Icon name="chevron" size={14} />
        </span>
      </LinkBox>
    );
  });
}
