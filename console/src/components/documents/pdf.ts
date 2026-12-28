import type { PDFDocumentLoadingTask, PDFDocumentProxy } from "pdfjs-dist";
import { clampZoom, normalizeRotation, type Rotation } from "./geometry";

export type PdfSource = Uint8Array | ArrayBuffer | string;

export type PdfLoadErrorCode = "encrypted" | "damaged" | "not_pdf";

export type PdfPageInfo = {
  number: number;
  width: number;
  height: number;
  rotation: Rotation;
};

export type PdfDocumentInfo = {
  pageCount: number;
  pages: PdfPageInfo[];
};

export type LoadedPdf = {
  info: PdfDocumentInfo;
  renderPage(
    pageNumber: number,
    canvas: HTMLCanvasElement,
    zoom: number,
    signal?: AbortSignal,
  ): Promise<void>;
  destroy(): void;
};

export class PdfLoadError extends Error {
  readonly code: PdfLoadErrorCode;
  readonly cause: unknown;

  constructor(code: PdfLoadErrorCode, message: string, cause: unknown = null) {
    super(message);
    this.name = "PdfLoadError";
    this.code = code;
    this.cause = cause;
  }
}

type BinaryDataRequest = { kind: string; filename: string };

function basename(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash === -1 ? path : path.slice(slash + 1);
}

function byFilename(entries: Record<string, string>): Record<string, string> {
  const result: Record<string, string> = {};
  for (const [path, url] of Object.entries(entries)) {
    result[basename(path)] = url;
  }
  return result;
}

const CMAP_URLS = byFilename(
  import.meta.glob<string>("/node_modules/pdfjs-dist/cmaps/*.bcmap", {
    query: "?url",
    import: "default",
    eager: true,
    exhaustive: true,
  }),
);

const STANDARD_FONT_URLS = byFilename(
  import.meta.glob<string>(
    ["/node_modules/pdfjs-dist/standard_fonts/*.pfb", "/node_modules/pdfjs-dist/standard_fonts/*.ttf"],
    {
      query: "?url",
      import: "default",
      eager: true,
      exhaustive: true,
    },
  ),
);

function decoderBaseUrl(): string {
  return import.meta.env.DEV ? "/node_modules/pdfjs-dist/wasm/" : "/";
}

function assetUrl(kind: string, filename: string): string | null {
  if (kind === "cMapUrl") return CMAP_URLS[filename] ?? null;
  if (kind === "standardFontDataUrl") return STANDARD_FONT_URLS[filename] ?? null;
  return null;
}

class BundledBinaryDataFactory {
  async fetch({ kind, filename }: BinaryDataRequest): Promise<Uint8Array> {
    const url = assetUrl(kind, filename);
    if (url === null) throw new Error(`Missing PDF asset: ${kind}/${filename}`);
    const response = await fetch(url);
    if (!response.ok) throw new Error(`Failed to load PDF asset: ${filename}`);
    return new Uint8Array(await response.arrayBuffer());
  }
}

type PdfJsModule = typeof import("pdfjs-dist");

let pdfjsPromise: Promise<PdfJsModule> | null = null;

async function loadPdfJs(): Promise<PdfJsModule> {
  if (pdfjsPromise === null) {
    pdfjsPromise = (async () => {
      const pdfjs = await import("pdfjs-dist");
      const worker = await import("pdfjs-dist/build/pdf.worker.min.mjs?url");
      pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
      return pdfjs;
    })();
    pdfjsPromise.catch(() => {
      pdfjsPromise = null;
    });
  }
  return pdfjsPromise;
}

function hasPdfHeader(bytes: Uint8Array): boolean {
  const snippet = new TextDecoder("latin1").decode(bytes.subarray(0, 1024));
  return snippet.includes("%PDF-");
}

