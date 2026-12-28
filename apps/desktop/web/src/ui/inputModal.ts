import { t } from "../i18n";

/**
 * Lightweight, WKWebView-safe non-blocking input dialog replacing `window.prompt()`
 * (which macOS WKWebView silently suppresses in standalone Tauri apps).
 */
export interface InputModalOptions {
  title: string;
  placeholder?: string;
  initialValue?: string;
  confirmLabel?: string;
  onConfirm: (value: string) => void;
  onCancel?: () => void;
}

let activeModalBackdrop: HTMLElement | null = null;

export function openInputModal(opts: InputModalOptions): void {
  activeModalBackdrop?.remove();

  const backdrop = document.createElement("div");
  backdrop.className = "lmdoc-modal-backdrop";

  const modal = document.createElement("div");
  modal.className = "lmdoc-modal lmdoc-input-modal";
  modal.setAttribute("role", "dialog");
  modal.setAttribute("aria-modal", "true");

  const header = document.createElement("div");
  header.className = "lmdoc-modal-header";
  const titleSpan = document.createElement("span");
  titleSpan.textContent = opts.title;
  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "lmdoc-btn lmdoc-btn-xs";
  closeBtn.textContent = "×";
  header.append(titleSpan, closeBtn);

  const body = document.createElement("div");
  body.className = "lmdoc-input-modal-body";
  const input = document.createElement("input");
  input.type = "text";
  input.className = "lmdoc-find-input lmdoc-input-modal-field";
  input.value = opts.initialValue ?? "";
  input.placeholder = opts.placeholder ?? "";
  body.appendChild(input);

  const footer = document.createElement("div");
  footer.className = "lmdoc-modal-footer";
  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-btn-ghost";
  cancelBtn.textContent = t("取消", "Cancel");
  const okBtn = document.createElement("button");
  okBtn.type = "button";
  okBtn.className = "lmdoc-btn lmdoc-btn-xs lmdoc-btn-primary";
  okBtn.textContent = opts.confirmLabel ?? t("确定", "OK");
  footer.append(cancelBtn, okBtn);

  modal.append(header, body, footer);
  backdrop.appendChild(modal);
  document.body.appendChild(backdrop);
  activeModalBackdrop = backdrop;

  const cleanup = () => {
    backdrop.remove();
    if (activeModalBackdrop === backdrop) activeModalBackdrop = null;
  };

  const cancel = () => {
    cleanup();
    opts.onCancel?.();
  };

  const confirm = () => {
    const val = input.value;
    cleanup();
    opts.onConfirm(val);
  };

  closeBtn.onclick = cancel;
  cancelBtn.onclick = cancel;
  okBtn.onclick = confirm;
  backdrop.onclick = (e) => {
    if (e.target === backdrop) cancel();
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if (e.key === "Enter") {
      e.preventDefault();
      confirm();
    }
  });

  input.focus();
  input.select();
}
