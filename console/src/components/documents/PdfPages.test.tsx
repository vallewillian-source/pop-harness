import { createRef } from "react";
import { fireEvent, render, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import { PdfPages, type PdfPagesHandle } from "./PdfPages";
import { PdfLoadError, loadPdfDocument, type LoadedPdf, type PdfPageInfo } from "./pdf";

vi.mock("./pdf", () => {
    class MockPdfLoadError extends Error {
        readonly code: string;
        readonly cause: unknown;
        constructor(code: string, message: string, cause: unknown = null) {
            super(message);
            this.name = "PdfLoadError";
            this.code = code;
            this.cause = cause;
        }
    }
    return {
        loadPdfDocument: vi.fn(),
        PdfLoadError: MockPdfLoadError,
    };
});

const SOURCE = "/files/proposal.pdf";

function makePages(sizes: Array<{ width: number; height: number; rotation?: 0 | 90 | 180 | 270 }>) {
    return sizes.map((size, index): PdfPageInfo => ({
        number: index + 1,
        width: size.width,
        height: size.height,
        rotation: size.rotation ?? 0,
    }));
}

type RenderPage = (
    pageNumber: number,
    canvas: HTMLCanvasElement,
    zoom: number,
    signal?: AbortSignal,
) => Promise<void>;

function makePdf(
    pages: PdfPageInfo[],
    renderPage?: RenderPage,
): { pdf: LoadedPdf; destroy: Mock<() => void>; render: Mock<RenderPage> } {
    const destroy = vi.fn<() => void>();
    const render = vi.fn<RenderPage>(
        renderPage ??
            ((_pageNumber, _canvas, _zoom, _signal) => Promise.resolve()),
    );
    const pdf: LoadedPdf = {
        info: { pageCount: pages.length, pages },
        renderPage: render,
        destroy,
    };
    return { pdf, destroy, render };
}

function loadWith(pdf: LoadedPdf): void {
    vi.mocked(loadPdfDocument).mockResolvedValue(pdf);
}

function scrollContainer(container: HTMLElement): HTMLElement {
    const element = container.querySelector(".poph-pdf-pages");
    if (!(element instanceof HTMLElement)) throw new Error("Missing pages container");
    return element;
}

function setViewport(
    element: HTMLElement,
    height: number,
    scrollTop: number,
): void {
    Object.defineProperty(element, "clientHeight", {
        configurable: true,
        value: height,
    });
    element.scrollTop = scrollTop;
    fireEvent.scroll(element);
}

beforeEach(() => {
    vi.mocked(loadPdfDocument).mockReset();
});

describe("PdfPages", () => {
    it("loads the document and draws only the visible page", async () => {
        const pages = makePages(
            Array.from({ length: 10 }, () => ({ width: 1000, height: 1000 })),
        );
        const { pdf, render: renderPageMock } = makePdf(pages);
        loadWith(pdf);
        const onDocument = vi.fn();
        const { container } = render(
            <PdfPages source={SOURCE} zoom={1} onDocument={onDocument} />,
        );
        await waitFor(() => {
            expect(container.querySelectorAll(".poph-pdf-page")).toHaveLength(10);
        });
        expect(loadPdfDocument).toHaveBeenCalledWith(SOURCE);
        expect(onDocument).toHaveBeenCalledWith(pdf.info);
        expect(container.querySelectorAll("canvas")).toHaveLength(1);
        const firstPage = container.querySelector('[data-page-number="1"]');
        expect(firstPage).not.toBeNull();
        expect(firstPage?.getAttribute("aria-label")).toBe("Page 1");
        expect(firstPage?.querySelector("canvas")).not.toBeNull();
        expect(container.querySelector('[data-page-number="2"] canvas')).toBeNull();
        expect(container.querySelector('[data-page-number="10"] canvas')).toBeNull();
        expect(renderPageMock).toHaveBeenCalledTimes(1);
        expect(renderPageMock.mock.calls[0]?.[0]).toBe(1);
        expect(renderPageMock.mock.calls[0]?.[2]).toBe(1);
        expect(renderPageMock.mock.calls[0]?.[1]).toBeInstanceOf(HTMLCanvasElement);
        const pageElement = firstPage as HTMLElement;
        expect(pageElement.style.width).toBe("1000px");
        expect(pageElement.style.height).toBe("1000px");
    });

    it("moves the drawn window when scrolling and aborts off-screen pages", async () => {
        const pages = makePages(
            Array.from({ length: 10 }, () => ({ width: 1000, height: 1000 })),
        );
        const { pdf, destroy, render: renderPageMock } = makePdf(pages);
        loadWith(pdf);
        const { container, unmount } = render(
            <PdfPages
                source={SOURCE}
                zoom={1}
                gap={0}
                padding={0}
                overscan={0}
            />,
        );
        await waitFor(() => {
            expect(renderPageMock).toHaveBeenCalledTimes(1);
        });
        const firstSignal = renderPageMock.mock.calls[0]?.[3];
        expect(firstSignal?.aborted).toBe(false);
        expect(container.querySelector('[data-page-number="1"] canvas')).not.toBeNull();

        const element = scrollContainer(container);
        setViewport(element, 700, 3100);
        await waitFor(() => {
            expect(container.querySelector('[data-page-number="4"] canvas')).not.toBeNull();
        });
        expect(container.querySelectorAll("canvas")).toHaveLength(1);
        expect(container.querySelector('[data-page-number="1"] canvas')).toBeNull();
        expect(firstSignal?.aborted).toBe(true);
        const pageNumbers = renderPageMock.mock.calls.map((call) => call[0]);
        expect(pageNumbers).toEqual([1, 4]);
        const fourthSignal = renderPageMock.mock.calls[1]?.[3];
        expect(fourthSignal?.aborted).toBe(false);

        unmount();
        expect(fourthSignal?.aborted).toBe(true);
        expect(destroy).toHaveBeenCalledTimes(1);
    });

    it("redraws and resizes pages when zoom changes", async () => {
        const pages = makePages([
            { width: 600, height: 800 },
            { width: 800, height: 600 },
        ]);
        const { pdf, render: renderPageMock } = makePdf(pages);
        loadWith(pdf);
        const pageLabel = (pageNumber: number) => `Sheet ${pageNumber}`;
        const { container, rerender } = render(
            <PdfPages source={SOURCE} zoom={1} pageLabel={pageLabel} />,
        );
        await waitFor(() => {
            expect(renderPageMock).toHaveBeenCalledTimes(1);
        });
        const first = container.querySelector('[data-page-number="1"]') as HTMLElement;
        expect(first.style.width).toBe("600px");
        expect(first.style.height).toBe("800px");
        expect(first.getAttribute("aria-label")).toBe("Sheet 1");
        const firstSignal = renderPageMock.mock.calls[0]?.[3];

        rerender(<PdfPages source={SOURCE} zoom={2} pageLabel={pageLabel} />);
        await waitFor(() => {
            expect(renderPageMock.mock.calls.some((call) => call[2] === 2)).toBe(true);
        });
        expect(firstSignal?.aborted).toBe(true);
        expect(first.style.width).toBe("1200px");
        expect(first.style.height).toBe("1600px");
        expect(renderPageMock.mock.calls.map((call) => call[2])).toEqual([1, 2]);
    });

    it("supports mixed and rotated page sizes", async () => {
        const pages = makePages([
            { width: 595, height: 842, rotation: 0 },
            { width: 842, height: 595, rotation: 90 },
            { width: 400, height: 300, rotation: 180 },
        ]);
        const { pdf } = makePdf(pages);
        loadWith(pdf);
        const { container } = render(<PdfPages source={SOURCE} zoom={0.5} />);
        await waitFor(() => {
            expect(container.querySelectorAll(".poph-pdf-page")).toHaveLength(3);
        });
        const sizes = Array.from(container.querySelectorAll(".poph-pdf-page")).map(
            (node) => {
                const element = node as HTMLElement;
                return [element.style.width, element.style.height];
            },
        );
        expect(sizes).toEqual([
            ["297.5px", "421px"],
            ["421px", "297.5px"],
            ["200px", "150px"],
        ]);
    });

    it("renders page overlays only for visible pages", async () => {
        const pages = makePages([
            { width: 500, height: 700 },
            { width: 500, height: 700 },
        ]);
        const { pdf } = makePdf(pages);
        loadWith(pdf);
        const renderOverlay = vi.fn((page: PdfPageInfo) => (
            <div data-overlay={page.number} data-rotation={page.rotation} />
        ));
        const { container } = render(
            <PdfPages
                source={SOURCE}
                zoom={1}
                gap={0}
                padding={0}
                overscan={0}
                renderPageOverlay={renderOverlay}
            />,
        );
        await waitFor(() => {
            expect(container.querySelector('[data-overlay="1"]')).not.toBeNull();
        });
        expect(container.querySelector('[data-overlay="2"]')).toBeNull();
        expect(renderOverlay).toHaveBeenCalledTimes(1);

        const element = scrollContainer(container);
        setViewport(element, 700, 800);
        await waitFor(() => {
            expect(container.querySelector('[data-overlay="2"]')).not.toBeNull();
        });
        expect(container.querySelector('[data-overlay="1"]')).toBeNull();
    });

    it("shows loading and error states", async () => {
        let rejectLoad: (error: unknown) => void = () => {};
        vi.mocked(loadPdfDocument).mockImplementationOnce(
            () =>
                new Promise<LoadedPdf>((_, reject) => {
                    rejectLoad = reject;
                }),
        );
        const onError = vi.fn();
        const { container, rerender } = render(
            <PdfPages
                source={SOURCE}
                zoom={1}
                onError={onError}
                renderLoading={() => <div data-state="loading">Loading document</div>}
                renderError={(error) => (
                    <div data-state="error" data-code={error.code}>
                        Cannot open
                    </div>
                )}
            />,
        );
        expect(container.querySelector('[data-state="loading"]')?.textContent).toBe(
            "Loading document",
        );
        const failure = new PdfLoadError("encrypted", "Password required");
        rejectLoad(failure);
        await waitFor(() => {
            expect(container.querySelector('[data-state="error"]')).not.toBeNull();
        });
        expect(container.querySelector('[data-state="error"]')?.getAttribute("data-code")).toBe(
            "encrypted",
        );
        expect(onError).toHaveBeenCalledTimes(1);
        expect(onError.mock.calls[0]?.[0]).toBeInstanceOf(PdfLoadError);
        expect(onError.mock.calls[0]?.[0].code).toBe("encrypted");

        vi.mocked(loadPdfDocument).mockRejectedValueOnce(new Error("network down"));
        rerender(<PdfPages source="/files/other.pdf" zoom={1} onError={onError} />);
        await waitFor(() => {
            const alert = container.querySelector('[role="alert"]');
            expect(alert?.getAttribute("data-error-code")).toBe("damaged");
        });
        expect(onError.mock.calls[1]?.[0].code).toBe("damaged");
    });

    it("uses default status markers while loading", () => {
        vi.mocked(loadPdfDocument).mockImplementation(
            () => new Promise<LoadedPdf>(() => {}),
        );
        const { container } = render(<PdfPages source={SOURCE} zoom={1} />);
        expect(container.querySelector('[role="status"]')?.getAttribute("aria-busy")).toBe(
            "true",
        );
    });

    it("scrolls to a page through the imperative handle", async () => {
        const pages = makePages(
            Array.from({ length: 5 }, () => ({ width: 500, height: 500 })),
        );
        const { pdf, render: renderPageMock } = makePdf(pages);
        loadWith(pdf);
        const onActivePageChange = vi.fn();
        const ref = createRef<PdfPagesHandle>();
        const { container } = render(
            <PdfPages
                ref={ref}
                source={SOURCE}
                zoom={1}
                gap={0}
                padding={0}
                overscan={0}
                onActivePageChange={onActivePageChange}
            />,
        );
        await waitFor(() => {
            expect(renderPageMock).toHaveBeenCalledTimes(1);
        });
        const element = scrollContainer(container);
        Object.defineProperty(element, "clientHeight", {
            configurable: true,
            value: 500,
        });
        ref.current?.scrollToPage(4);
        expect(element.scrollTop).toBe(1500);
        await waitFor(() => {
            expect(container.querySelector('[data-page-number="4"] canvas')).not.toBeNull();
        });
        expect(onActivePageChange).toHaveBeenLastCalledWith(4);
        ref.current?.scrollToPage(99);
        expect(element.scrollTop).toBe(1500);
    });

    it("aborts pending renders and destroys the document on unmount", async () => {
        const pages = makePages([{ width: 400, height: 500 }]);
        const signals: Array<AbortSignal | undefined> = [];
        const { pdf, destroy } = makePdf(pages, (_pageNumber, _canvas, _zoom, signal) => {
            signals.push(signal);
            return new Promise<void>((resolve) => {
                signal?.addEventListener("abort", () => resolve(), { once: true });
            });
        });
        loadWith(pdf);
        const { unmount } = render(<PdfPages source={SOURCE} zoom={1} />);
        await waitFor(() => {
            expect(signals).toHaveLength(1);
        });
        expect(signals[0]?.aborted).toBe(false);
        unmount();
        expect(signals[0]?.aborted).toBe(true);
        expect(destroy).toHaveBeenCalledTimes(1);
    });

    it("reports a page render error without failing the viewer", async () => {
        const pages = makePages([{ width: 400, height: 500 }]);
        const failure = new Error("render failed");
        const { pdf } = makePdf(pages, () => Promise.reject(failure));
        loadWith(pdf);
        const onPageError = vi.fn();
        const onError = vi.fn();
        const { container } = render(
            <PdfPages
                source={SOURCE}
                zoom={1}
                onPageError={onPageError}
                onError={onError}
            />,
        );
        await waitFor(() => {
            expect(onPageError).toHaveBeenCalledWith(1, failure);
        });
        expect(container.querySelector('[data-page-number="1"] canvas')).not.toBeNull();
        expect(onError).not.toHaveBeenCalled();
    });

    it("reloads when the source changes and destroys the previous document", async () => {
        const first = makePdf(makePages([{ width: 300, height: 400 }]));
        const second = makePdf(makePages([{ width: 400, height: 300 }]));
        vi.mocked(loadPdfDocument)
            .mockResolvedValueOnce(first.pdf)
            .mockResolvedValueOnce(second.pdf);
        const onDocument = vi.fn();
        const { container, rerender } = render(
            <PdfPages source="/files/first.pdf" zoom={1} onDocument={onDocument} />,
        );
        await waitFor(() => {
            expect(onDocument).toHaveBeenCalledTimes(1);
        });
        rerender(
            <PdfPages source="/files/second.pdf" zoom={1} onDocument={onDocument} />,
        );
        await waitFor(() => {
            expect(onDocument).toHaveBeenCalledTimes(2);
        });
        expect(first.destroy).toHaveBeenCalledTimes(1);
        expect(second.destroy).not.toHaveBeenCalled();
        expect(onDocument.mock.calls[1]?.[0].pages[0]?.width).toBe(400);
        const firstPage = container.querySelector('[data-page-number="1"]') as HTMLElement;
        expect(firstPage.style.width).toBe("400px");
    });
});
