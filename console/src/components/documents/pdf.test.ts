import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";

type ViewportParams = { scale: number };
type FakeViewport = { width: number; height: number };
type RenderParams = {
    canvas: HTMLCanvasElement;
    viewport: FakeViewport;
    transform: number[];
    background: string;
};
type RenderResult = { promise: Promise<void>; cancel: () => void };

const mockState = vi.hoisted(() => ({
    moduleLoads: 0,
    getDocumentCalls: [] as Record<string, unknown>[],
    taskFactory: null as null | ((options: Record<string, unknown>) => unknown),
    globalWorkerOptions: { workerSrc: "" },
}));

vi.mock("pdfjs-dist", () => {
    mockState.moduleLoads += 1;
    return {
        getDocument(options: Record<string, unknown>) {
            mockState.getDocumentCalls.push(options);
            if (mockState.taskFactory === null) throw new Error("No task factory");
            return mockState.taskFactory(options);
        },
        GlobalWorkerOptions: mockState.globalWorkerOptions,
    };
});

vi.mock("pdfjs-dist/build/pdf.worker.min.mjs?url", () => ({
    default: "/assets/pdf.worker.mjs",
}));

type FakePage = {
    rotate: number;
    getViewport: Mock<(params: ViewportParams) => FakeViewport>;
    render: Mock<(params: RenderParams) => RenderResult>;
};

type FakeDocument = {
    numPages: number;
    getPage: Mock<(number: number) => Promise<FakePage>>;
    pages: FakePage[];
};

type PageSpec = { width: number; height: number; rotation?: number };

function createDocument(specs: PageSpec[]): FakeDocument {
    const pages: FakePage[] = specs.map((spec) => ({
        rotate: spec.rotation ?? 0,
        getViewport: vi.fn((params: ViewportParams) => ({
            width: spec.width * params.scale,
            height: spec.height * params.scale,
        })),
        render: vi.fn(() => ({
            promise: Promise.resolve(),
            cancel: vi.fn(),
        })),
    }));
    const getPage = vi.fn(async (number: number) => {
        const page = pages[number - 1];
        if (page === undefined) throw new Error(`Missing page ${number}`);
        return page;
    });
    return { numPages: specs.length, getPage, pages };
}

type FakeTask = {
    promise: Promise<FakeDocument>;
    destroy: Mock<() => Promise<void>>;
};

function useDocument(document: FakeDocument): FakeTask {
    const task: FakeTask = {
        promise: Promise.resolve(document),
        destroy: vi.fn(async () => {}),
    };
    mockState.taskFactory = () => task;
    return task;
}

function useRejectedDocument(error: unknown): FakeTask {
    const promise = Promise.reject(error);
    promise.catch(() => {});
    const task: FakeTask = {
        promise,
        destroy: vi.fn(async () => {}),
    };
    mockState.taskFactory = () => task;
    return task;
}

function pdfBytes(extra = ""): Uint8Array {
    return new TextEncoder().encode(`%PDF-1.7\n${extra}`);
}

function namedError(name: string, message: string): Error {
    const error = new Error(message);
    error.name = name;
    return error;
}

function canvasElement(): HTMLCanvasElement {
    return document.createElement("canvas");
}

let pdfModule: typeof import("./pdf");

async function freshModule(): Promise<typeof import("./pdf")> {
    return import("./pdf");
}

beforeEach(async () => {
    vi.resetModules();
    mockState.moduleLoads = 0;
    mockState.getDocumentCalls = [];
    mockState.taskFactory = null;
    mockState.globalWorkerOptions.workerSrc = "";
    pdfModule = await freshModule();
});

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe("lazy loading", () => {
    it("does not load pdf.js when the module is imported", () => {
        expect(mockState.moduleLoads).toBe(0);
        expect(mockState.getDocumentCalls).toHaveLength(0);
    });

    it("loads pdf.js only when a document is opened and reuses it", async () => {
        const document = createDocument([{ width: 595, height: 842 }]);
        useDocument(document);

        expect(mockState.moduleLoads).toBe(0);
        await pdfModule.loadPdfDocument(pdfBytes());
        expect(mockState.moduleLoads).toBe(1);
        expect(mockState.globalWorkerOptions.workerSrc).toBe("/assets/pdf.worker.mjs");

        await pdfModule.loadPdfDocument(pdfBytes());
        expect(mockState.moduleLoads).toBe(1);
        expect(mockState.getDocumentCalls).toHaveLength(2);
    });

    it("rejects a file without a PDF header before loading pdf.js", async () => {
        const bytes = new TextEncoder().encode("plain text, not a document");
        await expect(pdfModule.loadPdfDocument(bytes)).rejects.toMatchObject({
            name: "PdfLoadError",
            code: "not_pdf",
        });
        expect(mockState.moduleLoads).toBe(0);
    });
});

