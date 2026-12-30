import { useState } from "react";

import { api, busy, KINDS, type KindInfo, type Summary } from "./api";
import type { Nav } from "./App";
import { MigrationOverview } from "./Migration";
import { usePoll } from "./poll";
import { href } from "./route";
import { activityLabel, Dot, LinkBox, Modal, Spinner, StatusBar, SyncButton, stateTone, TimeAgo } from "./ui";

const RECENT = 8;

function latest(items: Summary[]): string | undefined {
  return items
    .map((s) => s.lastSyncTime)
    .filter((t): t is string => Boolean(t))
    .sort()
    .at(-1);
}

function KindCard({ k, items, nav, refresh }: { k: KindInfo; items: Summary[]; nav: Nav; refresh: () => void }) {
  const [confirm, setConfirm] = useState(false);
  const count = (state: Summary["state"]) => items.filter((s) => s.state === state).length;
  const ready = count("ready");
  const waiting = count("waiting");
  const failed = count("failed");
  const pending = items.length - ready - waiting - failed;
  const inFlight = items.filter((s) => busy(s.activity)).length;

  return (
    <LinkBox className="card kind-card" href={href({ kind: k.kind })} onOpen={() => nav.go({ kind: k.kind })} label={`${k.title}, ${items.length} resources`}>
      <div className="kind-card-head">
        <div>
          <h2>{k.title}</h2>
          <p className="muted">{k.description}</p>
        </div>
        {items.length > 0 && (
          <SyncButton label="Sync all" allowed={nav.info?.manualSync ?? false} onSync={() => setConfirm(true)} />
        )}
      </div>
      <div className="numbers">
        <div>
          <span className="number">{items.length}</span>
          <span className="number-label">Resources</span>
        </div>
        <div>
          <span className="number">{ready}</span>
          <span className="number-label">Ready</span>
        </div>
        <div>
          <span className={`number${waiting ? " tone-warn" : ""}`}>{waiting}</span>
          <span className="number-label">Waiting</span>
        </div>
        <div>
          <span className={`number${failed ? " tone-danger" : ""}`}>{failed}</span>
          <span className="number-label">Failed</span>
        </div>
      </div>
      <StatusBar
        parts={[
          { tone: "ok", value: ready },
          { tone: "warn", value: waiting },
          { tone: "danger", value: failed },
          { tone: "idle", value: pending },
        ]}
      />
      <div className="kind-card-foot muted">
        {inFlight > 0 ? (
          <span className="inline">
            <Spinner /> {inFlight} syncing
          </span>
        ) : (
          <span>
            Last sync <TimeAgo iso={latest(items)} empty="never" />
          </span>
        )}
      </div>
      {confirm && (
        <Modal
          heading={`Sync every ${k.label}`}
          confirm={`Sync ${items.length} ${items.length === 1 ? k.label : k.title.toLowerCase()}`}
          onConfirm={() => void nav.sync(k.kind).then(refresh)}
          onClose={() => setConfirm(false)}
        >
          <p className="muted">
            {items.length} {items.length === 1 ? "resource is" : "resources are"} queued ahead of their resync interval. Each pass calls the GHES API, so a
            large push mirror can take a while.
          </p>
        </Modal>
      )}
    </LinkBox>
  );
}

function ResourceRow({ s, nav }: { s: Summary; nav: Nav }) {
  const k = KINDS.find((x) => x.kind === s.kind)!;
  const phase = activityLabel(s.activity);
  return (
    <LinkBox className="list-row" href={href({ kind: s.kind, name: s.name })} onOpen={() => nav.go({ kind: s.kind, name: s.name })} label={`${k.label} ${s.name}`}>
      <span className="cell-status">
        {phase ? <Spinner /> : <Dot tone={stateTone(s.state)} />}
      </span>
      <span className="cell-name">
        <span className="mono strong">{s.name}</span>
        <span className="muted small">{k.label}</span>
      </span>
      <span className="cell-reason muted">{phase ?? s.reason ?? "Not synced yet"}</span>
      <span className="cell-time muted">
        <TimeAgo iso={s.lastSyncTime} />
      </span>
    </LinkBox>
  );
}

export function Overview({ nav }: { nav: Nav }) {
  const { data, error, loading, refresh } = usePoll(() => api.list(), "overview", (d) => d.items.some((s) => busy(s.activity)));
  const items = data?.items ?? [];
  const attention = items.filter((s) => s.state === "failed" || s.state === "waiting" || s.activity.error);
  const recent = [...items]
    .filter((s) => s.lastSyncTime)
    .sort((a, b) => (b.lastSyncTime ?? "").localeCompare(a.lastSyncTime ?? ""))
    .slice(0, RECENT);

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Overview</h1>
          <p className="muted">Sync status of every resource this operator manages</p>
        </div>
      </div>

      {error && <Banner status={error.status} message={error.message} />}

      <MigrationOverview items={items} nav={nav} />

      <div className="grid">
        {KINDS.map((k) =>
          loading && !data ? (
            <div key={k.kind} className="card kind-card skeleton" />
          ) : (
            <KindCard key={k.kind} k={k} items={items.filter((s) => s.kind === k.kind)} nav={nav} refresh={refresh} />
          ),
        )}
      </div>

      {attention.length > 0 && (
        <section className="section">
          <h2 className="section-title">Needs attention</h2>
          <div className="card list">
            {attention.map((s) => (
              <ResourceRow key={`${s.kind}/${s.name}`} s={s} nav={nav} />
            ))}
          </div>
        </section>
      )}

      <section className="section">
        <h2 className="section-title">Recent syncs</h2>
        <div className="card list">
          {recent.length === 0 ? (
            <p className="empty muted">{loading ? "Loading" : "No resource has synced yet"}</p>
          ) : (
            recent.map((s) => <ResourceRow key={`${s.kind}/${s.name}`} s={s} nav={nav} />)
          )}
        </div>
      </section>
    </div>
  );
}

export function Banner({ status, message }: { status: number; message: string }) {
  const starting = status === 503;
  return (
    <div className={`banner ${starting ? "banner-warn" : "banner-danger"}`} role="alert">
      {starting ? <Spinner /> : <Dot tone="danger" />}
      <span>{starting ? "The operator is starting. Status appears once its preflight passes and the controllers run." : message}</span>
    </div>
  );
}
