import {
    forwardRef,
    useCallback,
    useEffect,
    useImperativeHandle,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import {
    activePageIndex,
    clampZoom,
    layoutPages,
    visiblePageRange,
} from "./geometry";
import {
    PdfLoadError,
    loadPdfDocument,
    type LoadedPdf,
    type PdfDocumentInfo,
    type PdfPageInfo,
    type PdfSource,
} from "./pdf";

export type PdfPagesHandle = {
    scrollToPage(pageNumber: number): void;
};

export type PdfPagesProps = {
    source: PdfSource;
    zoom: number;
    onDocument?: (document: PdfDocumentInfo) => void;
    onActivePageChange?: (pageNumber: number) => void;
    onError?: (error: PdfLoadError) => void;
    onPageError?: (pageNumber: number, error: unknown) => void;
    renderLoading?: () => ReactNode;
    renderError?: (error: PdfLoadError) => ReactNode;
    renderPageOverlay?: (page: PdfPageInfo) => ReactNode;
    pageLabel?: (pageNumber: number) => string;
    className?: string;
    gap?: number;
    padding?: number;
    overscan?: number;
};

type LoadState =
    | { status: "loading" }
    | { status: "ready"; pdf: LoadedPdf }
    | { status: "error"; error: PdfLoadError };

const EMPTY_PAGES: PdfPageInfo[] = [];

function defaultPageLabel(pageNumber: number): string {
    return `Page ${pageNumber}`;
}

type PdfPageCanvasProps = {
    pdf: LoadedPdf;
    pageNumber: number;
    zoom: number;
    onError: (pageNumber: number, error: unknown) => void;
};

function PdfPageCanvas({ pdf, pageNumber, zoom, onError }: PdfPageCanvasProps) {
    const canvasRef = useRef<HTMLCanvasElement>(null);

    useEffect(() => {
        const canvas = canvasRef.current;
        if (canvas === null) return;
        const controller = new AbortController();
        pdf.renderPage(pageNumber, canvas, zoom, controller.signal).catch((error: unknown) => {
            if (!controller.signal.aborted) onError(pageNumber, error);
        });
        return () => {
            controller.abort();
        };
    }, [pdf, pageNumber, zoom, onError]);

    return (
        <canvas
            ref={canvasRef}
            className="poph-pdf-page__canvas"
            style={{ display: "block", width: "100%", height: "100%" }}
        />
    );
}

export const PdfPages = forwardRef<PdfPagesHandle, PdfPagesProps>(function PdfPages(
    {
        source,
        zoom,
        onDocument,
        onActivePageChange,
        onError,
        onPageError,
        renderLoading,
        renderError,
        renderPageOverlay,
        pageLabel = defaultPageLabel,
        className,
        gap = 16,
        padding = 16,
        overscan = 600,
    },
    ref,
) {
    const [state, setState] = useState<LoadState>({ status: "loading" });
    const [viewport, setViewport] = useState({ scrollTop: 0, height: 0 });
    const viewportRef = useRef(viewport);
    const containerRef = useRef<HTMLDivElement>(null);
    const lastActiveRef = useRef<number | null>(null);

    const onDocumentRef = useRef(onDocument);
    const onActivePageChangeRef = useRef(onActivePageChange);
    const onErrorRef = useRef(onError);
    const onPageErrorRef = useRef(onPageError);
    onDocumentRef.current = onDocument;
    onActivePageChangeRef.current = onActivePageChange;
    onErrorRef.current = onError;
    onPageErrorRef.current = onPageError;

    useEffect(() => {
        let active = true;
        let loaded: LoadedPdf | null = null;
        lastActiveRef.current = null;
        setState({ status: "loading" });
        viewportRef.current = { scrollTop: 0, height: 0 };
        setViewport({ scrollTop: 0, height: 0 });
        loadPdfDocument(source)
            .then((pdf) => {
                if (!active) {
                    pdf.destroy();
                    return;
                }
                loaded = pdf;
                setState({ status: "ready", pdf });
                onDocumentRef.current?.(pdf.info);
            })
            .catch((error: unknown) => {
                if (!active) return;
                const pdfError =
                    error instanceof PdfLoadError
                        ? error
                        : new PdfLoadError(
                              "damaged",
                              "The PDF file could not be read.",
                              error,
                          );
                setState({ status: "error", error: pdfError });
                onErrorRef.current?.(pdfError);
            });
        return () => {
            active = false;
            loaded?.destroy();
        };
    }, [source]);

    const readyPdf = state.status === "ready" ? state.pdf : null;
    const pages = readyPdf?.info.pages ?? EMPTY_PAGES;
    const safeZoom = clampZoom(zoom);

    const layout = useMemo(
        () => layoutPages(pages, safeZoom, gap, padding),
        [pages, safeZoom, gap, padding],
    );

    const range = useMemo(
        () =>
            visiblePageRange(
                pages,
                safeZoom,
                viewport.scrollTop,
                viewport.height,
                overscan,
                gap,
                padding,
            ),
        [pages, safeZoom, viewport.scrollTop, viewport.height, overscan, gap, padding],
    );

    const activeIndex = useMemo(
        () =>
            activePageIndex(
                pages,
                safeZoom,
                viewport.scrollTop,
                viewport.height,
                gap,
                padding,
            ),
        [pages, safeZoom, viewport.scrollTop, viewport.height, gap, padding],
    );

    const activePageNumber = pages[activeIndex]?.number ?? null;

    useEffect(() => {
        if (activePageNumber === null) return;
        if (lastActiveRef.current === activePageNumber) return;
        lastActiveRef.current = activePageNumber;
        onActivePageChangeRef.current?.(activePageNumber);
    }, [activePageNumber]);

    const syncViewport = useCallback(() => {
        const element = containerRef.current;
        if (element === null) return;
        const next = { scrollTop: element.scrollTop, height: element.clientHeight };
        if (
            viewportRef.current.scrollTop === next.scrollTop &&
            viewportRef.current.height === next.height
        ) {
            return;
        }
        viewportRef.current = next;
        setViewport(next);
    }, []);

    useEffect(() => {
        if (readyPdf === null) return;
        syncViewport();
        const element = containerRef.current;
        if (element === null) return;
        let observer: ResizeObserver | null = null;
        if (typeof ResizeObserver !== "undefined") {
            observer = new ResizeObserver(syncViewport);
            observer.observe(element);
        }
        window.addEventListener("resize", syncViewport);
        return () => {
            observer?.disconnect();
            window.removeEventListener("resize", syncViewport);
        };
    }, [readyPdf, syncViewport]);

    const handlePageError = useCallback((pageNumber: number, error: unknown) => {
        onPageErrorRef.current?.(pageNumber, error);
    }, []);

    useImperativeHandle(
        ref,
        () => ({
            scrollToPage(pageNumber: number) {
                const element = containerRef.current;
                if (element === null || readyPdf === null) return;
                const targetIndex = pages.findIndex((page) => page.number === pageNumber);
                if (targetIndex === -1) return;
                const target = layout.pages[targetIndex];
                if (target === undefined) return;
                element.scrollTop = Math.max(0, target.top - padding);
                syncViewport();
            },
        }),
        [readyPdf, pages, layout, padding, syncViewport],
    );

    if (state.status === "loading") {
        return (
            <>
                {renderLoading ? (
                    renderLoading()
                ) : (
                    <div
                        className="poph-pdf-pages__loading"
                        role="status"
                        aria-busy="true"
                    />
                )}
            </>
        );
    }

    if (state.status === "error") {
        const error = state.error;
        return (
            <>
                {renderError ? (
                    renderError(error)
                ) : (
                    <div
                        className="poph-pdf-pages__error"
                        role="alert"
                        data-error-code={error.code}
                    />
                )}
            </>
        );
    }

    const pdf = state.pdf;

    return (
        <div
            ref={containerRef}
            className={className ? `poph-pdf-pages ${className}` : "poph-pdf-pages"}
            onScroll={syncViewport}
            style={{
                overflow: "auto",
                height: "100%",
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                gap: `${gap}px`,
                padding: `${padding}px`,
                boxSizing: "border-box",
            }}
        >
            {pages.map((page, index) => {
                const pageLayout = layout.pages[index];
                const visible = index >= range.start && index <= range.end;
                const width = pageLayout?.width ?? page.width * safeZoom;
                const height = pageLayout?.height ?? page.height * safeZoom;
                return (
                    <div
                        key={page.number}
                        className="poph-pdf-page"
                        data-page-number={page.number}
                        role="group"
                        aria-label={pageLabel(page.number)}
                        style={{
                            position: "relative",
                            flex: "0 0 auto",
                            width: `${width}px`,
                            height: `${height}px`,
                            background: "#ffffff",
                        }}
                    >
                        {visible ? (
                            <PdfPageCanvas
                                pdf={pdf}
                                pageNumber={page.number}
                                zoom={safeZoom}
                                onError={handlePageError}
                            />
                        ) : null}
                        {visible && renderPageOverlay ? (
                            <div
                                className="poph-pdf-page__overlay"
                                style={{ position: "absolute", inset: 0 }}
                            >
                                {renderPageOverlay(page)}
                            </div>
                        ) : null}
                    </div>
                );
            })}
        </div>
    );
});
