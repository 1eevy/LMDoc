import { getLocale, t } from "../i18n";

export type EditorMode = "wysiwyg" | "markdown";
export type ZoomSetting = number | "fit";
export type ColorScheme = "light" | "dark";

export interface MenuItemSpec {
  label?: string;
  shortcut?: string;
  divider?: boolean;
  checked?: () => boolean;
  run?: () => void;
}

export interface MenuGroupSpec {
  id: string;
  label: string;
  items: MenuItemSpec[] | (() => MenuItemSpec[]);
}

export interface MenubarController {
  setDocTitle: (title: string, dirty?: boolean) => void;
  setZoomLabel: (setting: ZoomSetting) => void;
  setMode: (mode: EditorMode) => void;
  setOutlineOpen: (open: boolean) => void;
  setColorScheme: (scheme: ColorScheme) => void;
  closeAll: () => void;
  destroy: () => void;
}

export interface MenubarOptions {
  groups: MenuGroupSpec[];
  onZoomChange: (setting: ZoomSetting) => void;
  onModeChange: (mode: EditorMode) => void;
  onToggleOutline: () => void;
  onToggleColorScheme: () => void;
  onToggleLocale?: () => void;
}

const IS_MAC_PLATFORM =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);

function formatPlatformShortcut(raw?: string): string {
  if (!raw) return "";
  if (IS_MAC_PLATFORM) {
    return raw.replace(/⌘\/Ctrl\+/g, "⌘").replace(/⇧\+/g, "⇧");
  }
  return raw.replace(/⌘\/Ctrl\+/g, "Ctrl+").replace(/⇧\+/g, "Shift+");
}

/**
 * Mounts a crisp desktop menu bar (adapts to macOS traffic lights & Windows titlebar)
 * with platform-native keyboard shortcut hints, draggable document title, dual-mode switch,
 * zoom selector, language switcher, and color scheme toggle.
 */
