import type { MouseEvent, ReactNode } from "react";

import { busy, type Summary } from "./api";
import type { Nav } from "./App";
import { PlaceholderRow, Row } from "./ResourceRow";
import { Icon, Spinner } from "./ui";

interface Node {
  key: string;
  organization: string;
  slug: string;
  summary?: Summary;
  /** The Team resource of a parent that is not among the items shown. */
  resource?: string;
  children: Node[];
}

interface Totals {
  teams: number;
  failed: number;
  waiting: number;
  syncing: number;
}

function keyOf(organization: string, slug: string): string {
  return `${organization.toLowerCase()}/${slug}`;
}

/** Roots of each organization's team tree, parents no resource manages included. */
export function buildTree(items: Summary[]): Node[] {
  const nodes = new Map<string, Node>();
  const parentOf = new Map<string, string>();
  const ensure = (organization: string, slug: string): Node => {
    const key = keyOf(organization, slug);
    let node = nodes.get(key);
    if (!node) {
      node = { key, organization, slug, children: [] };
      nodes.set(key, node);
    }
    return node;
  };

  for (const s of items) {
    const path = s.team;
    if (!path) {
      ensure("", s.name).summary = s;
      continue;
    }
    ensure(path.organization, path.slug).summary = s;
    path.ancestors.forEach((a) => {
      const node = ensure(path.organization, a.slug);
      if (a.resource) node.resource = a.resource;
    });
    const chain = [...path.ancestors.map((a) => a.slug), path.slug];
    for (let i = 0; i < chain.length; i++) {
      if (i > 0) parentOf.set(keyOf(path.organization, chain[i]!), keyOf(path.organization, chain[i - 1]!));
    }
  }

  const roots: Node[] = [];
  for (const node of nodes.values()) {
    const parent = parentOf.get(node.key);
    const parentNode = parent ? nodes.get(parent) : undefined;
    if (parentNode && parentNode !== node) parentNode.children.push(node);
    else roots.push(node);
  }
  const order = (a: Node, b: Node) => a.organization.localeCompare(b.organization) || a.slug.localeCompare(b.slug);
  const sort = (list: Node[]) => {
    list.sort(order);
    list.forEach((n) => sort(n.children));
  };
  sort(roots);
  return roots;
}

function totals(node: Node): Totals {
  const sum: Totals = { teams: 0, failed: 0, waiting: 0, syncing: 0 };
  const walk = (n: Node) => {
    for (const c of n.children) {
      sum.teams += 1;
      if (c.summary?.state === "failed") sum.failed += 1;
      if (c.summary?.state === "waiting") sum.waiting += 1;
      if (c.summary && busy(c.summary.activity)) sum.syncing += 1;
      walk(c);
    }
  };
  walk(node);
  return sum;
}

function Aggregate({ t }: { t: Totals }) {
  return (
    <span className="aggregate">
      <span>
        {t.teams} {t.teams === 1 ? "subteam" : "subteams"}
      </span>
      {t.failed > 0 && <span className="tone-danger">{t.failed} failed</span>}
      {t.waiting > 0 && <span className="tone-warn">{t.waiting} waiting</span>}
      {t.syncing > 0 && (
        <span className="inline">
          <Spinner /> {t.syncing} syncing
        </span>
      )}
    </span>
  );
}

export function TeamTree({
  roots,
  nav,
  expanded,
  expandAll,
  onToggle,
  onSync,
}: {
  roots: Node[];
  nav: Nav;
  expanded: Set<string>;
  expandAll: boolean;
  onToggle: (key: string) => void;
  onSync: (name: string) => void;
}) {
  const rows: ReactNode[] = [];
  const visit = (node: Node, depth: number) => {
    const open = expandAll || expanded.has(node.key);
    const hasChildren = node.children.length > 0;
    const toggle = (e: MouseEvent) => {
      e.stopPropagation();
      onToggle(node.key);
    };
    const tree = {
      depth,
      expander: hasChildren ? (
        <button
          type="button"
          className="expander"
          aria-expanded={open}
          aria-label={`${open ? "Collapse" : "Expand"} ${node.slug}`}
          onClick={toggle}
          onKeyDown={(e) => e.stopPropagation()}
          disabled={expandAll}
        >
          <Icon name="chevron" size={14} />
        </button>
      ) : undefined,
      aggregate: hasChildren ? <Aggregate t={totals(node)} /> : undefined,
    };
    rows.push(
      node.summary ? (
        <Row key={node.key} s={node.summary} nav={nav} onSync={() => onSync(node.summary!.name)} tree={tree} />
      ) : (
        <PlaceholderRow key={node.key} slug={node.slug} organization={node.organization} hidden={Boolean(node.resource)} tree={tree} />
      ),
    );
    if (open) node.children.forEach((c) => visit(c, depth + 1));
  };
  roots.forEach((r) => visit(r, 0));
  return <>{rows}</>;
}
