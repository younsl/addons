import { Fragment, useCallback, useEffect, useState } from "react";

import { api, kindInfo, type Info, type Kind } from "./api";
import { Overview } from "./Overview";
import { ResourceDetail } from "./ResourceDetail";
import { ResourceList } from "./ResourceList";
import { href, useRoute, type Route } from "./route";
import { ThemeSwitcher } from "./Theme";
import { ChipLink, Dot, Icon, ToastProvider, Tooltip, useToast } from "./ui";

export interface Nav {
  route: Route;
  go: (route: Route, replace?: boolean) => void;
  info?: Info;
  sync: (kind: Kind, name?: string) => Promise<void>;
}

function useInfo() {
  const [info, setInfo] = useState<Info>();
  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    const load = () => {
      api
        .info()
        .then((next) => {
          if (cancelled) return;
          setInfo(next);
          timer = window.setTimeout(load, next.ready ? 30000 : 2000);
        })
        .catch(() => {
          if (!cancelled) timer = window.setTimeout(load, 5000);
        });
    };
    load();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);
  return info;
}

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function Logo() {
  return (
    <svg className="logo" viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
      <circle cx="12" cy="12" r="10" fill="currentColor" />
      <circle cx="12" cy="12" r="5" fill="none" stroke="var(--bg)" strokeWidth="2" />
      <circle cx="12" cy="12" r="1.75" fill="var(--bg)" />
    </svg>
  );
}

function Breadcrumb({ route, go }: Pick<Nav, "route" | "go">) {
  const crumbs: { label: string; to: Route; mono?: boolean }[] = [{ label: "Overview", to: {} }];
  if (route.kind) crumbs.push({ label: kindInfo(route.kind).title, to: { kind: route.kind } });
  if (route.kind && route.name) crumbs.push({ label: route.name, to: route, mono: true });
  return (
    <nav className="breadcrumb" aria-label="Breadcrumb">
      {crumbs.map((c, i) => {
        const last = i === crumbs.length - 1;
        return (
          <Fragment key={c.label + i}>
            <span className="slash" aria-hidden="true">
              /
            </span>
            {last ? (
              <span className={`crumb current${c.mono ? " mono" : ""}`} aria-current="page">
                {c.label}
              </span>
            ) : (
              <a
                className="crumb"
                href={href(c.to)}
                onClick={(e) => {
                  e.preventDefault();
                  go(c.to);
                }}
              >
                {c.label}
              </a>
            )}
          </Fragment>
        );
      })}
    </nav>
  );
}

function Header({ route, go, info }: Pick<Nav, "route" | "go" | "info">) {
  return (
    <header className="header">
      <div className="header-inner">
        <a
          className="brand"
          href={href({})}
          onClick={(e) => {
            e.preventDefault();
            go({});
          }}
        >
          <Logo />
          <span>ghes-site-admin-operator</span>
        </a>
        <Breadcrumb route={route} go={go} />
        <div className="header-end">
          {info && (
            <>
              <Tooltip
                text={
                  <>
                    {info.ready ? "Controllers are running" : "Preflight in progress, controllers not running yet"}
                    <br />
                    v{info.version}, commit {info.commit}, built {info.buildDate}
                  </>
                }
              >
                <span className="chip live" tabIndex={0}>
                  <Dot tone={info.ready ? "ok" : "warn"} pulse={!info.ready} />
                  <span>{info.ready ? "Live" : "Starting"}</span>
                  <span className="mono live-version">v{info.version}</span>
                </span>
              </Tooltip>
              <span className="header-chips">
                <Tooltip text="Open GHES">
                  <ChipLink icon="server" href={info.ghesUrl}>
                    {host(info.ghesUrl)}
                  </ChipLink>
                </Tooltip>
              </span>
            </>
          )}
          <ThemeSwitcher />
        </div>
      </div>
    </header>
  );
}

function Shell() {
  const { route, go } = useRoute();
  const info = useInfo();
  const toast = useToast();

  const sync = useCallback(
    async (kind: Kind, name?: string) => {
      const k = kindInfo(kind);
      try {
        const accepted = await api.sync(kind, name);
        const n = accepted.names.length;
        toast(
          "ok",
          name ? `Queued ${k.label} ${name} for a sync` : n === 0 ? `No ${k.title.toLowerCase()} to sync` : `Queued ${n} ${n === 1 ? k.label : k.title.toLowerCase()} for a sync`,
        );
      } catch (e) {
        toast("danger", e instanceof Error ? e.message : String(e));
      }
    },
    [toast],
  );

  const nav: Nav = { route, go, info, sync };
  return (
    <>
      <Header route={route} go={go} info={info} />
      <main className="main">
        {route.kind && route.name ? (
          <ResourceDetail key={`${route.kind}/${route.name}`} nav={nav} kind={route.kind} name={route.name} />
        ) : route.kind ? (
          <ResourceList key={route.kind} nav={nav} kind={route.kind} />
        ) : (
          <Overview nav={nav} />
        )}
      </main>
      <footer className="footer">
        <span>
          {info ? (
            <span className="footer-meta">
              <span>v{info.version}</span>
              <span>{info.commit}</span>
              <span>built {info.buildDate}</span>
            </span>
          ) : (
            " "
          )}
        </span>
        <a href="api/openapi.json" target="_blank" rel="noreferrer">
          API <Icon name="external" size={12} />
        </a>
      </footer>
    </>
  );
}

export function App() {
  return (
    <ToastProvider>
      <Shell />
    </ToastProvider>
  );
}
