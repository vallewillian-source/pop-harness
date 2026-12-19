import { contextBridge } from "electron";

const bridge: Record<string, never> = {};

contextBridge.exposeInMainWorld("desktop", bridge);
