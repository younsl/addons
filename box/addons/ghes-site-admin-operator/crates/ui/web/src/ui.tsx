import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

import type { Activity, State, Tone } from "./api";

const PATHS: Record<string, ReactNode> = {
  sun: (
    <>
      <circle cx="8" cy="8" r="3" />
      <path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M3.4 12.6l1.1-1.1M11.5 4.5l1.1-1.1" />
    </>
  ),
  moon: <path d="M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7z" />,
  monitor: (
    <>
      <rect x="1.5" y="2.5" width="13" height="9" rx="1.5" />
      <path d="M5.5 14h5M8 11.5V14" />
    </>
  ),
  tree: (
    <>
      <path d="M3 2.5v9.5a1 1 0 0 0 1 1h3M3 7h4" />
      <rect x="9" y="5" width="5" height="4" rx="1" />
      <rect x="9" y="11" width="5" height="4" rx="1" />
    </>
  ),
  sync: (
    <>
      <path d="M13.5 6.5A5.5 5.5 0 0 0 3.2 4.8M2.5 9.5a5.5 5.5 0 0 0 10.3 1.7" />
      <path d="M3 2v3h3M13 14v-3h-3" />
    </>
  ),
  lock: (
    <>
      <rect x="3" y="7" width="10" height="7" rx="1.5" />
      <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
    </>
  ),
  search: (
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5 14 14" />
    </>
  ),
  chevron: <path d="m6 3.5 4.5 4.5L6 12.5" />,
  server: (
    <>
      <rect x="2" y="2.5" width="12" height="4.5" rx="1" />
      <rect x="2" y="9" width="12" height="4.5" rx="1" />
      <path d="M4.5 4.75h.01M4.5 11.25h.01" />
    </>
  ),
  tag: (
    <>
      <path d="M2 2.5v4.6l6.9 6.9 5.1-5.1L7.1 2H2.5z" />
      <path d="M5 5h.01" />
    </>
  ),
  clock: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 4.5V8l2.5 1.5" />
    </>
  ),
  copy: (
    <>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M10.5 5.5V3.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2" />
    </>
  ),
  check: <path d="m3 8.5 3 3 7-7" />,
  alert: (
    <>
      <path d="M8 2 1.5 13.5h13z" />
      <path d="M8 6.5v3M8 11.5h.01" />
    </>
  ),
  dot: <circle cx="8" cy="8" r="2" />,
  close: <path d="m4 4 8 8M12 4l-8 8" />,
  external: <path d="M6.5 3H3v10h10V9.5M9 2.5h4.5V7M13.5 2.5 7.5 8.5" />,
  git: (
    <>
      <circle cx="4.5" cy="4" r="1.5" />
      <circle cx="4.5" cy="12" r="1.5" />
      <circle cx="11.5" cy="6" r="1.5" />
      <path d="M4.5 5.5v5M11.5 7.5c0 2-2 2.5-5.5 3.5" />
    </>
  ),
};

export function Icon({ name, size = 16 }: { name: string; size?: number }) {
  return (
    <svg
      className="icon"
      viewBox="0 0 16 16"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {PATHS[name]}
    </svg>
  );
}

const STATE_TONE: Record<State, Tone> = {
  ready: "ok",
  waiting: "warn",
  failed: "danger",
  pending: "idle",
  deleting: "idle",
};

export const STATE_LABEL: Record<State, string> = {
  ready: "Ready",
  waiting: "Waiting",
  failed: "Failed",
  pending: "Pending",
  deleting: "Deleting",
};

export function stateTone(state: State): Tone {
  return STATE_TONE[state];
}

export function Dot({ tone, pulse }: { tone: Tone; pulse?: boolean }) {
  return <span className={`dot dot-${tone}${pulse ? " dot-pulse" : ""}`} aria-hidden="true" />;
}

export function Spinner() {
  return <span className="spinner" aria-hidden="true" />;
}

const TIP_GAP = 8;
const TIP_MARGIN = 8;