describe("document loading", () => {
    it("passes safe options and copies the bytes", async () => {
        const document = createDocument([{ width: 595, height: 842 }]);
        useDocument(document);
        const input = pdfBytes("content");
        const loaded = await pdfModule.loadPdfDocument(input);
        expect(mockState.getDocumentCalls).toHaveLength(1);
        const options = mockState.getDocumentCalls[0]!;
        expect(options["useWasm"]).toBe(false);
        expect(options["useWorkerFetch"]).toBe(false);
        expect(options["disableFontFace"]).toBe(true);
        expect(options["useSystemFonts"]).toBe(false);
        expect(options["wasmUrl"]).toBe("/node_modules/pdfjs-dist/wasm/");
        expect(options["data"]).toBeInstanceOf(Uint8Array);
        expect(options["data"]).not.toBe(input);
        expect(Array.from(options["data"] as Uint8Array)).toEqual(Array.from(input));
        expect(input).toHaveLength(pdfBytes("content").length);
        expect(typeof options["BinaryDataFactory"]).toBe("function");
        loaded.destroy();
    });

    it("accepts an ArrayBuffer without detaching the caller buffer", async () => {
        const document = createDocument([{ width: 595, height: 842 }]);
        useDocument(document);
        const input = pdfBytes("buffer");
        const buffer = input.buffer.slice(0) as ArrayBuffer;
        const loaded = await pdfModule.loadPdfDocument(buffer);
        expect(buffer.byteLength).toBeGreaterThan(0);
        expect(loaded.info.pageCount).toBe(1);
    });

    it("reads a URL through fetch", async () => {
        const document = createDocument([{ width: 595, height: 842 }]);
        useDocument(document);
        const bytes = pdfBytes("remote");
        const fetchMock = vi.fn(async (_input: unknown) => ({
            ok: true,
            status: 200,
            arrayBuffer: async () => bytes.buffer.slice(0),
        }));
        vi.stubGlobal("fetch", fetchMock);
        const loaded = await pdfModule.loadPdfDocument("/admin/files/1/content");
        expect(fetchMock).toHaveBeenCalledWith("/admin/files/1/content");
        expect(loaded.info.pageCount).toBe(1);
    });

    it("reports a failed URL download as damaged", async () => {
        const fetchMock = vi.fn(async (_input: unknown) => ({
            ok: false,
            status: 404,
            arrayBuffer: async () => new ArrayBuffer(0),
        }));
        vi.stubGlobal("fetch", fetchMock);
        await expect(
            pdfModule.loadPdfDocument("/admin/files/missing/content"),
        ).rejects.toMatchObject({ code: "damaged" });
        const failing = vi.fn(async () => {
            throw new Error("offline");
        });
        vi.stubGlobal("fetch", failing);
        await expect(
            pdfModule.loadPdfDocument("/admin/files/missing/content"),
        ).rejects.toMatchObject({ code: "damaged" });
        expect(mockState.moduleLoads).toBe(0);
    });

    it("maps a password error to encrypted and destroys the task", async () => {
        const task = useRejectedDocument(
            namedError("PasswordException", "No password given"),
        );
        await expect(pdfModule.loadPdfDocument(pdfBytes())).rejects.toMatchObject({
            code: "encrypted",
        });
        expect(task.destroy).toHaveBeenCalledTimes(1);
    });

    it("maps a damaged document to damaged", async () => {
        const first = useRejectedDocument(
            namedError("InvalidPDFException", "Invalid PDF structure"),
        );
        await expect(pdfModule.loadPdfDocument(pdfBytes())).rejects.toMatchObject({
            code: "damaged",
        });
        expect(first.destroy).toHaveBeenCalledTimes(1);

        const second = useRejectedDocument(new Error("corrupt stream"));
        await expect(pdfModule.loadPdfDocument(pdfBytes())).rejects.toMatchObject({
            code: "damaged",
        });
        expect(second.destroy).toHaveBeenCalledTimes(1);
    });

    it("destroys the task when reading page metadata fails", async () => {
        const document = createDocument([{ width: 595, height: 842 }]);
        document.getPage.mockRejectedValueOnce(new Error("broken page"));
        const task = useDocument(document);
        await expect(pdfModule.loadPdfDocument(pdfBytes())).rejects.toMatchObject({
            code: "damaged",
        });
        expect(task.destroy).toHaveBeenCalledTimes(1);
    });
});

