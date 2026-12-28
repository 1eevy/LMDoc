export type Locale = "zh-CN" | "en-US";

const LOCALE_STORAGE_KEY = "lmdoc_locale_v1";

let currentLocale: Locale = loadInitialLocale();
const listeners = new Set<(locale: Locale) => void>();

function loadInitialLocale(): Locale {
  try {
    const saved = window.localStorage.getItem(LOCALE_STORAGE_KEY);
    if (saved === "en-US" || saved === "zh-CN") {
      return saved;
    }
  } catch {
    // Ignore storage errors (e.g., SSR/tests)
  }
  return "zh-CN";
}

export function getLocale(): Locale {
  return currentLocale;
}

export function isEnglish(): boolean {
  return currentLocale === "en-US";
}

export function setLocale(next: Locale): void {
  if (next === currentLocale) return;
  currentLocale = next;
  try {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, next);
  } catch {
    // Ignore storage errors
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = next;
  }
  for (const fn of Array.from(listeners)) {
    fn(next);
  }
}

export function toggleLocale(): Locale {
  const next: Locale = currentLocale === "zh-CN" ? "en-US" : "zh-CN";
  setLocale(next);
  return next;
}

export function onLocaleChange(fn: (locale: Locale) => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

/**
 * Returns the Chinese (`zh-CN`) or English (`en-US`) string for the active locale.
 */
export function t(zh: string, en: string): string {
  return currentLocale === "en-US" ? en : zh;
}

const BUILTIN_THEME_EN_NAMES: Record<string, string> = {
  academic: "Academic Paper",
  official: "Official Document",
  tech_report: "Technical Report",
};

/**
 * Localizes built-in theme names when English UI is active, while preserving
 * user-customized theme names verbatim.
 */
export function localizeThemeName(id: string, rawName: string): string {
  if (currentLocale !== "en-US") return rawName;
  if (id === "academic" && rawName === "学术论文") return BUILTIN_THEME_EN_NAMES.academic;
  if (id === "official" && rawName === "标准公文") return BUILTIN_THEME_EN_NAMES.official;
  if (id === "tech_report" && rawName === "技术报告") return BUILTIN_THEME_EN_NAMES.tech_report;
  return rawName;
}