export function Tooltip({ text, children, wide }: { text: ReactNode; children: ReactNode; wide?: boolean }) {
  const id = useId();
  const anchor = useRef<HTMLSpanElement>(null);
  const bubble = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null);

  const place = useCallback(() => {
    const a = anchor.current?.getBoundingClientRect();
    const b = bubble.current?.getBoundingClientRect();
    if (!a || !b) return;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    const above = a.top - TIP_GAP - b.height;
    const top = above >= TIP_MARGIN || a.bottom + TIP_GAP + b.height > vh - TIP_MARGIN ? Math.max(TIP_MARGIN, above) : a.bottom + TIP_GAP;
    const left = Math.min(Math.max(TIP_MARGIN, a.left + a.width / 2 - b.width / 2), vw - b.width - TIP_MARGIN);
    setPos({ top, left });
  }, []);

  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    place();
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [open, place]);

  return (
    <span
      ref={anchor}
      className="tip"
      aria-describedby={open ? id : undefined}
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
    >
      {children}
      {open &&
        createPortal(
          <span
            ref={bubble}
            id={id}
            className={`tip-bubble${wide ? " tip-wide" : ""}${pos ? " tip-shown" : ""}`}
            role="tooltip"
            style={pos ?? undefined}
          >
            {text}
          </span>,
          document.body,
        )}
    </span>
  );
}

function ago(iso: string, now: number): string {
  const seconds = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  if (seconds < 10) return "just now";
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `${hours}h ago`;
  return `${Math.round(hours / 24)}d ago`;
}

function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

export function TimeAgo({ iso, empty = "Never" }: { iso?: string; empty?: string }) {
  const now = useNow();
  if (!iso || Number.isNaN(Date.parse(iso))) return <span className="muted">{empty}</span>;
  return (
    <Tooltip text={new Date(iso).toLocaleString()}>
      <time dateTime={iso} tabIndex={0}>
        {ago(iso, now)}
      </time>
    </Tooltip>
  );
}

export function Chip({ icon, children }: { icon: string; children: ReactNode }) {
  return (
    <span className="chip">
      <Icon name={icon} size={14} />
      <span>{children}</span>
    </span>
  );
}

export function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false);
  const copy = (e: MouseEvent) => {
    e.stopPropagation();
    void navigator.clipboard?.writeText(value).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    });
  };
  return (
    <button type="button" className="copy" aria-label={label} onClick={copy}>
      <Icon name={copied ? "check" : "copy"} size={14} />
    </button>
  );
}

export function Search({
  value,
  onChange,
  placeholder,
  error,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  error?: string;
}) {
  const [draft, setDraft] = useState(value);
  const committed = useRef(value);

  useEffect(() => {
    if (value !== committed.current) {
      committed.current = value;
      setDraft(value);
    }
  }, [value]);

  useEffect(() => {
    if (draft === committed.current) return;
    const timer = window.setTimeout(() => {
      committed.current = draft;
      onChange(draft);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [draft, onChange]);

  return (
    <div className="search-wrap">
      <label className={`search${error ? " search-error" : ""}`}>
        <Icon name="search" />
        <input
          type="search"
          value={draft}
          placeholder={placeholder}
          aria-label={placeholder}
          aria-invalid={error ? true : undefined}
          onChange={(e) => setDraft(e.target.value)}
        />
        <kbd>/re/</kbd>
      </label>
      {error && <p className="field-error">{error}</p>}
    </div>
  );
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: { value: T; label: string; count?: number; tone?: Tone }[];
  value: T;
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={o.value === value ? "active" : undefined}
          onClick={() => onChange(o.value)}
        >
          {o.tone && <Dot tone={o.tone} />}
          {o.label}
          {o.count !== undefined && <span className="segmented-count">{o.count}</span>}
        </button>
      ))}
    </div>
  );
}

export function StatusBar({ parts }: { parts: { tone: Tone; value: number }[] }) {
  const total = parts.reduce((sum, p) => sum + p.value, 0);
  return (
    <div className="status-bar" aria-hidden="true">
      {total === 0 ? (
        <span className="seg seg-empty" style={{ flexGrow: 1 }} />
      ) : (
        parts
          .filter((p) => p.value > 0)
          .map((p) => <span key={p.tone} className={`seg seg-${p.tone}`} style={{ flexGrow: p.value }} />)
      )}
    </div>
  );
}

