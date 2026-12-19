import { contextBridge, ipcRenderer } from "electron";
import { createDesktopBridge } from "./bridge.js";

contextBridge.exposeInMainWorld(
    "desktop",
    createDesktopBridge((channel, ...args) => ipcRenderer.invoke(channel, ...args)),
);
