import { invoke } from "@tauri-apps/api/core";

export const LMDOC_CACHE_PREFIX = "lmdoc-cache://";

interface CachedImagePayload {
  mime: string;
  base64: string;
}

const blobUrlCache = new Map<string, string>();
const dataUrlCache = new Map<string, string>();
const inflightReads = new Map<string, Promise<string | null>>();

function readBlobAsDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () => reject(reader.error ?? new Error("读取图片失败"));
    reader.readAsDataURL(blob);
  });
}

function parseDataUrl(dataUrl: string): { mime: string; base64: string } | null {
  const commaIdx = dataUrl.indexOf(",");
  if (commaIdx === -1) return null;
  const header = dataUrl.slice(0, commaIdx);
  const base64 = dataUrl.slice(commaIdx + 1);
  const mimeMatch = header.match(/^data:([^;]+);base64$/i);
  if (!mimeMatch || !base64) return null;
  return { mime: mimeMatch[1].toLowerCase(), base64 };
}

function base64ToBlob(base64: string, mime: string): Blob {
  const binary = atob(base64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mime });
}

function mimeToExt(mime: string): string {
  switch (mime.toLowerCase()) {
    case "image/jpeg":
    case "image/jpg":
      return "jpg";
    case "image/gif":
      return "gif";
    case "image/webp":
      return "webp";
    default:
      return "png";
  }
}

/**
 * Converts WebP / GIF / BMP / SVG images to PNG via an offscreen canvas
 * so exported Word (.docx) documents remain 100% compatible with MS Word & WPS.
 */
async function convertBlobToPngDataUrl(blob: Blob): Promise<string | null> {
  const objectUrl = URL.createObjectURL(blob);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = (e) => reject(e);
      el.src = objectUrl;
    });
    const width = Math.max(1, img.naturalWidth || img.width);
    const height = Math.max(1, img.naturalHeight || img.height);
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    ctx.drawImage(img, 0, 0, width, height);
    return canvas.toDataURL("image/png");
  } catch {
    return null;
  } finally {
    URL.revokeObjectURL(objectUrl);
  }
}

/**
 * Stores an image File/Blob into LMDoc's local image cache directory via Tauri IPC
 * and returns a lightweight `lmdoc-cache://<filename>` URI for the AST.
 * Falls back to a `data:` URI if running outside Tauri.
 */
export async function storeImageFileInCache(file: Blob): Promise<string> {
  const rawType = (file.type || "").toLowerCase();
  const isDirectWordSafe = rawType === "image/png" || rawType === "image/jpeg" || rawType === "image/jpg";

  let dataUrl: string | null = null;
  if (!isDirectWordSafe) {
    dataUrl = await convertBlobToPngDataUrl(file);
  }
  if (!dataUrl) {
    dataUrl = await readBlobAsDataUrl(file);
  }

  const parsed = parseDataUrl(dataUrl);
  if (!parsed) {
    throw new Error("无法解析图片数据");
  }

  const ext = mimeToExt(parsed.mime);
  try {
    const cacheUri = await invoke<string>("save_cached_image", {
      base64: parsed.base64,
      ext,
    });
    if (cacheUri && cacheUri.startsWith(LMDOC_CACHE_PREFIX)) {
      dataUrlCache.set(cacheUri, dataUrl);
      if (!blobUrlCache.has(cacheUri)) {
        const blob = base64ToBlob(parsed.base64, parsed.mime);
        blobUrlCache.set(cacheUri, URL.createObjectURL(blob));
      }
      return cacheUri;
    }
  } catch {
    // Outside Tauri runtime or IPC failure: fall back to inline data URI
  }
  return dataUrl;
}

async function fetchCachedPayload(cacheUri: string): Promise<string | null> {
  const existing = dataUrlCache.get(cacheUri);
  if (existing) return existing;

  const inflight = inflightReads.get(cacheUri);
  if (inflight) return inflight;

  const promise = (async () => {
    try {
      const payload = await invoke<CachedImagePayload>("read_cached_image", { cacheUri });
      if (!payload?.base64) return null;
      const mime = payload.mime || "image/png";
      const dataUrl = `data:${mime};base64,${payload.base64}`;
      dataUrlCache.set(cacheUri, dataUrl);
      if (!blobUrlCache.has(cacheUri)) {
        const blob = base64ToBlob(payload.base64, mime);
        blobUrlCache.set(cacheUri, URL.createObjectURL(blob));
      }
      return dataUrl;
    } catch {
      return null;
    } finally {
      inflightReads.delete(cacheUri);
    }
  })();

  inflightReads.set(cacheUri, promise);
  return promise;
}

/**
 * Resolves any image `src` into a displayable browser URL:
 * - `lmdoc-cache://...` -> in-memory `blob:` URL backed by the local cache folder
 * - `http(s)://...`, `data:...` -> returned unchanged
 */
export async function resolveImageSrcForDisplay(src: string): Promise<string | null> {
  if (!src.startsWith(LMDOC_CACHE_PREFIX)) return src;
  const cachedBlob = blobUrlCache.get(src);
  if (cachedBlob) return cachedBlob;
  await fetchCachedPayload(src);
  return blobUrlCache.get(src) ?? dataUrlCache.get(src) ?? null;
}

/**
 * Clones the editor DOM and replaces any `lmdoc-cache://` `blob:` image URLs
 * with embedded `data:image/...;base64,...` URIs so standalone HTML and PDF
 * exports are 100% self-contained.
 */
export async function resolveCachedImagesInHtml(rootEl: HTMLElement): Promise<string> {
  const clone = rootEl.cloneNode(true) as HTMLElement;
  const imgs = Array.from(clone.querySelectorAll<HTMLImageElement>("img[data-lmdoc-src]"));
  await Promise.all(
    imgs.map(async (img) => {
      const orig = img.getAttribute("data-lmdoc-src") ?? "";
      if (!orig.startsWith(LMDOC_CACHE_PREFIX)) return;
      const dataUrl = await fetchCachedPayload(orig);
      if (dataUrl) {
        img.setAttribute("src", dataUrl);
      }
    })
  );
  return clone.innerHTML;
}
