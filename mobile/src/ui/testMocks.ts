jest.mock("@expo-google-fonts/ibm-plex-sans", () => ({
    IBMPlexSans_400Regular: 1,
    IBMPlexSans_600SemiBold: 2,
    IBMPlexSans_700Bold: 3,
    useFonts: () => [true, null],
}));

jest.mock("@expo-google-fonts/ibm-plex-mono", () => ({
    IBMPlexMono_400Regular: 4,
    useFonts: () => [true, null],
}));

jest.mock("@react-native-async-storage/async-storage", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItem: jest.fn(async (key: string) => store.get(key) ?? null),
        setItem: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        removeItem: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});

import { Keyboard, type KeyboardEvent } from "react-native";

type KeyboardListener = (event: KeyboardEvent) => void;

export type KeyboardMock = {
    emit: (eventName: string, height: number) => void;
    listenerCount: (eventName: string) => number;
    restore: () => void;
};

function keyboardEvent(height: number): KeyboardEvent {
    return {
        duration: 0,
        easing: "keyboard",
        endCoordinates: {
            screenX: 0,
            screenY: 844 - height,
            width: 390,
            height,
        },
    } as KeyboardEvent;
}

export function installKeyboardMock(): KeyboardMock {
    const listeners = new Map<string, Set<KeyboardListener>>();
    const target = Keyboard as unknown as {
        addListener: (eventName: string, listener: KeyboardListener) => {
            remove: () => void;
        };
    };
    const original = target.addListener;
    const hadOwn = Object.prototype.hasOwnProperty.call(Keyboard, "addListener");
    target.addListener = (eventName, listener) => {
        let set = listeners.get(eventName);
        if (set === undefined) {
            set = new Set();
            listeners.set(eventName, set);
        }
        set.add(listener);
        return {
            remove: () => {
                set?.delete(listener);
            },
        };
    };
    return {
        emit(eventName, height) {
            const event = keyboardEvent(height);
            for (const listener of listeners.get(eventName) ?? []) {
                listener(event);
            }
        },
        listenerCount(eventName) {
            return listeners.get(eventName)?.size ?? 0;
        },
        restore() {
            if (hadOwn) {
                target.addListener = original;
                return;
            }
            delete (Keyboard as unknown as Record<string, unknown>).addListener;
        },
    };
}
