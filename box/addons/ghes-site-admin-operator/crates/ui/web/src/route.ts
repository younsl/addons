import { useCallback, useEffect, useState } from "react";

import { isKind, type Kind, type Stage } from "./api";
import { isStage } from "./Migration";

export interface Route {
  kind?: Kind;
  name?: string;
  q?: string;
  state?: string;
  /** Expanded tree nodes, comma separated. */
  open?: string;
  /** The GitLab group opened on a PushMirror page. */
  group?: string;
  stage?: Stage;
}

function read(): Route {
  const params = new URLSearchParams(window.location.search);
  const kind = params.get("kind");
  const stage = params.get("stage");
  return {
    kind: isKind(kind) ? kind : undefined,
    name: (isKind(kind) && params.get("name")) || undefined,
    q: params.get("q") || undefined,
    state: params.get("state") || undefined,
    open: params.get("open") || undefined,
    group: params.get("group") || undefined,
    stage: isStage(stage) ? stage : undefined,
  };
}

export function href(route: Route): string {
  const params = new URLSearchParams();
  if (route.kind) params.set("kind", route.kind);
  if (route.kind && route.name) params.set("name", route.name);
  if (route.q) params.set("q", route.q);
  if (route.state) params.set("state", route.state);
  if (route.open) params.set("open", route.open);
  if (route.group) params.set("group", route.group);
  if (route.stage) params.set("stage", route.stage);
  const text = params.toString();
  return text ? `?${text}` : window.location.pathname;
}

export function useRoute() {
  const [route, setRoute] = useState<Route>(read);

  useEffect(() => {
    const onPop = () => setRoute(read());
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  const go = useCallback((next: Route, replace = false) => {
    const url = href(next);
    if (replace) window.history.replaceState(null, "", url);
    else window.history.pushState(null, "", url);
    setRoute(read());
    if (!replace) window.scrollTo(0, 0);
  }, []);

  return { route, go };
}