async function readBytes(source: PdfSource): Promise<Uint8Array> {
  if (typeof source === "string") {
    let response: Response;
    try {
      response = await fetch(source);
    } catch (error) {
      throw new PdfLoadError("damaged", "The PDF file could not be downloaded.", error);
    }
    if (!response.ok) {
      throw new PdfLoadError(
        "damaged",
        `The PDF file could not be downloaded (${response.status}).`,
      );
    }
    return new Uint8Array(await response.arrayBuffer());
  }
  if (source instanceof Uint8Array) return new Uint8Array(source);
  return new Uint8Array(source.slice(0));
}

function mapLoadError(error: unknown): PdfLoadError {
  if (error instanceof PdfLoadError) return error;
  const name = error instanceof Error ? error.name : "";
  const message = error instanceof Error ? error.message : "";
  if (name === "PasswordException") {
    return new PdfLoadError("encrypted", "The PDF file is protected by a password.", error);
  }
  if (
    name === "InvalidPDFException" ||
    name === "FormatError" ||
    name === "XRefParseException"
  ) {
    return new PdfLoadError("damaged", "The PDF file is damaged or invalid.", error);
  }
  return new PdfLoadError("damaged", message || "The PDF file could not be read.", error);
}

const MAX_CANVAS_PIXELS = 8_000_000;

function canvasPixelRatio(cssWidth: number, cssHeight: number): number {
  const device =
    typeof window !== "undefined" &&
    Number.isFinite(window.devicePixelRatio) &&
    window.devicePixelRatio > 0
      ? window.devicePixelRatio
      : 1;
  const area = Math.max(1, cssWidth * cssHeight);
  const allowed = Math.sqrt(MAX_CANVAS_PIXELS / area);
  return Math.max(0.25, Math.min(device, allowed));
}

export async function loadPdfDocument(source: PdfSource): Promise<LoadedPdf> {
  const bytes = await readBytes(source);
  if (!hasPdfHeader(bytes)) {
    throw new PdfLoadError("not_pdf", "The file is not a PDF.");
  }
  const pdfjs = await loadPdfJs();
  let task: PDFDocumentLoadingTask;
  try {
    task = pdfjs.getDocument({
      data: bytes,
      useWasm: false,
      useWorkerFetch: false,
      disableFontFace: true,
      useSystemFonts: false,
      wasmUrl: decoderBaseUrl(),
      BinaryDataFactory: BundledBinaryDataFactory,
      verbosity: 0,
    });
  } catch (error) {
    throw mapLoadError(error);
  }
  let pdfDocument: PDFDocumentProxy;
  try {
    pdfDocument = await task.promise;
  } catch (error) {
    void task.destroy().catch(() => {});
    throw mapLoadError(error);
  }
  try {
    const pages: PdfPageInfo[] = [];
    for (let number = 1; number <= pdfDocument.numPages; number += 1) {
      const page = await pdfDocument.getPage(number);
      const viewport = page.getViewport({ scale: 1 });
      pages.push({
        number,
        width: viewport.width,
        height: viewport.height,
        rotation: normalizeRotation(page.rotate),
      });
    }
    const info: PdfDocumentInfo = { pageCount: pages.length, pages };
    return {
      info,
      async renderPage(pageNumber, canvas, zoom, signal) {
        if (signal?.aborted) return;
        const page = await pdfDocument.getPage(pageNumber);
        if (signal?.aborted) return;
        const viewport = page.getViewport({ scale: clampZoom(zoom) });
        const ratio = canvasPixelRatio(viewport.width, viewport.height);
        canvas.width = Math.max(1, Math.round(viewport.width * ratio));
        canvas.height = Math.max(1, Math.round(viewport.height * ratio));
        const renderTask = page.render({
          canvas,
          viewport,
          transform: [ratio, 0, 0, ratio, 0, 0],
          background: "#ffffff",
        });
        const cancel = (): void => {
          renderTask.cancel();
        };
        signal?.addEventListener("abort", cancel, { once: true });
        try {
          await renderTask.promise;
        } catch (error) {
          if (!signal?.aborted) throw error;
        } finally {
          signal?.removeEventListener("abort", cancel);
        }
      },
      destroy() {
        void task.destroy().catch(() => {});
      },
    };
  } catch (error) {
    void task.destroy().catch(() => {});
    throw mapLoadError(error);
  }
}
