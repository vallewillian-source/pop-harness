declare module "emojibase-data/en/compact.json" {
    const data: unknown;
    export default data;
}

declare module "emojibase-data/pt/compact.json" {
    const data: unknown;
    export default data;
}

declare module "emojibase-data/en/shortcodes/emojibase.json" {
    const data: unknown;
    export default data;
}

declare module "emojibase-data/en/messages.json" {
    const data: {
        groups: Array<{ key: string; message: string; order: number }>;
    };
    export default data;
}

declare module "emojibase-data/pt/messages.json" {
    const data: {
        groups: Array<{ key: string; message: string; order: number }>;
    };
    export default data;
}
