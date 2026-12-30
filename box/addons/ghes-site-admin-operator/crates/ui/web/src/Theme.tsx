import { useState } from "react";

import { Icon } from "./ui";

type Mode = "system" | "light" | "dark";

const KEY = "ghes-site-admin-operator-theme";
const MODES: { mode: Mode; icon: string; label: string }[] = [
  { mode: "system", icon: "monitor", label: "System theme" },
  { mode: "light", icon: "sun", label: "Light theme" },
  { mode: "dark", icon: "moon", label: "Dark theme" },
];

function stored(): Mode {
  try {
    const value = window.localStorage.getItem(KEY);
    return value === "dark" || value === "light" ? value : "system";
  } catch {
    return "system";
  }
}

// System mode sets no attribute, so the prefers-color-scheme media query in
// the stylesheet follows the OS live.
function apply(mode: Mode) {
  if (mode === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = mode;
}

export function applyStoredTheme() {
  apply(stored());
}

export function ThemeSwitcher() {
  const [mode, setMode] = useState<Mode>(stored);

  const choose = (next: Mode) => {
    apply(next);
    try {
      if (next === "system") window.localStorage.removeItem(KEY);
      else window.localStorage.setItem(KEY, next);
    } catch {
      // The choice still holds for this page view.
    }
    setMode(next);
  };

  return (
    <div className="theme-switcher" role="radiogroup" aria-label="Theme">
      {MODES.map((m) => (
        <button
          key={m.mode}
          type="button"
          role="radio"
          aria-checked={mode === m.mode}
          aria-label={m.label}
          className={mode === m.mode ? "active" : undefined}
          onClick={() => choose(m.mode)}
        >
          <Icon name={m.icon} size={14} />
        </button>
      ))}
    </div>
  );
}
