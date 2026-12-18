import { useCallback, useMemo, useState } from "react";

import { api, busy, kindInfo, type Kind, type State } from "./api";
import type { Nav } from "./App";
import { Banner } from "./Overview";
import { usePoll } from "./poll";
import { Row } from "./ResourceRow";
import { buildTree, TeamTree } from "./TeamTree";
import { Modal, Search, Segmented, SyncButton, stateTone } from "./ui";

type Filter = "all" | State;
const FILTERS: Filter[] = ["all", "ready", "waiting", "failed", "pending"];
const FILTER_LABEL: Record<Filter, string> = {
  all: "All",
  ready: "Ready",
  waiting: "Waiting",
  failed: "Failed",
  pending: "Pending",
  deleting: "Deleting",
};

function isFilter(value: string | undefined): value is Filter {
  return FILTERS.includes(value as Filter);
}

export function ResourceList({ nav, kind }: { nav: Nav; kind: Kind }) {
  const k = kindInfo(kind);
  const q = nav.route.q ?? "";
  const filter: Filter = isFilter(nav.route.state) ? nav.route.state : "all";
  const [confirm, setConfirm] = useState(false);
  const { data, error, loading, refresh } = usePoll(() => api.list(kind, q), `${kind}?${q}`, (d) => d.items.some((s) => busy(s.activity)));

  const setQuery = useCallback((value: string) => nav.go({ ...nav.route, q: value || undefined }, true), [nav]);
  const items = useMemo(() => data?.items ?? [], [data]);
  const shown = useMemo(() => (filter === "all" ? items : items.filter((s) => s.state === filter)), [items, filter]);
  const searchError = error?.status === 400 ? error.message : undefined;
  const tree = kind === "teams" && shown.some((s) => s.team);
  const roots = useMemo(() => (tree ? buildTree(shown) : []), [tree, shown]);
  const expanded = useMemo(() => new Set((nav.route.open ?? "").split(",").filter(Boolean)), [nav.route.open]);
  const toggle = (key: string) => {
    const next = new Set(expanded);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    nav.go({ ...nav.route, open: [...next].sort().join(",") || undefined }, true);
  };
  const filtering = Boolean(q) || filter !== "all";
  const sync = (name: string) => void nav.sync(kind, name).then(refresh);

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{k.title}</h1>
          <p className="muted">{k.description}</p>
        </div>
        {(data?.total ?? 0) > 0 && (
          <SyncButton variant="primary" label="Sync all" allowed={nav.info?.manualSync ?? false} onSync={() => setConfirm(true)} />
        )}
      </div>

      {error && !searchError && <Banner status={error.status} message={error.message} />}

      <div className="toolbar">
        <Search value={q} onChange={setQuery} placeholder="Search by name, organization, or reason" error={searchError} />
        <Segmented
          label="Filter by state"
          value={filter}
          onChange={(value) => nav.go({ ...nav.route, state: value === "all" ? undefined : value }, true)}
          options={FILTERS.map((f) => ({
            value: f,
            label: FILTER_LABEL[f],
            count: f === "all" ? items.length : items.filter((s) => s.state === f).length,
            tone: f === "all" ? undefined : stateTone(f),
          }))}
        />
      </div>

      <div className="card table">
        <div className="table-head" aria-hidden="true">
          <span />
          <span>Name</span>
          <span>Summary</span>
          <span>Reason</span>
          <span>Last sync</span>
          <span />
        </div>
        {loading && !data ? (
          [0, 1, 2].map((i) => <div key={i} className="table-row skeleton-row" />)
        ) : shown.length === 0 ? (
          <p className="empty muted">
            {data?.total === 0 ? `No ${k.title.toLowerCase()} yet. Apply a ${k.label} resource and it shows up here.` : "Nothing matches this search and filter"}
          </p>
        ) : tree ? (
          <TeamTree roots={roots} nav={nav} expanded={expanded} expandAll={filtering} onToggle={toggle} onSync={sync} />
        ) : (
          shown.map((s) => <Row key={s.name} s={s} nav={nav} onSync={() => sync(s.name)} />)
        )}
      </div>
      {data && (
        <p className="table-foot muted">
          {shown.length} of {data.total} {data.total === 1 ? k.label : k.title.toLowerCase()}
        </p>
      )}

      {confirm && (
        <Modal
          heading={`Sync every ${k.label}`}
          confirm={`Sync ${data?.total ?? 0} ${data?.total === 1 ? k.label : k.title.toLowerCase()}`}
          onConfirm={() => void nav.sync(kind).then(refresh)}
          onClose={() => setConfirm(false)}
        >
          <p className="muted">
            Every {k.label} is queued ahead of its resync interval, not only those shown. Each pass calls the GHES API, so this can take a while.
          </p>
        </Modal>
      )}
    </div>
  );
}
