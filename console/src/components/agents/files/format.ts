import { sizeInMb } from "../../../api/files";
import { formatNumber } from "../../../i18n/format";

const MIME_EXTENSION: Record<string, string> = {
    "application/pdf": "PDF",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "DOCX",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "XLSX",
    "application/vnd.ms-excel": "XLS",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation": "PPTX",
    "image/png": "PNG",
    "image/jpeg": "JPG",
    "image/webp": "WEBP",
    "image/gif": "GIF",
    "text/plain": "TXT",
    "text/markdown": "MD",
};

export function fileExtension(name: string, mime: string, fallback: string): string {
    const dot = name.lastIndexOf(".");
    if (dot > 0) {
        const extension = name.slice(dot + 1).trim();
        if (extension !== "" && extension.length <= 5) return extension.toLocaleUpperCase();
    }
    const known = MIME_EXTENSION[mime];
    if (known !== undefined) return known;
    return fallback;
}

export function readableSize(bytes: number): string {
    if (bytes > 0 && bytes < 1024 * 1024) {
        return `${formatNumber(Math.max(1, Math.round(bytes / 1024)))} KB`;
    }
    return sizeInMb(bytes);
}

export function excessSize(bytes: number, limit: number): string {
    const excess = Math.max(0, bytes - limit);
    if (excess < 1024 * 1024) {
        return `${formatNumber(Math.max(1, Math.ceil(excess / 1024)))} KB`;
    }
    return sizeInMb(excess);
}