describe("page metadata", () => {
    it("records displayed sizes, rotation and mixed pages", async () => {
        const document = createDocument([
            { width: 595, height: 842 },
            { width: 842, height: 595, rotation: 90 },
            { width: 300, height: 400, rotation: 270 },
        ]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        expect(loaded.info).toEqual({
            pageCount: 3,
            pages: [
                { number: 1, width: 595, height: 842, rotation: 0 },
                { number: 2, width: 842, height: 595, rotation: 90 },
                { number: 3, width: 300, height: 400, rotation: 270 },
            ],
        });
        expect(document.pages[0]!.getViewport).toHaveBeenCalledWith({ scale: 1 });
        expect(document.getPage).toHaveBeenCalledWith(1);
        expect(document.getPage).toHaveBeenCalledWith(2);
        expect(document.getPage).toHaveBeenCalledWith(3);
    });
});

describe("page rendering", () => {
    it("renders at the zoom level with a device pixel ratio", async () => {
        const document = createDocument([{ width: 600, height: 800 }]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        vi.spyOn(window, "devicePixelRatio", "get").mockReturnValue(2);
        const canvas = canvasElement();
        await loaded.renderPage(1, canvas, 1);
        expect(document.pages[0]!.getViewport).toHaveBeenCalledWith({ scale: 1 });
        expect(canvas.width).toBe(1200);
        expect(canvas.height).toBe(1600);
        const params = document.pages[0]!.render.mock.calls[0]![0];
        expect(params.canvas).toBe(canvas);
        expect(params.transform).toEqual([2, 0, 0, 2, 0, 0]);
        expect(params.background).toBe("#ffffff");
    });

    it("clamps the zoom and limits the canvas area", async () => {
        const document = createDocument([{ width: 1200, height: 1600 }]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        vi.spyOn(window, "devicePixelRatio", "get").mockReturnValue(3);
        const canvas = canvasElement();
        await loaded.renderPage(1, canvas, 10);
        expect(document.pages[0]!.getViewport).toHaveBeenCalledWith({ scale: 3 });
        expect(canvas.width).toBeLessThan(3600);
        expect(canvas.height).toBeLessThan(4800);
        expect(canvas.width * canvas.height).toBeLessThanOrEqual(8_100_000);
        await loaded.renderPage(1, canvasElement(), 0.1);
        expect(document.pages[0]!.getViewport).toHaveBeenCalledWith({ scale: 0.5 });
    });

    it("cancels the render task when the signal aborts", async () => {
        const document = createDocument([{ width: 300, height: 400 }]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        let rejectRender: (error: unknown) => void = () => {};
        const cancel = vi.fn(() => {
            rejectRender(namedError("RenderingCancelledException", "cancelled"));
        });
        document.pages[0]!.render.mockImplementationOnce(() => ({
            promise: new Promise<void>((_, reject) => {
                rejectRender = reject;
            }),
            cancel,
        }));
        const controller = new AbortController();
        const rendering = loaded.renderPage(1, canvasElement(), 1, controller.signal);
        await vi.waitFor(() => {
            expect(document.pages[0]!.render).toHaveBeenCalledTimes(1);
        });
        controller.abort();
        await expect(rendering).resolves.toBeUndefined();
        expect(cancel).toHaveBeenCalledTimes(1);
    });

    it("skips rendering when the signal is already aborted", async () => {
        const document = createDocument([{ width: 300, height: 400 }]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        const getPageCalls = document.getPage.mock.calls.length;
        const controller = new AbortController();
        controller.abort();
        await loaded.renderPage(1, canvasElement(), 1, controller.signal);
        expect(document.getPage.mock.calls.length).toBe(getPageCalls);
        expect(document.pages[0]!.render).not.toHaveBeenCalled();
    });

    it("rethrows render failures without an abort", async () => {
        const document = createDocument([{ width: 300, height: 400 }]);
        useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        document.pages[0]!.render.mockImplementationOnce(() => ({
            promise: Promise.reject(new Error("render failed")),
            cancel: vi.fn(),
        }));
        await expect(loaded.renderPage(1, canvasElement(), 1)).rejects.toThrow("render failed");
    });

    it("destroys the loading task on destroy", async () => {
        const document = createDocument([{ width: 300, height: 400 }]);
        const task = useDocument(document);
        const loaded = await pdfModule.loadPdfDocument(pdfBytes());
        loaded.destroy();
        expect(task.destroy).toHaveBeenCalledTimes(1);
    });
});

describe("bundled binary resources", () => {
    type Factory = {
        fetch(request: { kind: string; filename: string }): Promise<Uint8Array>;
    };

    async function factoryAndOptions(): Promise<{
        factory: Factory;
        options: Record<string, unknown>;
    }> {
        useDocument(createDocument([{ width: 100, height: 100 }]));
        await pdfModule.loadPdfDocument(pdfBytes());
        const options = mockState.getDocumentCalls[0]!;
        const FactoryClass = options["BinaryDataFactory"] as new (
            params: Record<string, unknown>,
        ) => Factory;
        return { factory: new FactoryClass({}), options };
    }

    it("loads standard fonts and CMaps through same-origin fetch", async () => {
        const { factory } = await factoryAndOptions();
        const payload = new Uint8Array([1, 2, 3, 4]);
        const fetchMock = vi.fn(async (_input: unknown) => ({
            ok: true,
            status: 200,
            arrayBuffer: async () => payload.buffer.slice(0),
        }));
        vi.stubGlobal("fetch", fetchMock);

        const font = await factory.fetch({
            kind: "standardFontDataUrl",
            filename: "LiberationSans-Regular.ttf",
        });
        expect(Array.from(font)).toEqual([1, 2, 3, 4]);
        const cmap = await factory.fetch({
            kind: "cMapUrl",
            filename: "Adobe-Japan1-UCS2.bcmap",
        });
        expect(Array.from(cmap)).toEqual([1, 2, 3, 4]);
        expect(fetchMock).toHaveBeenCalledTimes(2);
        expect(String(fetchMock.mock.calls[0]![0])).toContain("LiberationSans");
        expect(String(fetchMock.mock.calls[1]![0])).toContain("Adobe-Japan1-UCS2");
    });

    it("fails for unknown resources and failed downloads", async () => {
        const { factory } = await factoryAndOptions();
        await expect(
            factory.fetch({ kind: "cMapUrl", filename: "Missing.bcmap" }),
        ).rejects.toThrow("Missing PDF asset");
        await expect(
            factory.fetch({ kind: "standardFontDataUrl", filename: "Missing.ttf" }),
        ).rejects.toThrow("Missing PDF asset");
        await expect(
            factory.fetch({ kind: "wasmUrl", filename: "jbig2.wasm" }),
        ).rejects.toThrow("Missing PDF asset");

        const fetchMock = vi.fn(async (_input: unknown) => ({
            ok: false,
            status: 500,
            arrayBuffer: async () => new ArrayBuffer(0),
        }));
        vi.stubGlobal("fetch", fetchMock);
        await expect(
            factory.fetch({
                kind: "standardFontDataUrl",
                filename: "LiberationSans-Regular.ttf",
            }),
        ).rejects.toThrow("Failed to load PDF asset");
    });
});