export function Modal({
  heading,
  children,
  confirm,
  onConfirm,
  onClose,
}: {
  heading: string;
  children: ReactNode;
  confirm: string;
  onConfirm: () => void;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    dialog.current?.querySelector<HTMLButtonElement>("button.primary")?.focus();
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      previous?.focus();
    };
  }, [onClose]);

  // A portal still bubbles React events to its owner, which may be a clickable card.
  return createPortal(
    <div
      className="overlay"
      onClick={(e) => {
        e.stopPropagation();
        onClose();
      }}
      onKeyDown={(e) => e.stopPropagation()}
    >
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="modal-title"
        ref={dialog}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-body">
          <h2 id="modal-title">{heading}</h2>
          {children}
        </div>
        <div className="modal-actions">
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="button primary"
            onClick={() => {
              onConfirm();
              onClose();
            }}
          >
            {confirm}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

type ToastTone = "ok" | "danger";
interface Toast {
  id: number;
  tone: ToastTone;
  text: string;
}

const ToastContext = createContext<(tone: ToastTone, text: string) => void>(() => {});

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const next = useRef(0);
  const push = useCallback((tone: ToastTone, text: string) => {
    const id = next.current++;
    setToasts((list) => [...list.slice(-3), { id, tone, text }]);
    window.setTimeout(() => setToasts((list) => list.filter((t) => t.id !== id)), 4000);
  }, []);
  return (
    <ToastContext.Provider value={push}>
      {children}
      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`toast toast-${t.tone}`}>
            <Icon name={t.tone === "ok" ? "check" : "alert"} />
            <span>{t.text}</span>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast() {
  return useContext(ToastContext);
}

export function activityLabel(activity: Activity): string | undefined {
  if (activity.phase === "queued") return "Queued";
  if (activity.phase === "running") return "Syncing";
  return undefined;
}

export function SyncButton({
  activity,
  allowed,
  onSync,
  label,
  variant = "button",
}: {
  activity?: Activity;
  allowed: boolean;
  onSync: () => void;
  label: string;
  variant?: "button" | "primary" | "icon";
}) {
  const busy = activity ? activityLabel(activity) : undefined;
  const click = (e: MouseEvent) => {
    e.stopPropagation();
    if (allowed && !busy) onSync();
  };
  const stop = (e: KeyboardEvent) => e.stopPropagation();
  const className = variant === "icon" ? "icon-button" : `button${variant === "primary" ? " primary" : ""}`;

  if (!allowed) {
    return (
      <Tooltip text="Manual sync is turned off on this operator">
        <button type="button" className={className} aria-disabled="true" aria-label={label} onClick={(e) => e.stopPropagation()} onKeyDown={stop}>
          <Icon name="lock" size={14} />
          {variant !== "icon" && <span>Sync</span>}
        </button>
      </Tooltip>
    );
  }
  return (
    <button type="button" className={className} aria-label={label} aria-busy={busy ? true : undefined} disabled={Boolean(busy)} onClick={click} onKeyDown={stop}>
      {busy ? <Spinner /> : <Icon name="sync" size={14} />}
      {variant !== "icon" && <span>{busy ?? label}</span>}
    </button>
  );
}

/** A clickable card or row that may hold its own buttons. */
export function LinkBox({
  href,
  onOpen,
  className,
  children,
  label,
}: {
  href: string;
  onOpen: () => void;
  className: string;
  children: ReactNode;
  label: string;
}) {
  const open = (e: MouseEvent | KeyboardEvent) => {
    if ("metaKey" in e && (e.metaKey || e.ctrlKey)) {
      window.open(href, "_blank", "noopener");
      return;
    }
    onOpen();
  };
  return (
    <div
      role="link"
      tabIndex={0}
      aria-label={label}
      className={className}
      onClick={open}
      onKeyDown={(e) => {
        if (e.key === "Enter") open(e);
      }}
    >
      {children}
    </div>
  );
}
