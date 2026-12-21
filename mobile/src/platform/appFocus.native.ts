import { AppState } from "react-native";
import type { AppFocus } from "@console/platform";

export const appFocus: AppFocus = {
    subscribe(listener) {
        const subscription = AppState.addEventListener("change", (state) => {
            if (state === "active") listener();
        });
        return () => subscription.remove();
    },
    isVisible() {
        return AppState.currentState === "active";
    },
};
