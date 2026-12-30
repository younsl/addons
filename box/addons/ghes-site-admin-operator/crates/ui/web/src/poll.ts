import { useCallback, useEffect, useRef, useState } from "react";

import { ApiError } from "./api";

const SLOW = 5000;
const FAST = 1500;

export interface Polled<T> {
  data?: T;
  error?: ApiError;
  loading: boolean;
  refresh: () => void;
}

export function usePoll<T>(load: () => Promise<T>, key: string, fast: (data: T) => boolean): Polled<T> {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<ApiError>();
  const [loading, setLoading] = useState(true);
  const [tick, setTick] = useState(0);
  const loadRef = useRef(load);
  const fastRef = useRef(fast);
  loadRef.current = load;
  fastRef.current = fast;

  useEffect(() => {
    setData(undefined);
    setError(undefined);
    setLoading(true);
  }, [key]);

  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    loadRef
      .current()
      .then((next) => {
        if (cancelled) return;
        setData(next);
        setError(undefined);
        timer = window.setTimeout(() => setTick((t) => t + 1), fastRef.current(next) ? FAST : SLOW);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        setError(e instanceof ApiError ? e : new ApiError(0, String(e)));
        timer = window.setTimeout(() => setTick((t) => t + 1), SLOW);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [key, tick]);

  const refresh = useCallback(() => setTick((t) => t + 1), []);
  return { data, error, loading, refresh };
}