export function mountMenubar(container: HTMLElement, opts: MenubarOptions): MenubarController {
  container.innerHTML = "";
  container.setAttribute("data-tauri-drag-region", "");

  const leftWrap = document.createElement("div");
  leftWrap.className = "lmdoc-menubar-left";

  let openMenuId: string | null = null;
  const dropdowns = new Map<
    string,
    { trigger: HTMLButtonElement; menu: HTMLDivElement; items: MenuItemSpec[] | (() => MenuItemSpec[]) }
  >();

  const closeAll = () => {
    openMenuId = null;
    for (const { trigger, menu } of dropdowns.values()) {
      trigger.classList.remove("is-open");
      menu.style.display = "none";
    }
  };

  const renderMenuItems = (menuEl: HTMLDivElement, items: MenuItemSpec[]) => {
    menuEl.innerHTML = "";
    for (const item of items) {
      if (item.divider) {
        const sep = document.createElement("div");
        sep.className = "lmdoc-menu-divider";
        menuEl.appendChild(sep);
        continue;
      }
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "lmdoc-menu-item";
      const isChecked = item.checked ? item.checked() : false;
      const checkSpan = document.createElement("span");
      checkSpan.className = "lmdoc-menu-check";
      checkSpan.textContent = isChecked ? "✓" : "";

      const labelSpan = document.createElement("span");
      labelSpan.className = "lmdoc-menu-label";
      labelSpan.textContent = item.label ?? "";

      const keySpan = document.createElement("span");
      keySpan.className = "lmdoc-menu-shortcut";
      keySpan.textContent = formatPlatformShortcut(item.shortcut);

      btn.append(checkSpan, labelSpan, keySpan);
      btn.onmousedown = (e) => {
        e.preventDefault();
        closeAll();
        item.run?.();
      };
      menuEl.appendChild(btn);
    }
  };

  const openMenu = (id: string) => {
    closeAll();
    const entry = dropdowns.get(id);
    if (!entry) return;
    const resolvedItems = typeof entry.items === "function" ? entry.items() : entry.items;
    renderMenuItems(entry.menu, resolvedItems);
    entry.trigger.classList.add("is-open");
    entry.menu.style.display = "block";
    openMenuId = id;
  };

  for (const group of opts.groups) {
    const itemWrap = document.createElement("div");
    itemWrap.className = "lmdoc-menu-group";

    const trigger = document.createElement("button");
    trigger.type = "button";
    trigger.className = "lmdoc-menu-trigger";
    trigger.textContent = group.label;
    trigger.onclick = (e) => {
      e.stopPropagation();
      if (openMenuId === group.id) {
        closeAll();
      } else {
        openMenu(group.id);
      }
    };
    trigger.onmouseenter = () => {
      if (openMenuId && openMenuId !== group.id) {
        openMenu(group.id);
      }
    };

    const menu = document.createElement("div");
    menu.className = "lmdoc-menu-dropdown";
    menu.style.display = "none";

    dropdowns.set(group.id, { trigger, menu, items: group.items });
    itemWrap.append(trigger, menu);
    leftWrap.appendChild(itemWrap);
  }

  const onDocKeydown = (e: KeyboardEvent) => {
    if (e.key === "Escape") closeAll();
  };
  document.addEventListener("click", closeAll);
  document.addEventListener("keydown", onDocKeydown);

  // Center: active document title (draggable window titlebar area)
  const titleEl = document.createElement("div");
  titleEl.className = "lmdoc-doc-title";
  titleEl.setAttribute("data-tauri-drag-region", "");
  titleEl.textContent = t("未命名文档", "Untitled Document");

  // Right: outline toggle + dual-mode switch + zoom selector + language toggle + color scheme toggle
  const rightWrap = document.createElement("div");
  rightWrap.className = "lmdoc-menubar-right";

  const outlineToggle = document.createElement("button");
  outlineToggle.type = "button";
  outlineToggle.className = "lmdoc-menubar-icon-btn";
  outlineToggle.textContent = t("目录", "Outline");
  outlineToggle.title = t(
    "展开/收起文档章节目录 (⌘/Ctrl+\\)",
    "Toggle Document Outline (⌘/Ctrl+\\)"
  );
  outlineToggle.onclick = () => opts.onToggleOutline();

  const modeSwitch = document.createElement("div");
  modeSwitch.className = "lmdoc-mode-switch";
  const wysiwygBtn = document.createElement("button");
  wysiwygBtn.type = "button";
  wysiwygBtn.className = "lmdoc-mode-btn is-active";
  wysiwygBtn.textContent = t("精排视图", "WYSIWYG");
  wysiwygBtn.title = t(
    "Word A4 所见即所得精排模式 (⌘/Ctrl+/)",
    "Word A4 WYSIWYG Layout Mode (⌘/Ctrl+/)"
  );
  wysiwygBtn.onclick = () => opts.onModeChange("wysiwyg");

  const mdBtn = document.createElement("button");
  mdBtn.type = "button";
  mdBtn.className = "lmdoc-mode-btn";
  mdBtn.textContent = "Markdown";
  mdBtn.title = t(
    "规范 Markdown 源码编辑模式 (⌘/Ctrl+/)",
    "Markdown Source Mode (⌘/Ctrl+/)"
  );
  mdBtn.onclick = () => opts.onModeChange("markdown");

  modeSwitch.append(wysiwygBtn, mdBtn);

  const zoomSelect = document.createElement("select");
  zoomSelect.className = "lmdoc-zoom-select";
  zoomSelect.title = t("缩放比例 / 全宽适应窗口", "Zoom / Fit Width");
  const zoomOptions: [string, string][] = [
    ["75", "75%"],
    ["90", "90%"],
    ["100", "100%"],
    ["115", "115%"],
    ["125", "125%"],
    ["fit", t("全宽", "Fit")],
  ];
  for (const [val, label] of zoomOptions) {
    const opt = document.createElement("option");
    opt.value = val;
    opt.textContent = label;
    if (val === "100") opt.selected = true;
    zoomSelect.appendChild(opt);
  }
  zoomSelect.onchange = () => {
    const val = zoomSelect.value;
    opts.onZoomChange(val === "fit" ? "fit" : Number(val));
  };

  const langBtn = document.createElement("button");
  langBtn.type = "button";
  langBtn.className = "lmdoc-menubar-icon-btn";
  langBtn.textContent = getLocale() === "en-US" ? "中文" : "EN";
  langBtn.title =
    getLocale() === "en-US" ? "切换界面语言为简体中文" : "Switch interface language to English";
  langBtn.setAttribute("aria-label", langBtn.title);
  langBtn.onclick = () => opts.onToggleLocale?.();

  const MOON_ICON =
    `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>`;
  const SUN_ICON =
    `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>`;

  const schemeBtn = document.createElement("button");
  schemeBtn.type = "button";
  schemeBtn.className = "lmdoc-menubar-icon-btn lmdoc-scheme-btn";
  schemeBtn.innerHTML = MOON_ICON;
  schemeBtn.title = t("切换到深色模式", "Switch to Dark Mode");
  schemeBtn.setAttribute("aria-label", schemeBtn.title);
  schemeBtn.onclick = () => opts.onToggleColorScheme();

  rightWrap.append(outlineToggle, modeSwitch, zoomSelect, langBtn, schemeBtn);
  container.append(leftWrap, titleEl, rightWrap);

  return {
    setDocTitle(title: string, dirty = false) {
      titleEl.textContent = `${title || t("未命名文档", "Untitled Document")}${dirty ? " •" : ""}`;
    },
    setZoomLabel(setting: ZoomSetting) {
      zoomSelect.value = setting === "fit" ? "fit" : String(setting);
    },
    setMode(mode: EditorMode) {
      wysiwygBtn.classList.toggle("is-active", mode === "wysiwyg");
      mdBtn.classList.toggle("is-active", mode === "markdown");
    },
    setOutlineOpen(open: boolean) {
      outlineToggle.classList.toggle("is-active", open);
    },
    setColorScheme(scheme: ColorScheme) {
      schemeBtn.innerHTML = scheme === "dark" ? SUN_ICON : MOON_ICON;
      const tip =
        scheme === "dark"
          ? t("切换到浅色模式", "Switch to Light Mode")
          : t("切换到深色模式", "Switch to Dark Mode");
      schemeBtn.title = tip;
      schemeBtn.setAttribute("aria-label", tip);
      schemeBtn.classList.toggle("is-active", scheme === "dark");
    },
    closeAll,
    destroy() {
      document.removeEventListener("click", closeAll);
      document.removeEventListener("keydown", onDocKeydown);
    },
  };
}
